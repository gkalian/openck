//! Windows inside the main one, and docking them (docs/ck/window-layout.md).
//!
//! The docked windows share the area in columns and rows of any depth ([`Node`]). A window dragged by its title shows
//! targets over the docked window under the pointer and at the sides of the area; dropped on one it takes that place,
//! dropped anywhere else it floats. Windows that are not docked are always above.

use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui::emath::GuiRounding as _;
use eframe::egui::text::{Galley, LayoutJob, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, LayerId, Margin, Order, Pos2, Rect, Sense, Shadow, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, pos2, vec2,
};

use crate::i18n::tl;

/// The size of window titles.
const TITLE: f32 = 12.0;
/// Margins of a window; the vertical ones also go round the title.
/// Between the frame of a dialog and what is in it, over [`MARGIN`].
const PAD: Margin = Margin::symmetric(5, 6);
const MARGIN: Margin = Margin::symmetric(5, 2);
/// How near to a side of the area the pointer docks without a target.
const EDGE: f32 = 26.0;
/// The part of a side that belongs to its corner.
const CORNER: f32 = 0.25;
/// The way of the pointer that tears a docked window off.
const TEAR: f32 = 6.0;
/// How near to a line between docked windows it can be grabbed.
const GRAB: f32 = 5.0;
/// The least part a line leaves on either side.
const LEAST: f32 = 0.08;
/// The largest side of a target.
const TARGET: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

use Side::*;

const SIDES: [Side; 4] = [Left, Right, Top, Bottom];

impl Side {
    /// Into columns, not rows.
    fn across(self) -> bool {
        matches!(self, Left | Right)
    }

    fn first(self) -> bool {
        matches!(self, Left | Top)
    }

    fn way(self) -> Vec2 {
        match self {
            Left => vec2(-1.0, 0.0),
            Right => vec2(1.0, 0.0),
            Top => vec2(0.0, -1.0),
            Bottom => vec2(0.0, 1.0),
        }
    }
}

/// How the docked windows share a place.
#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    Window(String),
    /// Columns (`across`) or rows with their weights.
    Split { across: bool, parts: Vec<(f32, Node)> },
}

fn leaf(name: &str) -> Node {
    Node::Window(name.to_string())
}

fn split(across: bool, parts: impl IntoIterator<Item = (f32, Node)>) -> Node {
    Node::Split { across, parts: parts.into_iter().collect() }
}

impl Node {
    fn any(&self, f: &dyn Fn(&str) -> bool) -> bool {
        match self {
            Node::Window(n) => f(n),
            Node::Split { parts, .. } => parts.iter().any(|p| p.1.any(f)),
        }
    }

    fn each(&mut self, f: &mut dyn FnMut(&mut String)) {
        match self {
            Node::Window(n) => f(n),
            Node::Split { parts, .. } => parts.iter_mut().for_each(|p| p.1.each(f)),
        }
    }

    /// Without `name`, and without splits that do not split.
    fn without(self, name: &str) -> Option<Node> {
        let Node::Split { across, parts } = self else { return (self != leaf(name)).then_some(self) };
        let mut out = Vec::new();
        for (w, n) in parts {
            match n.without(name) {
                Some(Node::Split { across: a, parts }) if a == across => {
                    let sum: f32 = parts.iter().map(|p| p.0).sum();
                    out.extend(parts.into_iter().map(|(v, n)| (v / sum * w, n)));
                }
                Some(n) => out.push((w, n)),
                None => {}
            }
        }
        match out.len() {
            0 | 1 => out.pop().map(|p| p.1),
            _ => Some(Node::Split { across, parts: out }),
        }
    }

    /// Put a window at a side of the whole node; it gets as much as the others have on average.
    fn at_side(&mut self, side: Side, new: Node, visible: &dyn Fn(&str) -> bool) {
        if let Node::Split { across, parts } = self
            && *across == side.across()
        {
            let seen: Vec<f32> = parts.iter().filter(|p| p.1.any(visible)).map(|p| p.0).collect();
            let weight = if seen.is_empty() { 1.0 } else { seen.iter().sum::<f32>() / seen.len() as f32 };
            parts.insert(if side.first() { 0 } else { parts.len() }, (weight, new));
            return;
        }
        // A third beside several windows, a half beside one.
        let old = std::mem::replace(self, leaf(""));
        let old = (if matches!(old, Node::Window(_)) { 1.0 } else { 2.0 }, old);
        *self = split(side.across(), if side.first() { [(1.0, new), old] } else { [old, (1.0, new)] });
    }

    /// Put a window beside another one, in a half of its place.
    fn beside(&mut self, name: &str, side: Side, new: &Node) -> bool {
        match self {
            Node::Window(n) if n == name => {
                self.at_side(side, new.clone(), &|_| true);
                true
            }
            Node::Window(_) => false,
            Node::Split { across, parts } => {
                if *across == side.across()
                    && let Some(i) = parts.iter().position(|p| p.1 == leaf(name))
                {
                    parts[i].0 *= 0.5;
                    let w = parts[i].0;
                    parts.insert(if side.first() { i } else { i + 1 }, (w, new.clone()));
                    return true;
                }
                parts.iter_mut().any(|p| p.1.beside(name, side, new))
            }
        }
    }

    fn to_text(&self) -> String {
        match self {
            Node::Window(n) => n.clone(),
            Node::Split { across, parts } => {
                let sum: f32 = parts.iter().map(|p| p.0).sum();
                let parts: Vec<_> = parts.iter().map(|(w, n)| format!("{:.4} {}", w / sum, n.to_text())).collect();
                format!("{}({})", if *across { "row" } else { "col" }, parts.join(","))
            }
        }
    }

    /// Reads a node from the start of the text and leaves the rest there.
    fn parse(text: &mut &str, deep: usize) -> Option<Node> {
        let end = text.find(['(', ')', ',']).unwrap_or(text.len());
        let word = text[..end].trim();
        if !text[end..].starts_with('(') {
            *text = &text[end..];
            return (!word.is_empty()).then(|| leaf(word));
        }
        let across = match word {
            "row" => true,
            "col" => false,
            _ => return None,
        };
        let mut parts = Vec::new();
        if deep >= 16 {
            return None;
        }
        loop {
            // After a bracket or a comma.
            *text = text[text.find(['(', ','])? + 1..].trim_start();
            let (w, rest) = text.split_once(' ')?;
            let w: f32 = w.parse().ok().filter(|w: &f32| w.is_finite() && *w > 0.0)?;
            *text = rest;
            parts.push((w, Node::parse(text, deep + 1)?));
            if text.starts_with(')') {
                *text = &text[1..];
                return (parts.len() > 1).then_some(Node::Split { across, parts });
            }
            if !text.starts_with(',') {
                return None;
            }
        }
    }
}

/// A place a dragged window is offered.
#[derive(Clone, PartialEq, Debug)]
pub enum Spot {
    /// The whole side of the area.
    Side(Side),
    /// The upper or the lower end of the first or the last column.
    Corner { right: bool, bottom: bool },
    /// A half of a docked window.
    Beside(String, Side),
    /// The place of a docked window.
    Instead(String),
}

/// Ready layouts of the three main windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ready {
    /// As the CK's `CreationKitPrefs.ini` has it: the Object Window takes the left half, the Render Window and Cell
    /// View the right one.
    Ck,
    Columns,
    /// The Render Window at the top, the other two under it.
    Under,
    /// The Render Window at the right, the other two one over the other.
    Beside,
}

pub const READY: [(Ready, &str); 4] =
    [(Ready::Ck, "As in the CK"), (Ready::Columns, "Three columns"), (Ready::Under, "Render at the top"), (Ready::Beside, "Render at the right")];

/// A line between two neighbours that are seen.
#[derive(Clone, PartialEq, Debug)]
struct Line {
    /// The way to the split, and the parts on both sides of the line.
    path: Vec<usize>,
    parts: [usize; 2],
    across: bool,
    /// The place of both parts.
    rect: Rect,
    at: f32,
}

/// The places of the windows, kept in `OpenCK.ini`.
#[derive(Clone, PartialEq, Debug)]
pub struct Layout {
    root: Option<Node>,
    /// The frames of the windows when they are not docked, from the corner of the area.
    floats: BTreeMap<String, Rect>,
    /// The window that takes the whole area for a time.
    full: Option<String>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout::ready(Ready::Ck)
    }
}

impl Layout {
    pub fn ready(r: Ready) -> Layout {
        let [o, c, v] = ["objects", "cells", "render"].map(leaf);
        let root = match r {
            Ready::Ck => split(true, [(0.5, o), (0.5, split(false, [(0.5, v), (0.5, c)]))]),
            Ready::Columns => split(true, [(0.27, o), (0.46, v), (0.27, c)]),
            Ready::Under => split(false, [(0.6, v), (0.4, split(true, [(0.5, o), (0.5, c)]))]),
            Ready::Beside => split(true, [(0.35, split(false, [(0.55, o), (0.45, c)])), (0.65, v)]),
        };
        Layout { root: Some(root), floats: BTreeMap::new(), full: None }
    }

    /// `row(0.5 objects,0.5 col(0.5 render,0.5 cells));preview,100,80,820,600`.
    pub fn to_text(&self) -> String {
        let mut out = self.root.as_ref().map_or("-".to_string(), Node::to_text);
        for (name, r) in &self.floats {
            out += &format!(";{name},{:.0},{:.0},{:.0},{:.0}", r.min.x, r.min.y, r.width(), r.height());
        }
        out
    }

    /// `None` for a text that is not a layout; frames that cannot be read are left out.
    pub fn parse(text: &str) -> Option<Layout> {
        let mut parts = text.split(';');
        let first = parts.next()?.trim();
        if first.starts_with(|c: char| c.is_ascii_digit()) {
            return Layout::parse_old(text);
        }
        let root = match first {
            "" => return None,
            "-" => None,
            mut t => Some(Node::parse(&mut t, 0).filter(|_| t.is_empty())?),
        };
        // A window is in one place only.
        let mut names = Vec::new();
        let mut twice = false;
        if let Some(r) = &mut root.clone() {
            r.each(&mut |n| {
                twice |= names.contains(n);
                names.push(n.clone());
            });
        }
        let floats = parts.filter_map(|p| p.split_once(',').and_then(|(n, r)| Some((n.trim().to_string(), frame(r)?)))).collect();
        (!twice).then_some(Layout { root, floats, full: None })
    }

    /// The layout of the first version: halves and quarters.
    fn parse_old(text: &str) -> Option<Layout> {
        let mut parts = text.split(';');
        let s: Vec<f32> = parts.next()?.split(',').map(|v| v.trim().parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
        let [x, l, r] = s[..] else { return None };
        let [x, l, r] = [x, l, r].map(|v| v.clamp(LEAST, 1.0 - LEAST));
        let (mut zones, mut floats) = (BTreeMap::new(), BTreeMap::new());
        for p in parts {
            let mut words = p.splitn(3, ',');
            let (Some(name), Some(zone)) = (words.next(), words.next()) else { continue };
            zones.entry(zone).or_insert_with(|| leaf(name.trim()));
            if let Some(r) = words.next().and_then(frame) {
                floats.insert(name.trim().to_string(), r);
            }
        }
        let mut column = |whole: &str, top: &str, bottom: &str, y: f32| match (zones.remove(whole), zones.remove(top), zones.remove(bottom)) {
            (Some(n), ..) | (_, Some(n), None) | (_, None, Some(n)) => Some(n),
            (_, Some(a), Some(b)) => Some(split(false, [(y, a), (1.0 - y, b)])),
            _ => None,
        };
        let root = match (column("L", "TL", "BL", l), column("R", "TR", "BR", r)) {
            (Some(a), Some(b)) => Some(split(true, [(x, a), (1.0 - x, b)])),
            (a, b) => a.or(b),
        };
        Some(Layout { root: root.or_else(|| zones.remove("F")), floats, full: None })
    }

    pub fn is_docked(&self, name: &str) -> bool {
        self.root.as_ref().is_some_and(|r| r.any(&|n| n == name))
    }

    fn remove(&mut self, name: &str) {
        self.root = self.root.take().and_then(|r| r.without(name));
    }

    /// Dock a window; it leaves the place it had.
    fn dock(&mut self, name: &str, spot: &Spot, visible: &dyn Fn(&str) -> bool) {
        if matches!(spot, Spot::Beside(n, _) | Spot::Instead(n) if n == name) {
            return;
        }
        self.remove(name);
        self.full = None;
        let new = leaf(name);
        let Some(root) = &mut self.root else {
            self.root = Some(new);
            return;
        };
        match spot {
            Spot::Side(s) => root.at_side(*s, new, visible),
            Spot::Corner { right, bottom } => {
                let ends = if *bottom { Bottom } else { Top };
                let column = match root {
                    Node::Split { across: true, parts } => {
                        let mut seen = parts.iter_mut().map(|p| &mut p.1).filter(|n| n.any(visible));
                        if *right { seen.next_back() } else { seen.next() }
                    }
                    _ => None,
                };
                match column {
                    Some(n) => n.at_side(ends, new, visible),
                    None => root.at_side(if *right { Right } else { Left }, new, visible),
                }
            }
            Spot::Beside(n, s) => {
                if !root.beside(n, *s, &new) {
                    root.at_side(*s, new, visible);
                }
            }
            Spot::Instead(n) => root.each(&mut |x| {
                if x == n {
                    *x = name.to_string();
                }
            }),
        }
    }

    /// Two docked windows change places.
    fn swap(&mut self, a: &str, b: &str) {
        if let Some(r) = &mut self.root {
            r.each(&mut |x| {
                if x == a {
                    *x = b.to_string();
                } else if x == b {
                    *x = a.to_string();
                }
            });
        }
    }

    /// The places of the docked windows that are seen, and the lines between them. A closed window leaves no hole.
    fn places(&self, area: Rect, visible: &dyn Fn(&str) -> bool) -> (BTreeMap<String, Rect>, Vec<Line>) {
        fn walk(n: &Node, r: Rect, path: &mut Vec<usize>, visible: &dyn Fn(&str) -> bool, out: &mut (BTreeMap<String, Rect>, Vec<Line>)) {
            let (across, parts) = match n {
                Node::Window(n) => {
                    out.0.insert(n.clone(), r);
                    return;
                }
                Node::Split { across, parts } => (*across, parts),
            };
            let seen: Vec<usize> = (0..parts.len()).filter(|&i| parts[i].1.any(visible)).collect();
            let sum: f32 = seen.iter().map(|&i| parts[i].0).sum();
            let (from, size) = if across { (r.left(), r.width()) } else { (r.top(), r.height()) };
            let place = |a: f32, b: f32| {
                let mut p = r;
                if across { (p.min.x, p.max.x) = (a, b) } else { (p.min.y, p.max.y) = (a, b) }
                p
            };
            let (mut done, mut start, mut before) = (0.0, from, None);
            for &i in &seen {
                done += parts[i].0;
                let end = if Some(&i) == seen.last() { from + size } else { (from + size * done / sum).round() };
                if let Some((k, a)) = before {
                    out.1.push(Line { path: path.clone(), parts: [k, i], across, rect: place(a, end), at: start });
                }
                path.push(i);
                walk(&parts[i].1, place(start, end), path, visible, out);
                path.pop();
                (before, start) = (Some((i, start)), end);
            }
        }
        let mut out = Default::default();
        if let Some(r) = self.root.as_ref().filter(|r| r.any(visible)) {
            walk(r, area, &mut Vec::new(), visible, &mut out);
        }
        out
    }

    /// Move a line to a place of the pointer; only its two neighbours change.
    fn move_line(&mut self, line: &Line, p: Pos2) {
        let mut node = self.root.as_mut();
        for &i in &line.path {
            node = match node {
                Some(Node::Split { parts, .. }) => parts.get_mut(i).map(|p| &mut p.1),
                _ => None,
            };
        }
        let Some(Node::Split { parts, .. }) = node else { return };
        let [a, b] = line.parts;
        let r = line.rect;
        let k = if line.across { (p.x - r.left()) / r.width() } else { (p.y - r.top()) / r.height() };
        let k = k.clamp(LEAST, 1.0 - LEAST);
        let sum = parts[a].0 + parts[b].0;
        (parts[a].0, parts[b].0) = (sum * k, sum * (1.0 - k));
    }
}

/// `x,y,width,height`.
fn frame(text: &str) -> Option<Rect> {
    let v: Vec<f32> = text.split(',').map(|v| v.trim().parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
    match v[..] {
        [x, y, w, h] if w >= 1.0 && h >= 1.0 => Some(Rect::from_min_size(pos2(x, y), vec2(w, h))),
        _ => None,
    }
}

/// The targets over a docked window: a cross, its middle is the window's own place.
fn cross(name: &str, r: Rect) -> Vec<(Rect, Spot)> {
    let size = (r.size().min_elem() / 4.0).clamp(24.0, TARGET);
    let at = |v: Vec2| Rect::from_center_size(r.center() + v * (size + 4.0), Vec2::splat(size));
    let mut out = vec![(at(Vec2::ZERO), Spot::Instead(name.to_string()))];
    out.extend(SIDES.map(|s| (at(s.way()), Spot::Beside(name.to_string(), s))));
    out
}

/// The targets at the sides of the area.
fn sides(area: Rect) -> [(Rect, Spot); 4] {
    SIDES.map(|s| {
        let c = area.center() + s.way() * (area.size() * 0.5 - Vec2::splat(TARGET * 0.5 + 8.0));
        (Rect::from_center_size(c, Vec2::splat(TARGET)), Spot::Side(s))
    })
}

/// What a window dragged to `p` is offered; `under` is the docked window there.
fn spot_at(area: Rect, under: Option<(&str, Rect)>, p: Pos2) -> Option<Spot> {
    let near = |targets: &[(Rect, Spot)]| targets.iter().find(|t| t.0.expand(2.0).contains(p)).map(|t| t.1.clone());
    if let Some(s) = near(&sides(area)).or_else(|| under.and_then(|(n, r)| near(&cross(n, r)))) {
        return Some(s);
    }
    let y = (p.y - area.top()) / area.height();
    let (left, right) = (p.x <= area.left() + EDGE, p.x >= area.right() - EDGE);
    Some(match () {
        _ if left || right => {
            if y < CORNER || y > 1.0 - CORNER {
                Spot::Corner { right, bottom: y > 0.5 }
            } else {
                Spot::Side(if right { Right } else { Left })
            }
        }
        _ if p.y <= area.top() + EDGE * 0.5 => Spot::Side(Top),
        _ if p.y >= area.bottom() - EDGE => Spot::Side(Bottom),
        _ => return None,
    })
}

/// A target: a frame of a window with the part that would be taken.
fn draw_target(paint: &egui::Painter, r: Rect, spot: &Spot, hot: bool, v: &egui::Visuals) {
    let color = v.selection.bg_fill;
    let (back, line) = if hot { (color, v.strong_text_color()) } else { (v.window_fill, v.text_color()) };
    paint.rect(r, 4.0, back, Stroke::new(1.0_f32, line), StrokeKind::Inside);
    let inner = r.shrink(r.width() * 0.2);
    let part = match spot {
        Spot::Side(s) | Spot::Beside(_, s) => {
            // A side of the area is thinner than a half of a window.
            let k = if matches!(spot, Spot::Side(_)) { 0.34 } else { 0.5 };
            let size = if s.across() { vec2(inner.width() * k, inner.height()) } else { vec2(inner.width(), inner.height() * k) };
            Rect::from_center_size(inner.center() + s.way() * (inner.size() - size) * 0.5, size)
        }
        _ => inner,
    };
    paint.rect_filled(part, 0.0, if hot { line.gamma_multiply(0.7) } else { color });
    paint.rect_stroke(inner, 0.0, Stroke::new(1.0_f32, line), StrokeKind::Inside);
}

/// A window that is being dragged by its title.
struct Moving {
    name: String,
    /// The layout before a docked window was torn off.
    before: Option<Layout>,
}

/// What the menu of a title asks for.
#[derive(Clone, Copy)]
enum Ask {
    Free,
    To(Side),
    Full,
}

/// Draws the windows; what it keeps lives between frames only.
#[derive(Default)]
pub struct Docker {
    area: Option<Rect>,
    /// The windows that are open.
    visible: Vec<String>,
    /// The places of the docked windows in this frame.
    rects: BTreeMap<String, Rect>,
    lines: Vec<Line>,
    moving: Option<Moving>,
    /// Frames to give to windows that are not docked, once.
    put: BTreeMap<String, Rect>,
    /// Windows that have been shown not docked: their places are egui's from then on.
    placed: Vec<String>,
    /// The layers of the docked windows drawn in this frame.
    seen: Vec<LayerId>,
    /// The line being dragged.
    line: Option<Line>,
    /// The docked window last clicked: its title is marked.
    active: Option<Id>,
}

/// The style of windows and their small titles.
pub fn style(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        s.spacing.window_margin = MARGIN;
        s.visuals.window_shadow = Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(60) };
        s.spacing.button_padding = vec2(8.0, 2.0);
        s.spacing.interact_size.y = 20.0;
        s.spacing.icon_width = 12.0;
        s.spacing.icon_width_inner = 8.0;
        // 8 points of Windows are 11 pixels: the sizes of the CK's dialogs are counted from this font.
        for t in [egui::TextStyle::Body, egui::TextStyle::Button] {
            s.text_styles.insert(t, FontId::proportional(11.0));
        }
        controls(&mut s.visuals);
    });
}

/// Buttons, fields and lists as in the CK: dark — as CKPE draws them (colours from pictures of the CK), light — as Windows
/// does without it. Corners are square, nothing grows under the pointer.
fn controls(v: &mut egui::Visuals) {
    let gray = Color32::from_gray;
    let blue = Color32::from_rgb(0, 120, 215);
    let line = |c| Stroke::new(1.0_f32, c);
    v.window_corner_radius = CornerRadius::same(3);
    v.menu_corner_radius = CornerRadius::ZERO;
    v.number_fields = true;
    v.wide_rows = true;
    v.selection.bg_fill = blue;
    v.selection.stroke = line(Color32::WHITE);
    let dark = v.dark_mode;
    // Text, back, field, edge; then a button as it is, under the pointer and pressed.
    let (text, back, field, edge, faces) = if dark { (225, 52, 32, 20, [68, 80, 58]) } else { (0, 240, 255, 173, [225, 229, 204]) };
    v.shade = if dark { 10 } else { 0 };
    (v.panel_fill, v.window_fill, v.extreme_bg_color) = (gray(back), gray(back), gray(field));
    v.faint_bg_color = if dark { gray(57) } else { gray(246) };
    v.window_stroke = line(gray(if dark { 24 } else { 160 }));
    let w = &mut v.widgets;
    for x in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        (x.corner_radius, x.expansion, x.fg_stroke, x.bg_stroke) = (CornerRadius::ZERO, 0.0, line(gray(text)), line(gray(edge)));
    }
    (w.noninteractive.bg_fill, w.noninteractive.weak_bg_fill) = (gray(back), gray(back));
    w.noninteractive.bg_stroke = line(gray(if dark { 76 } else { 200 }));
    for (x, face) in [(&mut w.inactive, faces[0]), (&mut w.hovered, faces[1]), (&mut w.active, faces[2]), (&mut w.open, faces[1])] {
        x.weak_bg_fill = gray(face);
        // Checkboxes and radio buttons, and the handles of scroll bars.
        x.bg_fill = gray(if dark { face } else { 255 - (225 - face.min(225)) });
    }
    if !dark {
        w.hovered.bg_stroke = line(blue);
        w.active.bg_stroke = line(Color32::from_rgb(0, 84, 153));
        w.inactive.bg_fill = gray(205);
    }
}

/// The text of a window's title: small, on one line, cut to the width.
fn title(ctx: &egui::Context, text: &str, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), FontId::proportional(TITLE), Color32::PLACEHOLDER);
    job.wrap = TextWrapping { max_width: width.max(40.0), max_rows: 1, break_anywhere: true, ..Default::default() };
    ctx.fonts(|f| f.layout_job(job))
}

/// Esc pressed for the window `id`: it is on top, and nothing opened over it takes the key. To be asked before the window
/// is drawn: an open list closes on the same key.
pub fn escape(ctx: &egui::Context, id: Id) -> bool {
    // egui keeps the place of a closed window in its order: only the visible ones count.
    let top = ctx.memory(|m| {
        let on_top = m.layer_ids().filter(|l| l.order == egui::Order::Middle && m.areas().is_visible(l)).last();
        !m.any_popup_open() && m.top_modal_layer().is_none() && on_top.is_some_and(|l| l.id == id)
    });
    top && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

/// A window with a small title that is not for docking.
pub fn window<'a>(ctx: &egui::Context, text: impl AsRef<str>) -> egui::Window<'a> {
    egui::Window::new(title(ctx, text.as_ref(), ctx.screen_rect().width() * 0.6)).pad(PAD)
}

/// Where a dialog opens: about the middle of the main window.
pub fn middle(ctx: &egui::Context) -> Pos2 {
    ctx.screen_rect().center() - vec2(180.0, 160.0)
}

/// What the frame and the title take of a window, and the height of the title.
fn chrome(ctx: &egui::Context, title: &Galley) -> (Vec2, f32) {
    let style = ctx.style();
    let (margin, stroke) = (style.spacing.window_margin.sum(), style.visuals.window_stroke.width);
    let line = title.size().y.round_ui().max(style.spacing.interact_size.y);
    let bar = line + margin.y;
    (margin + Vec2::splat(2.0 * stroke) + vec2(0.0, bar + stroke), bar)
}

/// The button of docking in the title of a window and the menu of the title. Called after the window is drawn: egui's
/// own title takes the clicks of everything drawn before it.
fn title_menu(ctx: &egui::Context, window: &egui::Response, bar: f32, docked: bool, full: bool) -> Option<Ask> {
    let mut ask = None;
    let bar = Rect::from_min_size(window.rect.min, vec2(window.rect.width(), bar));
    let mut child = Ui::new(ctx.clone(), window.id.with("dock_title"), UiBuilder::new().layer_id(window.layer_id).max_rect(bar));
    child.set_clip_rect(bar);
    let menu = |ui: &mut Ui, ask: &mut Option<Ask>| {
        let mut item = |ui: &mut Ui, text: &'static str, a: Ask| {
            if ui.button(tl(text)).clicked() {
                *ask = Some(a);
                ui.close_menu();
            }
        };
        if docked || full {
            item(ui, "Undock", Ask::Free);
            ui.separator();
        }
        for (s, text) in [(Left, "Column at the left"), (Right, "Column at the right"), (Top, "Row at the top"), (Bottom, "Row at the bottom")] {
            item(ui, text, Ask::To(s));
        }
        ui.separator();
        item(ui, if full { "Back from the whole area" } else { "To the whole area" }, Ask::Full);
    };
    // The end of the title is for the close button.
    let text = Rect::from_min_max(bar.min + vec2(if docked || full { 0.0 } else { 24.0 }, 0.0), bar.max - vec2(28.0, 0.0));
    child.interact(text, child.id().with("menu"), Sense::click()).context_menu(|ui| menu(ui, &mut ask));

    let button = Rect::from_min_size(text.min + vec2(3.0, 0.0), vec2(bar.height(), bar.height()));
    let r = child.interact(button, child.id().with("button"), Sense::click());
    let v = child.style().interact(&r);
    if r.hovered() {
        child.painter().rect_filled(button.shrink(2.0), 3.0, v.weak_bg_fill);
    }
    let (stroke, c) = (Stroke::new(1.2_f32, v.fg_stroke.color), button.center());
    if docked || full {
        // A window coming out of its place.
        let small = Rect::from_center_size(c, Vec2::splat(7.0));
        child.painter().rect_stroke(small.translate(vec2(-2.0, 2.0)), 0.0, stroke, StrokeKind::Middle);
        child.painter().rect(small.translate(vec2(2.0, -2.0)), 0.0, child.visuals().window_fill, stroke, StrokeKind::Middle);
    } else {
        // A place divided in columns.
        let whole = Rect::from_center_size(c, vec2(12.0, 10.0));
        child.painter().rect_stroke(whole, 0.0, stroke, StrokeKind::Middle);
        child.painter().vline(whole.left() + 5.0, whole.y_range(), stroke);
    }
    if docked || full {
        let r = r.on_hover_text(tl("Undock; right button: other places"));
        if r.clicked() {
            ask = Some(Ask::Free);
        }
        r.context_menu(|ui| menu(ui, &mut ask));
    } else {
        let r = r.on_hover_text(tl("Dock"));
        let id = child.id().with("popup");
        if r.clicked() {
            child.memory_mut(|m| m.toggle_popup(id));
        }
        egui::popup_below_widget(&child, id, &r, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(190.0);
            menu(ui, &mut ask);
        });
    }
    ask
}

impl Docker {
    /// Before the windows of a frame: `area` is what the panels have left, `open` are the windows that will be shown.
    pub fn begin(&mut self, area: Rect, l: &mut Layout, open: &[&str]) {
        // A window that has just been opened would be behind the one that takes the whole area.
        let opened = open.iter().any(|n| !self.visible.iter().any(|v| v == n));
        if l.full.as_ref().is_some_and(|f| opened || !open.contains(&f.as_str()))
            && let Some(f) = l.full.take()
            && !l.is_docked(&f)
        {
            // It floats where it did.
            self.placed.retain(|n| *n != f);
        }
        self.area = Some(area);
        self.visible = open.iter().map(|n| n.to_string()).collect();
        self.seen.clear();
        (self.rects, self.lines) = match &l.full {
            Some(f) => ([(f.clone(), area)].into(), Vec::new()),
            None => l.places(area, &|n| open.contains(&n)),
        };
    }

    /// Bring a window into sight: over the others, and none takes the whole area instead of it.
    pub fn raise(&mut self, ctx: &egui::Context, l: &mut Layout, name: &str) {
        if l.full.as_deref().is_some_and(|f| f != name) {
            l.full = None;
        }
        if !l.is_docked(name) {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, Id::new(("dock", name))));
        }
    }

    /// Give the windows their places anew.
    pub fn reset(&mut self) {
        *self = Docker { area: self.area, visible: std::mem::take(&mut self.visible), ..Default::default() };
    }

    /// Show a window that can be docked. `size` is for the first time it is not.
    #[allow(clippy::too_many_arguments)]
    pub fn show<R>(
        &mut self,
        ctx: &egui::Context,
        l: &mut Layout,
        name: &str,
        text: &str,
        open: &mut bool,
        size: Vec2,
        least: Vec2,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let area = self.area.unwrap_or_else(|| ctx.screen_rect());
        let id = Id::new(("dock", name));
        let full = l.full.as_deref() == Some(name);
        let docked = full || l.is_docked(name);
        if docked && !full && l.full.is_some() {
            return None;
        }
        let (inner, resp, ask) = if docked {
            let rect = self.rects.get(name).copied().unwrap_or(area);
            self.docked(ctx, id, rect, text, open, full, add)?
        } else {
            self.floating(ctx, id, name, l.floats.get(name).copied(), area, text, open, size, least, add)?
        };
        if !docked {
            l.floats.insert(name.to_string(), resp.rect.translate(-area.min.to_vec2()));
        }
        match ask {
            Some(Ask::Free) => {
                l.remove(name);
                l.full = None;
                self.put.insert(name.to_string(), self.float_of(l, name, size, area));
            }
            Some(Ask::To(s)) => {
                let visible = self.visible.clone();
                l.dock(name, &Spot::Side(s), &|n| visible.iter().any(|v| v == n));
            }
            Some(Ask::Full) => self.fill(l, name, size, area),
            None => self.drag(ctx, l, name, docked, area, &resp, size),
        }
        if ask.is_some() {
            ctx.request_repaint();
        }
        inner
    }

    #[allow(clippy::too_many_arguments)]
    fn docked<R>(
        &mut self,
        ctx: &egui::Context,
        id: Id,
        rect: Rect,
        text: &str,
        open: &mut bool,
        full: bool,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<(Option<R>, egui::Response, Option<Ask>)> {
        let name = title(ctx, text, rect.width() - 70.0);
        let (extra, bar) = chrome(ctx, &name);
        let size = (rect.size() - extra).max(Vec2::splat(1.0));
        let style = ctx.style();
        let frame = Frame::window(&style).shadow(Shadow::NONE).corner_radius(0);
        let marked = self.active == Some(id);
        let shown = egui::Window::new(name)
            .id(id)
            .open(open)
            // Under the windows that are not docked.
            .order(Order::Background)
            .frame(frame)
            .collapsible(false)
            .fade_in(false)
            .fade_out(false)
            .constrain_to(rect)
            .current_pos(rect.min)
            .fixed_size(size)
            .show(ctx, |ui| {
                // The title's text is drawn after the contents.
                let top = Rect::from_min_size(rect.min, vec2(rect.width(), bar + style.visuals.window_stroke.width)).shrink(style.visuals.window_stroke.width);
                let fill = if marked { style.visuals.widgets.open.weak_bg_fill } else { style.visuals.faint_bg_color };
                ui.painter().with_clip_rect(rect).rect_filled(top, 0.0, fill);
                // Whatever the contents take, the window keeps its size.
                let body = Rect::from_min_size(ui.max_rect().min, size);
                let mut child = ui.new_child(UiBuilder::new().max_rect(body));
                child.set_clip_rect(body.expand2(vec2(3.0, 0.0)).intersect(ui.clip_rect().union(body)));
                let r = add(&mut child);
                ui.allocate_rect(body, Sense::hover());
                r
            })?;
        let layer = LayerId::new(Order::Background, id);
        self.seen.push(layer);
        if ctx.input(|i| i.pointer.any_pressed()) && ctx.pointer_interact_pos().and_then(|p| ctx.layer_id_at(p)) == Some(layer) {
            self.active = Some(id);
        }
        let ask = title_menu(ctx, &shown.response, bar, true, full);
        Some((shown.inner, shown.response, ask))
    }

    #[allow(clippy::too_many_arguments)]
    fn floating<R>(
        &mut self,
        ctx: &egui::Context,
        id: Id,
        name: &str,
        kept: Option<Rect>,
        area: Rect,
        text: &str,
        open: &mut bool,
        size: Vec2,
        least: Vec2,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<(Option<R>, egui::Response, Option<Ask>)> {
        let known = self.placed.iter().any(|n| n == name);
        // The place from the settings is for the first time only.
        let given = self.put.remove(name).or_else(|| kept.filter(|_| !known).map(|r| r.translate(area.min.to_vec2())));
        let width = given.or(kept).map_or(size.x, |r| r.width());
        let head = title(ctx, text, width - 110.0);
        let (extra, bar) = chrome(ctx, &head);
        let most = area.size() - extra;
        let mut w = egui::Window::new(head).id(id).open(open).constrain_to(area).resizable(true);
        w = match given {
            Some(r) => {
                let inner = (r.size() - extra).max(least).min(most);
                w.current_pos(r.min).min_size(inner).max_size(inner)
            }
            None => w.default_size(size.min(most)).min_size(least.min(most)),
        };
        let shown = w.show(ctx, add)?;
        let ask = title_menu(ctx, &shown.response, bar, false, false);
        if !known {
            self.placed.push(name.to_string());
        }
        Some((shown.inner, shown.response, ask))
    }

    /// To the whole area or back.
    fn fill(&mut self, l: &mut Layout, name: &str, size: Vec2, area: Rect) {
        if l.full.take().as_deref() != Some(name) {
            l.full = Some(name.to_string());
        } else if !l.is_docked(name) {
            self.put.insert(name.to_string(), self.float_of(l, name, size, area));
        }
    }

    /// The pointer on a window's title: tearing off, the offered place, docking; a double click fills the area.
    #[allow(clippy::too_many_arguments)]
    fn drag(&mut self, ctx: &egui::Context, l: &mut Layout, name: &str, docked: bool, area: Rect, resp: &egui::Response, size: Vec2) {
        let bar = Rect::from_min_size(resp.rect.min, vec2(resp.rect.width(), chrome(ctx, &title(ctx, "", 40.0)).1));
        let (pointer, origin, twice) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.press_origin(), i.pointer.button_double_clicked(egui::PointerButton::Primary)));
        let Some(p) = pointer else { return };
        // The close button is at the end of the title, the others at its start.
        let text = Rect::from_min_max(bar.min + vec2(50.0, 0.0), bar.max - vec2(28.0, 0.0));
        if twice && text.contains(p) && ctx.layer_id_at(p) == Some(resp.layer_id) {
            self.fill(l, name, size, area);
            ctx.request_repaint();
            return;
        }
        let mine = self.moving.as_ref().is_some_and(|m| m.name == name);
        if resp.dragged() && !mine && self.line.is_none() {
            let Some(o) = origin.filter(|o| bar.contains(*o) || !docked) else { return };
            let mut before = None;
            if docked {
                if (p - o).length() < TEAR {
                    return;
                }
                before = Some(l.clone()).filter(|l| l.is_docked(name));
                // The window keeps under the pointer the part of the title it was taken by.
                let part = (o.x - resp.rect.left()) / resp.rect.width();
                let float = self.float_of(l, name, size, area);
                let min = p - vec2(float.width() * part, o.y - resp.rect.top());
                l.remove(name);
                l.full = None;
                self.put.insert(name.to_string(), Rect::from_min_size(min, float.size()));
                ctx.request_repaint();
            }
            self.moving = Some(Moving { name: name.to_string(), before });
            return;
        }
        if !mine {
            return;
        }
        let under = self.rects.iter().find(|(n, r)| *n != name && r.contains(p)).map(|(n, r)| (n.clone(), *r));
        // Ctrl keeps the window floating wherever it is dropped.
        let free = ctx.input(|i| i.modifiers.command);
        let spot = if free { None } else { spot_at(area, under.as_ref().map(|(n, r)| (n.as_str(), *r)), p) };
        let visible = self.visible.clone();
        let visible = |n: &str| visible.iter().any(|v| v == n);
        if resp.dragged() {
            if free {
                return;
            }
            let paint = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("dock_place")));
            let style = ctx.style();
            if let Some(s) = &spot {
                let place = match s {
                    Spot::Instead(_) => under.as_ref().map(|u| u.1),
                    _ => {
                        // Exactly what will come of it.
                        let mut after = l.clone();
                        after.dock(name, s, &visible);
                        after.places(area, &visible).0.get(name).copied()
                    }
                };
                if let Some(r) = place {
                    let color = style.visuals.selection.bg_fill;
                    paint.rect(r.shrink(4.0), 4.0, color.gamma_multiply(0.35), Stroke::new(2.0_f32, color), StrokeKind::Inside);
                }
            }
            let mut targets = sides(area).to_vec();
            targets.extend(under.iter().flat_map(|(n, r)| cross(n, *r)));
            for (r, t) in &targets {
                draw_target(&paint, *r, t, spot.as_ref() == Some(t), &style.visuals);
            }
            return;
        }
        let before = self.moving.take().and_then(|m| m.before);
        let Some(spot) = spot else { return };
        match (&spot, before) {
            // Back to where they were, only the other way round.
            (Spot::Instead(n), Some(b)) => {
                (l.root, l.full) = (b.root, None);
                l.swap(name, n);
            }
            (Spot::Instead(n), None) => {
                l.dock(name, &spot, &visible);
                self.put.insert(n.clone(), self.float_of(l, n, size, area));
            }
            _ => l.dock(name, &spot, &visible),
        }
        ctx.request_repaint();
    }

    /// The frame a docked window returns to.
    fn float_of(&self, l: &Layout, name: &str, size: Vec2, area: Rect) -> Rect {
        let r = l.floats.get(name).map(|r| r.translate(area.min.to_vec2()));
        r.unwrap_or_else(|| Rect::from_center_size(area.center(), size.min(area.size() * 0.9)))
    }

    /// After the windows: the lines between the docked ones.
    pub fn finish(&mut self, ctx: &egui::Context, l: &mut Layout) {
        let Some(area) = self.area else { return };
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.line = None;
        }
        let Some(p) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        let cursor = |line: &Line| ctx.set_cursor_icon(if line.across { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical });
        if let Some(line) = &self.line {
            cursor(line);
            let old = l.root.clone();
            l.move_line(line, p);
            if l.root != old {
                ctx.request_repaint();
            }
            return;
        }
        if self.moving.is_some() {
            return;
        }
        let near = self.lines.iter().find(|n| {
            let d = if n.across { p.x - n.at } else { p.y - n.at };
            d.abs() <= GRAB && n.rect.contains(p)
        });
        // Only where nothing but a docked window lies over the line.
        let free = area.contains(p) && ctx.layer_id_at(p).is_none_or(|o| self.seen.contains(&o));
        let Some(line) = near.filter(|_| free && !ctx.input(|i| i.pointer.primary_down() && !i.pointer.primary_pressed())) else { return };
        cursor(line);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            self.line = Some(line.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    const AREA: Rect = Rect::from_min_max(Pos2::ZERO, pos2(1000.0, 800.0));
    const ALL: &dyn Fn(&str) -> bool = &|_| true;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
    }

    #[test]
    fn text_round_trip() {
        for (r, _) in READY {
            let mut l = Layout::ready(r);
            assert_eq!(Layout::parse(&l.to_text()), Some(l.clone()), "{}", l.to_text());
            l.floats.insert("preview".into(), Rect::from_min_size(pos2(10.0, 20.0), vec2(300.0, 200.0)));
            assert_eq!(Layout::parse(&l.to_text()), Some(l));
        }
        assert_eq!(Layout::default().to_text(), "row(0.5000 objects,0.5000 col(0.5000 render,0.5000 cells))");
        let empty = Layout { root: None, floats: BTreeMap::new(), full: None };
        assert_eq!(Layout::parse(&empty.to_text()), Some(empty));
        for bad in ["", "row(", "row()", "row(1 a)", "row(1 a,0 b)", "row(1 a,nan b)", "row(1 a,1 b)c", "box(1 a,1 b)", "row(1 a,1 a)", "row(1 a 1 b)", "0.5,nan,0.5"] {
            assert_eq!(Layout::parse(bad), None, "{bad}");
        }
        assert_eq!(Layout::parse(&"row(1 a,1 ".repeat(100_000)), None);
        assert!(Layout::parse("a;b,??;c,1,2").unwrap().floats.is_empty());
    }

    #[test]
    fn old_text() {
        let l = Layout::parse("0.4,0.5,0.25;cells,BR;objects,L;render,TR;preview,-,1,2,300,200").unwrap();
        let r = l.places(AREA, ALL).0;
        assert_eq!((r["objects"], r["render"], r["cells"]), (rect(0.0, 0.0, 400.0, 800.0), rect(400.0, 0.0, 1000.0, 200.0), rect(400.0, 200.0, 1000.0, 800.0)));
        assert_eq!(l.floats["preview"], rect(1.0, 2.0, 301.0, 202.0));
        assert_eq!(Layout::parse("0.4,0.5,0.25;cells,BR").unwrap().root, Some(leaf("cells")));
    }

    #[test]
    fn columns_and_rows() {
        let mut l = Layout::default();
        l.dock("cells", &Spot::Side(Right), ALL);
        let r = l.places(AREA, ALL).0;
        assert_eq!((r["objects"].width(), r["render"].width(), r["cells"].width()), (333.0, 334.0, 333.0), "three columns");
        l.dock("preview", &Spot::Side(Left), ALL);
        assert_eq!(l.places(AREA, ALL).0["preview"], rect(0.0, 0.0, 250.0, 800.0), "and four");
        l.dock("preview", &Spot::Beside("render".into(), Bottom), ALL);
        let r = l.places(AREA, ALL).0;
        assert_eq!((r["render"].height(), r["preview"].height(), r["render"].x_range()), (400.0, 400.0, r["preview"].x_range()));
        l.dock("cells", &Spot::Side(Bottom), ALL);
        assert_eq!(l.places(AREA, ALL).0["cells"], rect(0.0, 533.0, 1000.0, 800.0), "a row under everything");
        // Back to one window: no empty splits are left.
        for n in ["cells", "preview", "render"] {
            l.remove(n);
        }
        assert_eq!(l.root, Some(leaf("objects")));
        l.dock("cells", &Spot::Corner { right: true, bottom: true }, ALL);
        l.dock("render", &Spot::Corner { right: true, bottom: false }, ALL);
        assert_eq!(l.places(AREA, ALL), Layout::default().places(AREA, ALL), "corners make quarters");
        l.swap("objects", "cells");
        assert_eq!(l.places(AREA, ALL).0["cells"], rect(0.0, 0.0, 500.0, 800.0));
        l.dock("objects", &Spot::Beside("objects".into(), Left), ALL);
        assert!(l.is_docked("objects"));
    }

    #[test]
    fn closed_windows_leave_no_hole() {
        let l = Layout::default();
        let (r, lines) = l.places(AREA, &|n| n != "cells");
        assert_eq!((r["render"], lines.len()), (rect(500.0, 0.0, 1000.0, 800.0), 1));
        assert_eq!(l.places(AREA, &|n| n == "cells").0["cells"], AREA);
        assert!(l.places(AREA, &|_| false).0.is_empty());
    }

    #[test]
    fn spots() {
        let docked = rect(500.0, 0.0, 1000.0, 400.0);
        let at = |x, y| spot_at(AREA, Some(("render", docked)), pos2(x, y));
        assert_eq!(at(750.0, 200.0), Some(Spot::Instead("render".into())));
        assert_eq!((at(700.0, 215.0), at(750.0, 250.0)), (Some(Spot::Beside("render".into(), Left)), Some(Spot::Beside("render".into(), Bottom))));
        assert_eq!((at(600.0, 100.0), at(20.0, 400.0), at(980.0, 390.0)), (None, Some(Spot::Side(Left)), Some(Spot::Side(Right))));
        assert_eq!((at(500.0, 780.0), at(300.0, 4.0)), (Some(Spot::Side(Bottom)), Some(Spot::Side(Top))));
        assert_eq!((at(5.0, 20.0), at(995.0, 790.0)), (Some(Spot::Corner { right: false, bottom: false }), Some(Spot::Corner { right: true, bottom: true })));
        assert_eq!(at(-50.0, 300.0), Some(Spot::Side(Left)), "a pointer outside the window still docks");
    }

    struct Bench {
        ctx: egui::Context,
        docker: Docker,
        l: Layout,
        time: f64,
        rects: BTreeMap<&'static str, Rect>,
        open: Vec<&'static str>,
    }

    impl Bench {
        fn new() -> Bench {
            let ctx = egui::Context::default();
            style(&ctx);
            let open = vec!["objects", "cells", "render"];
            let mut b = Bench { ctx, docker: Docker::default(), l: Layout::default(), time: 0.0, rects: BTreeMap::new(), open };
            (0..3).for_each(|_| b.frame(Vec::new()));
            b
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let input = RawInput { screen_rect: Some(AREA), time: Some(self.time), events, ..Default::default() };
            let (docker, l, rects, open) = (&mut self.docker, &mut self.l, &mut self.rects, &self.open);
            rects.clear();
            let _ = self.ctx.run(input, |ctx| {
                docker.begin(ctx.available_rect(), l, open);
                for name in open {
                    // Contents of any size, a long title.
                    let text = "A very long title of a window ".repeat(8);
                    let mut layer = None;
                    docker.show(ctx, l, name, &text, &mut true, vec2(400.0, 300.0), vec2(100.0, 80.0), |ui| {
                        layer = Some(ui.layer_id());
                        ui.allocate_space(vec2(700.0, 50.0))
                    });
                    if let Some(r) = layer.and_then(|l| ctx.memory(|m| m.area_rect(l.id))) {
                        rects.insert(name, r);
                    }
                }
                docker.finish(ctx, l);
            });
        }

        fn to(&mut self, p: Pos2) {
            self.frame(vec![Event::PointerMoved(p)]);
        }

        fn press(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
            self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.press(pos, PointerButton::Primary, pressed);
        }

        fn click(&mut self, pos: Pos2) {
            self.to(pos);
            self.button(pos, true);
            self.button(pos, false);
            // Not a double click with the next one.
            self.time += 1.0;
            self.frame(Vec::new());
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.to(from);
            self.button(from, true);
            for i in 1..=10 {
                self.to(from + (to - from) * (i as f32 / 10.0));
            }
        }

        fn drop(&mut self, from: Pos2, to: Pos2) {
            self.drag(from, to);
            self.button(to, false);
            self.frame(Vec::new());
            self.frame(Vec::new());
        }
    }

    #[test]
    fn windows_fill_their_places() {
        let b = Bench::new();
        for (name, r) in b.l.places(AREA, ALL).0 {
            assert_eq!(b.rects[name.as_str()], r, "{name}");
        }
    }

    #[test]
    fn drag_off_and_to_a_column() {
        let mut b = Bench::new();
        let start = pos2(700.0, 10.0);
        b.drag(start, pos2(700.0, 650.0));
        assert!(!b.l.is_docked("render"), "torn off");
        assert!(b.rects["render"].contains(pos2(700.0, 650.0)), "it is under the pointer: {:?}", b.rects["render"]);
        assert_eq!(b.rects["cells"], rect(500.0, 0.0, 1000.0, 800.0), "the neighbour takes the place");
        b.button(pos2(700.0, 650.0), false);
        b.to(pos2(300.0, 300.0));
        assert!(!b.l.is_docked("render"), "off the targets it stays floating");
        // By its title to the right side: the third column.
        let r = b.rects["render"];
        b.drop(r.center_top() + vec2(0.0, 10.0), pos2(970.0, 400.0));
        assert_eq!(b.rects["render"], rect(667.0, 0.0, 1000.0, 800.0));
        assert_eq!((b.rects["objects"].width(), b.rects["cells"].width()), (333.0, 334.0));
    }

    #[test]
    fn drop_on_the_cross() {
        let mut b = Bench::new();
        // The middle: they change places.
        b.drop(pos2(700.0, 10.0), pos2(250.0, 400.0));
        assert_eq!((b.rects["render"], b.rects["objects"]), (rect(0.0, 0.0, 500.0, 800.0), rect(500.0, 0.0, 1000.0, 400.0)));
        // The lower target of a window: under it.
        b.drop(pos2(700.0, 410.0), pos2(250.0, 450.0));
        assert_eq!((b.rects["cells"], b.rects["objects"]), (rect(0.0, 400.0, 500.0, 800.0), rect(500.0, 0.0, 1000.0, 800.0)));
    }

    #[test]
    fn click_and_body_do_not_tear_off() {
        let mut b = Bench::new();
        b.drop(pos2(700.0, 10.0), pos2(703.0, 11.0));
        assert_eq!(b.l, Layout::default());
        b.drop(pos2(700.0, 200.0), pos2(300.0, 300.0));
        assert_eq!(b.l, Layout::default(), "only the title moves a docked window");
    }

    #[test]
    fn title_button_and_menu() {
        let mut b = Bench::new();
        b.click(pos2(515.0, 12.0));
        assert!(!b.l.is_docked("render"), "undocked by the button");
        b.frame(Vec::new());
        let r = b.rects["render"];
        assert!(r.top() > 100.0, "{r:?}");
        // The same button of a floating window opens the places; the first is the column at the left.
        b.click(r.min + vec2(38.0, 12.0));
        b.click(r.min + vec2(60.0, 42.0));
        assert!(b.l.is_docked("render"), "{}", b.l.to_text());
        // The right button on a title.
        let mut b = Bench::new();
        let p = pos2(700.0, 10.0);
        b.to(p);
        b.press(p, PointerButton::Secondary, true);
        b.press(p, PointerButton::Secondary, false);
        b.frame(Vec::new());
        b.click(p + vec2(20.0, 18.0));
        assert!(!b.l.is_docked("render"), "undocked by the menu");
    }

    #[test]
    fn lines_between() {
        let mut b = Bench::new();
        b.drop(pos2(500.0, 300.0), pos2(300.0, 300.0));
        assert_eq!((b.rects["objects"].right(), b.rects["render"].left(), b.rects["cells"].left()), (300.0, 300.0, 300.0));
        // The line of the right side, at the title of the lower window.
        b.drop(pos2(800.0, 401.0), pos2(800.0, 600.0));
        assert_eq!((b.rects["render"].bottom(), b.rects["cells"].top(), b.rects["objects"].right()), (600.0, 600.0, 300.0));
        // Of three columns only the neighbours change.
        b.l = Layout::ready(Ready::Columns);
        (0..2).for_each(|_| b.frame(Vec::new()));
        b.drop(pos2(730.0, 300.0), pos2(600.0, 300.0));
        assert_eq!((b.rects["objects"].right(), b.rects["render"].right(), b.rects["cells"].left()), (270.0, 600.0, 600.0));
    }

    #[test]
    fn double_click_fills() {
        let mut b = Bench::new();
        let p = pos2(700.0, 10.0);
        let twice = |b: &mut Bench| {
            b.time += 1.0;
            b.to(p);
            [true, false, true, false].into_iter().for_each(|d| b.button(p, d));
            (0..2).for_each(|_| b.frame(Vec::new()));
        };
        twice(&mut b);
        assert_eq!((b.rects.get("render"), b.rects.len()), (Some(&AREA), 1));
        twice(&mut b);
        assert_eq!((&b.l, b.rects.len()), (&Layout::default(), 3), "back to its place");
        // A window opened meanwhile is not left behind.
        b.open.retain(|n| *n != "cells");
        twice(&mut b);
        b.open.push("cells");
        (0..2).for_each(|_| b.frame(Vec::new()));
        assert_eq!(b.rects.len(), 3);
    }

    /// Esc is for the window on top, and first for a list opened in it.
    #[test]
    fn escape_closes_the_top_window() {
        let ctx = egui::Context::default();
        let ids = [Id::new("one"), Id::new("two")];
        let show = |ids: &[Id], esc: bool| {
            let key = Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
            let input = egui::RawInput { events: if esc { vec![key] } else { Vec::new() }, ..Default::default() };
            let mut hit = [false; 2];
            let _ = ctx.run(input, |ctx| {
                for (id, hit) in ids.iter().zip(&mut hit) {
                    *hit = super::escape(ctx, *id);
                    window(ctx, "w").id(*id).show(ctx, |ui| ui.label("x"));
                }
            });
            hit
        };
        let frame = |esc| show(&ids, esc);
        frame(false);
        assert_eq!(frame(false), [false, false]);
        assert_eq!(frame(true), [false, true]);
        // The second one is closed, the next key is for the first.
        show(&ids[..1], false);
        show(&ids[..1], false);
        assert_eq!(show(&ids[..1], true), [true, false]);
        frame(false);
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, ids[0]));
        frame(false);
        assert_eq!(frame(true), [true, false]);
        ctx.memory_mut(|m| m.open_popup(Id::new("list")));
        assert_eq!(frame(true), [false, false]);
    }
}
