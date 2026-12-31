//! The window of an idle animation (dialog 302 of the CK, docs/ck/form-windows.md#анимации): the tree of the idles beside
//! the fields of the open one.

use std::collections::HashSet;

use eframe::egui::emath::GuiRounding;
use eframe::egui::{self, Ui};
use openck_plugins::GlobalId;
use openck_session::{Form, Idles, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::idle_menu::{self, Ask};
use crate::layout::{self, button, tick};
use crate::tree_drag;

const FLAGS: &str = "Flags";
const LOOP: [&str; 2] = ["Min", "Max"];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    File(String),
    Action(String, GlobalId),
    Idle(GlobalId),
}

/// The tree and what of it is unfolded.
#[derive(Default)]
pub struct Tree {
    all: Option<Idles>,
    /// The behavior files as they are written, by the small letters they are sorted by.
    names: std::collections::HashMap<String, String>,
    open: HashSet<Key>,
    /// The idle the tree was last unfolded for.
    shown: Option<GlobalId>,
    /// Behavior files put in here, with nothing in them yet.
    files: Vec<String>,
    pub ask: Option<Ask>,
}

impl Tree {
    /// The records may have changed.
    pub fn stale(&mut self) {
        self.all = None;
    }

    #[cfg(test)]
    pub fn read(s: &mut Session) -> Tree {
        Tree { all: Some(s.idles()), ..Tree::default() }
    }

    pub fn node(&self, g: GlobalId) -> Option<&openck_session::IdleNode> {
        self.all.as_ref()?.nodes.get(&g)
    }

    /// The behavior file a line lies in, as it is written.
    pub fn file(&self, key: &Key) -> String {
        let of = |f: &str| {
            let own = self.files.iter().find(|x| x.eq_ignore_ascii_case(f));
            let used = || self.all.as_ref()?.nodes.values().map(|n| &n.file).find(|x| x.eq_ignore_ascii_case(f));
            own.or_else(used).map_or_else(|| f.to_string(), String::clone)
        };
        match key {
            Key::File(f) | Key::Action(f, _) => of(f),
            Key::Idle(g) => of(self.all.as_ref().map_or("", |a| a.file(*g))),
        }
    }

    pub fn add_file(&mut self, name: &str) {
        if !self.files.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            self.files.push(name.into());
        }
        self.open.insert(Key::File(name.to_lowercase()));
    }

    /// Unfold everything the idle lies in; its top is under the file and the action.
    fn reveal(&mut self, g: GlobalId) {
        let Some(all) = &self.all else { return };
        let mut at = g;
        for _ in 0..all.nodes.len() {
            let Some(n) = all.nodes.get(&at) else { return };
            match n.parent {
                Some(p) if all.nodes.contains_key(&p) => {
                    self.open.insert(Key::Idle(p));
                    at = p;
                }
                p => {
                    let file = n.file.to_lowercase();
                    self.open.insert(Key::Action(file.clone(), p.unwrap_or(GlobalId(0))));
                    self.open.insert(Key::File(file));
                    return;
                }
            }
        }
    }

    /// The lines from the top down: the depth, the text and whether there is something under it.
    pub fn lines(&self, s: &Session) -> Vec<(usize, Key, String, bool)> {
        let Some(all) = &self.all else { return Vec::new() };
        let mut tops: Vec<(&String, Option<GlobalId>)> = all.children.keys().filter(|k| !k.0.is_some_and(|p| all.nodes.contains_key(&p))).map(|k| (&k.1, k.0)).collect();
        tops.sort_by_cached_key(|t| (t.0.clone(), t.1.map(|g| s.editor_id(g))));
        let mut out = Vec::new();
        let mut last = None;
        for (file, action) in tops {
            let top = Key::File(file.clone());
            if last != Some(file) {
                last = Some(file);
                let name = if file.is_empty() { tl("NONE").to_string() } else { self.names.get(file).unwrap_or(file).clone() };
                out.push((0, top.clone(), name, true));
            }
            if !self.open.contains(&top) {
                continue;
            }
            let key = Key::Action(file.clone(), action.unwrap_or(GlobalId(0)));
            out.push((1, key.clone(), action.map_or_else(|| tl("NONE").to_string(), |g| s.editor_id(g)), true));
            if !self.open.contains(&key) {
                continue;
            }
            let mut stack: Vec<(usize, GlobalId)> = all.children[&(action, file.clone())].iter().rev().map(|g| (2, *g)).collect();
            while let Some((depth, g)) = stack.pop() {
                let kids = all.under(g);
                let n = &all.nodes[&g];
                let mut text = if n.edid.is_empty() { g.to_string() } else { n.edid.clone() };
                // The marks of the CK: changed and deleted.
                for (on, mark) in [(n.active, " *"), (n.deleted, " D")] {
                    if on {
                        text.push_str(mark);
                    }
                }
                out.push((depth, Key::Idle(g), text, !kids.is_empty()));
                // Broken data may have a loop of parents.
                if self.open.contains(&Key::Idle(g)) && depth < 64 {
                    stack.extend(kids.iter().rev().map(|k| (depth + 1, *k)));
                }
            }
        }
        for f in self.files.iter().filter(|f| !out.iter().any(|l| l.1 == Key::File(f.to_lowercase()))).collect::<Vec<_>>() {
            out.push((0, Key::File(f.to_lowercase()), f.clone(), false));
        }
        out
    }
}

/// How the first idle of every behavior file writes it.
fn spelled(all: &Idles) -> std::collections::HashMap<String, String> {
    let mut nodes: Vec<_> = all.nodes.iter().filter(|n| !n.1.file.is_empty()).collect();
    nodes.sort_by_key(|n| *n.0);
    let mut out = std::collections::HashMap::new();
    for (_, n) in nodes {
        out.entry(n.file.to_lowercase()).or_insert_with(|| n.file.clone());
    }
    out
}

/// The idle the window opens with from the menu: the first one of the tree.
pub fn first(s: &mut Session) -> Option<GlobalId> {
    let all = s.idles();
    let tops = all.children.iter().filter(|(k, v)| !k.1.is_empty() && !v.is_empty() && !k.0.is_some_and(|p| all.nodes.contains_key(&p)));
    tops.min_by_key(|(k, _)| (k.1.clone(), k.0.map(|g| s.editor_id(g)))).map(|(_, v)| v[0])
}

pub fn tree(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut t = std::mem::take(&mut view.idles);
    if t.all.is_none() {
        let all = s.idles();
        t.names = spelled(&all);
        t.all = Some(all);
    }
    let jump = t.shown != Some(form.form);
    if jump {
        t.shown = Some(form.form);
        t.reveal(form.form);
    }
    let lines = t.lines(s);
    let rect = ui.max_rect();
    let v = ui.visuals().clone();
    ui.painter().rect(rect, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(2.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    // The tree is there to look around: a form that cannot be edited does not close it.
    const ROW: f32 = 17.0;
    inner.spacing_mut().item_spacing.y = 0.0;
    let mut area = egui::ScrollArea::both().id_salt("idles").auto_shrink(false);
    if let Some(i) = lines.iter().position(|l| l.1 == Key::Idle(form.form)).filter(|_| jump) {
        area = area.vertical_scroll_offset((i as f32 - 8.0).max(0.0) * ROW);
    }
    let (mut act, mut dropped) = (None, None);
    let id = ui.id().with("idle drag");
    area.show_rows(&mut inner, ROW, lines.len(), |ui, rows| {
        for (depth, key, text, full) in &lines[rows] {
            let r = line(ui, ROW, *depth, full.then(|| t.open.contains(key)), text, *key == Key::Idle(form.form));
            if r.0 && !t.open.remove(key) {
                t.open.insert(key.clone());
            }
            if let (Key::Idle(g), true) = (key, r.1)
                && *g != form.form
            {
                view.open = Some(*g);
            }
            r.2.context_menu(|ui| act = idle_menu::menu(ui, &t, key).map(|a| (key.clone(), a)).or(act.take()));
            let sorted = matches!(key, Key::Idle(g) if t.node(*g).is_some());
            if let Some((from, z)) = tree_drag::line(ui, id, &r.2, key, *full, sorted) {
                dropped = Some((from, key.clone(), z));
            }
        }
        tree_drag::done::<Key>(ui, id);
    });
    // The keys of the CK's tree are for the idle of the window.
    if act.is_none() && t.ask.is_none() && ui.is_enabled() && ui.rect_contains_pointer(rect) && ui.memory(|m| m.focused().is_none()) {
        let key = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        if key(egui::Modifiers::NONE, egui::Key::Delete) {
            act = Some((Key::Idle(form.form), idle_menu::Act::Delete));
        } else if key(egui::Modifiers::COMMAND, egui::Key::D) {
            act = Some((Key::Idle(form.form), idle_menu::Act::Duplicate));
        }
    }
    if let Some((key, a)) = act {
        idle_menu::act(s, view, &mut t, &key, a);
    }
    if let Some((from, to, z)) = dropped {
        idle_menu::drop(s, view, &mut t, &from, &to, z);
    }
    idle_menu::ask(ui, s, form, view, &mut t);
    // The lists of the view were made anew when something was changed.
    view.idles = t;
}

/// A line of a tree with its sign, `None` for a leaf: whether it is to be folded and whether it is chosen.
pub fn line(ui: &mut Ui, h: f32, depth: usize, open: Option<bool>, text: &str, on: bool) -> (bool, bool, egui::Response) {
    let v = ui.visuals().clone();
    let ink = ui.visuals().widgets.inactive.fg_stroke.color;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let g = ui.painter().layout_no_wrap(text.to_string(), font, if on { v.selection.stroke.color } else { ink });
    let x = depth as f32 * 15.0 + 18.0;
    let (r, hit) = ui.allocate_exact_size(egui::vec2((x + g.size().x + 8.0).max(ui.available_width()), h), egui::Sense::click());
    let at = egui::pos2(r.left() + x, r.center().y - g.size().y / 2.0).round();
    if on {
        ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(at.x - 2.0, r.top()), egui::vec2(g.size().x + 5.0, h)), 0.0, v.selection.bg_fill);
    }
    ui.painter().galley(at, g, ink);
    let sign = egui::Rect::from_center_size(egui::pos2(at.x - 10.0, r.center().y), egui::vec2(9.0, 9.0)).round_ui();
    if let Some(open) = open {
        // The box with a plus or a minus of the system's tree.
        ui.painter().rect(sign, 0.0, v.extreme_bg_color, egui::Stroke::new(1.0_f32, ink.gamma_multiply(0.6)), egui::StrokeKind::Inside);
        let c = sign.center();
        let s = egui::Stroke::new(1.0_f32, ink);
        ui.painter().line_segment([egui::pos2(c.x - 2.5, c.y), egui::pos2(c.x + 2.5, c.y)], s);
        if !open {
            ui.painter().line_segment([egui::pos2(c.x, c.y - 2.5), egui::pos2(c.x, c.y + 2.5)], s);
        }
    }
    let on_sign = hit.interact_pointer_pos().is_some_and(|p| sign.expand(3.0).contains(p));
    let turn = open.is_some() && (hit.clicked() && on_sign || hit.double_clicked());
    (turn, hit.clicked() && !on_sign || hit.secondary_clicked(), hit)
}

pub fn shift<const UP: bool>(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let near = view.idles.all.as_ref().map_or(&[][..], |a| a.siblings(form.form));
    let edge = if UP { near.first() } else { near.last() };
    // The order is of the plugin, not of this window: what is typed here has to be written first.
    let can = edge.is_some_and(|e| *e != form.form) && !form.is_changed();
    let hit = ui.add_enabled_ui(can, |ui| button(ui, tl(if UP { "Move Up" } else { "Move Down" })).clicked()).inner;
    if hit {
        let r = s.idle_shift(form.form, UP);
        let done = r.is_ok();
        view.note(r);
        if done {
            view.idles.stale();
            view.moved = true;
        }
    }
}

fn part(form: &Form, at: usize) -> u8 {
    form.bytes(b"DATA").and_then(|b| b.get(at).copied()).unwrap_or(0)
}

/// A sequence has no animation of its own.
pub fn single(form: &Form, _: &FormView) -> bool {
    part(form, 2) >> 1 & 1 == 0
}

pub fn finite(form: &Form, view: &FormView) -> bool {
    single(form, view) && !(part(form, 0) == 255 && part(form, 1) == 255)
}

pub fn forever(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if !single(form, view) {
        ui.disable();
    }
    let mut on = part(form, 0) == 255 && part(form, 1) == 255;
    if tick(ui, &mut on, "Loop Forever")
        && let Some(mut b) = form.bytes(b"DATA").filter(|b| b.len() > 1)
    {
        b[..2].fill(if on { 255 } else { 0 });
        view.note(form.set_bytes(b"DATA", Some(&b)));
    }
}

/// Seconds of a loop: `K` is the least and the most.
pub fn seconds<const K: usize>(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut x = part(form, K);
    let size = ui.available_size();
    let on = finite(form, view);
    if ui.add_enabled_ui(on, |ui| ui.add_sized(size, egui::DragValue::new(&mut x).speed(1.0))).inner.on_hover_text(tl(LOOP[K])).changed()
        && let Some(mut b) = form.bytes(b"DATA").filter(|b| b.len() > K)
    {
        b[K] = x;
        view.note(form.set_bytes(b"DATA", Some(&b)));
    }
}

/// Sequence, Blocking, No attacking: a sequence loses the animation and the loop, as in the CK.
pub fn flag<const BIT: u8>(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let name = match BIT {
        1 => "Sequence",
        2 => "No attacking",
        _ => "Blocking",
    };
    let mut on = part(form, 2) >> BIT & 1 == 1;
    if tick(ui, &mut on, name) {
        layout::change(form, view, b"DATA", FLAGS, |v| {
            if let openck_model::Value::Int(x) = v {
                *x ^= 1 << BIT;
            }
            true
        });
        if BIT == 1 && on {
            if let Some(mut b) = form.bytes(b"DATA").filter(|b| b.len() > 1) {
                b[..2].fill(0);
                view.note(form.set_bytes(b"DATA", Some(&b)));
            }
            view.note(form.set_bytes(b"ENAM", None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_esp::Sig;
    use openck_session::{Active, OpenOptions};

    #[test]
    fn idles_of_the_game() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-idle-test.esp".into()) }).unwrap();
        let ids = s.forms_of(Sig(*b"IDLE"));
        let mut t = Tree { all: Some(s.idles()), ..Tree::default() };
        // Every idle has its line once what it lies in is unfolded.
        ids.iter().for_each(|g| t.reveal(*g));
        let lines = t.lines(&s);
        let seen: HashSet<GlobalId> = lines.iter().filter_map(|l| if let Key::Idle(g) = l.1 { Some(g) } else { None }).collect();
        assert_eq!(seen.len(), ids.len());
        // Besides them only the files and the actions.
        let all = t.all.as_ref().unwrap();
        let tops: Vec<_> = all.children.keys().filter(|k| !k.0.is_some_and(|p| all.nodes.contains_key(&p))).collect();
        let files: HashSet<_> = tops.iter().map(|k| &k.1).collect();
        assert_eq!(lines.len(), ids.len() + tops.len() + files.len());
        let names = spelled(all);
        assert_eq!(names["actors\\ambient\\chicken\\behaviors\\chickenbehavior.hkx"], "Actors\\Ambient\\Chicken\\Behaviors\\ChickenBehavior.hkx");
        assert!(first(&mut s).is_some_and(|g| all.file(g).to_lowercase().contains("chicken")));
        // Down and up again: the order is as it was.
        let all = s.idles();
        let was = all.children.values().find(|c| c.len() > 3).unwrap().clone();
        s.idle_shift(was[1], false).unwrap();
        let now = s.idles().siblings(was[1]).to_vec();
        assert_eq!((now[1], now[2], now.len()), (was[2], was[1], was.len()));
        assert_eq!(now[3..], was[3..]);
        s.idle_shift(was[1], true).unwrap();
        assert_eq!(s.idles().siblings(was[1]), was);
        assert!(s.idle_shift(was[0], true).is_err());
        // What the active plugin has got is marked.
        let mut t = Tree::read(&mut s);
        t.reveal(was[1]);
        let text = |g: GlobalId| t.lines(&s).into_iter().find(|l| l.1 == Key::Idle(g)).unwrap().2;
        assert_eq!(text(was[1]), format!("{} *", s.editor_id(was[1])));
        assert_eq!(text(was[0]), s.editor_id(was[0]));
        s.undo().unwrap();
        s.undo().unwrap();
        assert_eq!(s.idles().siblings(was[1]), was);
    }
}
