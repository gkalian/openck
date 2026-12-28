//! Landscape editing over the Render Window: the mode, its brush and its settings window (docs/ck/land-edit.md).

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui::{self, Color32, Key, PointerButton, RichText};
use glam::{Vec2, Vec3};
use openck_esp::Sig;
use openck_mesh::dds::Dds;
use openck_plugins::GlobalId;
use openck_session::{Brush, LAND_SPACING, LandStroke, LandTool, LandUse, SceneCell, SceneLand, Session};

use super::flow::FlowEdit;
use super::gizmo::Screen;
use super::{Ground, Mods, Outcome, PLAIN, RenderWindow};
use crate::batch::{Choices, combo, forms};
use crate::dock;
use crate::i18n::tl;
use crate::render::made::{self, CELL};
use crate::render::{Line, Renderer};

/// The CK's iLandscapeBrushSizeMin and iLandscapeBrushSizeMax.
const RADII: std::ops::RangeInclusive<f32> = 1.0..=15.0;
/// Units of height in one point of the pointer's way.
const LIFT: f32 = 8.0;
/// Seconds between two passes of smoothing.
const PASS: f32 = 0.1;
/// Points of the pointer's way that change the radius by one, with `\` held.
const RADIUS_WAY: f32 = 12.0;
/// The side of the texture's picture.
const PICTURE: f32 = 128.0;
const BRUSH: [u8; 4] = [255, 60, 60, 255];
const CORE: [u8; 4] = [255, 190, 60, 255];

/// ⚠ Ours: the colours of the CK's sixteen swatches (uDefColor00–15) are not read from it.
const SWATCHES: [[u8; 3]; 16] = [
    [255, 255, 255],
    [224, 224, 224],
    [192, 192, 192],
    [160, 160, 160],
    [128, 128, 128],
    [96, 96, 96],
    [64, 64, 64],
    [0, 0, 0],
    [200, 180, 150],
    [160, 130, 100],
    [120, 90, 60],
    [90, 110, 70],
    [130, 150, 100],
    [180, 190, 160],
    [150, 170, 190],
    [200, 210, 230],
];

/// The CK's Drawing Mode.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Height {
    /// By the pointer's way up and down.
    Delta,
    Raise,
    Lower,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shape {
    Heights,
    Flatten,
    Soften,
}

/// A stroke while its button is held.
struct Live {
    stroke: LandStroke,
    button: PointerButton,
    /// World coordinates.
    last: Vec2,
    amount: f32,
    /// The pointer's way does not move the circle: it is the amount.
    fixed: bool,
    passed: Instant,
    /// The landscapes as they were, for a cancel.
    old: HashMap<GlobalId, SceneLand>,
}

pub(super) struct LandEdit {
    pub(super) on: bool,
    /// Points of the landscape.
    radius: f32,
    /// Percent.
    falloff: f32,
    show_radius: bool,
    shape: Shape,
    height: Height,
    absolute: bool,
    value: f32,
    texture: Option<GlobalId>,
    /// Percent.
    opacity: f32,
    colors: bool,
    /// Of the left and of the right button.
    ink: [[u8; 3]; 2],
    swatches: [[u8; 3]; 16],
    live: Option<Live>,
    /// Where the brush is, in the scene.
    pub(super) at: Option<Vec3>,
    /// The cell last pointed at.
    pub(super) under: Option<GlobalId>,
    /// The list of the textures in the cell is shown.
    uses: bool,
    used: Option<(GlobalId, u64, Vec<LandUse>)>,
    list: Option<(u64, Choices)>,
    picture: Option<(GlobalId, Option<egui::TextureHandle>)>,
    pub(super) flow: FlowEdit,
}

impl Default for LandEdit {
    fn default() -> Self {
        LandEdit {
            on: false,
            radius: 5.0,
            falloff: 75.0,
            show_radius: true,
            shape: Shape::Heights,
            height: Height::Delta,
            absolute: false,
            value: 128.0,
            texture: None,
            opacity: 100.0,
            colors: false,
            ink: [[0; 3], [255; 3]],
            swatches: SWATCHES,
            live: None,
            at: None,
            under: None,
            uses: false,
            used: None,
            list: None,
            picture: None,
            flow: FlowEdit::default(),
        }
    }
}

impl LandEdit {
    /// The settings outlive the session, its forms do not.
    pub fn kept(mut self) -> LandEdit {
        self.flow.forget();
        LandEdit { live: None, at: None, under: None, used: None, list: None, picture: None, texture: None, ..self }
    }

    pub(super) fn brush(&self) -> Brush {
        if self.flow.on {
            return self.flow.brush(self.radius * LAND_SPACING);
        }
        Brush { radius: self.radius * LAND_SPACING, falloff: self.falloff / 100.0 }
    }

    /// What a button does when it is pressed on ground of the height `z`: the tool, whether the circle stays, the amount.
    fn tool(&self, button: PointerButton, z: f32) -> Option<(LandTool, bool, f32)> {
        let left = button == PointerButton::Primary;
        if self.colors {
            let rgb = self.ink[usize::from(!left)];
            return Some((LandTool::Color { rgb, strength: self.opacity / 100.0 }, false, 0.0));
        }
        if !left {
            return Some((LandTool::Paint { texture: self.texture?, strength: self.opacity / 100.0 }, false, 0.0));
        }
        Some(match (self.shape, self.height, self.absolute) {
            (Shape::Flatten, ..) => (LandTool::Level { z, up: true, down: true }, false, 0.0),
            (Shape::Soften, ..) => (LandTool::Smooth, false, 0.0),
            (_, Height::Delta, _) => (LandTool::Raise, true, 0.0),
            (_, h, true) => (LandTool::Level { z: self.value, up: h == Height::Raise, down: h == Height::Lower }, false, 0.0),
            (_, Height::Raise, false) => (LandTool::Raise, false, self.value),
            (_, Height::Lower, false) => (LandTool::Raise, false, -self.value),
        })
    }

    /// The keys of the CK's landscape mode; `false` for one that is not among them.
    fn key(&mut self, mods: Mods, key: Key) -> bool {
        if mods != PLAIN {
            return false;
        }
        if self.flow.on && self.flow.key(key) {
            return true;
        }
        let toggle = |s: &mut Shape, to| *s = if *s == to { Shape::Heights } else { to };
        match key {
            Key::R => {
                self.height = match self.height {
                    Height::Delta => Height::Raise,
                    Height::Raise => Height::Lower,
                    Height::Lower => Height::Delta,
                }
            }
            Key::E => self.colors = !self.colors,
            Key::F => toggle(&mut self.shape, Shape::Flatten),
            Key::S => toggle(&mut self.shape, Shape::Soften),
            Key::I => self.uses = !self.uses,
            Key::OpenBracket => self.resize(-1.0),
            Key::CloseBracket => self.resize(1.0),
            _ => {
                let digits =
                    [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
                let Some(i) = digits.iter().position(|k| *k == key) else { return false };
                self.radius = (i + 1) as f32;
            }
        }
        true
    }

    fn resize(&mut self, by: f32) {
        self.radius = (self.radius + by).clamp(*RADII.start(), *RADII.end());
    }
}

/// The height of the landscape at a point of the scene; `origin` is the scene's place in the world.
fn ground_at(cells: &[SceneCell], origin: Vec3, x: f32, y: f32) -> Option<f32> {
    let (wx, wy) = (x + origin.x, y + origin.y);
    let grid = ((wx / CELL).floor() as i32, (wy / CELL).floor() as i32);
    let h = &cells.iter().find(|c| c.grid == Some(grid))?.land.as_ref()?.heights;
    let (fx, fy) = (wx.rem_euclid(CELL) / LAND_SPACING, wy.rem_euclid(CELL) / LAND_SPACING);
    let (c, r) = ((fx as usize).min(31), (fy as usize).min(31));
    let (tx, ty) = (fx - c as f32, fy - r as f32);
    let at = |r: usize, c: usize| h.get(r * 33 + c).copied();
    let low = at(r, c)? * (1.0 - tx) + at(r, c + 1)? * tx;
    let high = at(r + 1, c)? * (1.0 - tx) + at(r + 1, c + 1)? * tx;
    Some(low * (1.0 - ty) + high * ty)
}

impl RenderWindow {
    pub fn land_mode(&self) -> bool {
        self.land.on
    }

    /// Turn the mode on or off, as the CK's H does.
    pub fn set_land_mode(&mut self, on: bool, r: Option<&mut Renderer>) {
        if let Some(r) = r {
            self.cancel_stroke(r);
        }
        if on && self.nav_mode() {
            self.set_nav_mode(false, None);
        }
        self.land.on = on;
        self.land.live = None;
        self.land.flow.forget();
        self.land.at = None;
        if on {
            self.picking = None;
            self.show.land = true;
        }
    }

    pub(super) fn drawing(&self) -> bool {
        self.land.live.is_some() || self.land.flow.drawing() || self.nav.drag.is_some()
    }

    /// The scene is read anew: the stroke was for the old one.
    pub(super) fn forget_stroke(&mut self) {
        self.land.live = None;
        self.land.used = None;
        self.land.flow.forget();
    }

    /// Show landscapes that are not in the plugin yet; returns those they have replaced.
    fn show_lands(&mut self, r: &mut Renderer, lands: Vec<(GlobalId, SceneLand)>) -> Result<Vec<(GlobalId, SceneLand)>, String> {
        let mut old = Vec::new();
        for (cell, land) in lands {
            let Some(c) = self.cells.iter_mut().find(|c| c.form == cell) else { continue };
            let Some(grid) = c.grid else { continue };
            if c.land.as_ref() == Some(&land) {
                continue;
            }
            let model = r.make(&made::land(&land, grid))?;
            old.extend(c.land.replace(land.clone()).map(|l| (cell, l)));
            if let Some(g) = self.ground.insert(cell, Ground { land, model, grass: Default::default() }) {
                r.free(g.model);
                g.grass.free(r);
            }
        }
        Ok(old)
    }

    fn cancel_stroke(&mut self, r: &mut Renderer) {
        if let Some(l) = self.land.live.take() {
            let _ = self.show_lands(r, l.old.into_iter().collect());
        }
    }

    /// The mouse while the mode is on. The camera is moved by [`RenderWindow::input`].
    pub(super) fn land_input(
        &mut self,
        ui: &egui::Ui,
        resp: &egui::Response,
        screen: &Screen,
        s: &mut Session,
        r: &mut Renderer,
        out: &mut Outcome,
    ) {
        if self.land.flow.on {
            self.flow_input(ui, resp, screen, s, out);
            return;
        }
        let typing = ui.ctx().wants_keyboard_input();
        let (pointer, delta, mods, escape, scaling) = ui.input(|i| {
            let p = &i.pointer;
            (p.latest_pos(), p.delta(), i.modifiers, i.key_pressed(Key::Escape), i.key_down(Key::Backslash))
        });
        let over = resp.contains_pointer() || self.drawing();
        let hit = pointer.filter(|_| over).and_then(|p| {
            let ray = self.ray(screen, p);
            self.hit_land(r, &ray).map(|t| ray.at(t))
        });
        let fixed = self.land.live.as_ref().is_some_and(|l| l.fixed);
        if !fixed {
            self.land.at = hit;
        }
        if let Some(p) = hit.filter(|_| !fixed) {
            let w = p + self.origin;
            let grid = ((w.x / CELL).floor() as i32, (w.y / CELL).floor() as i32);
            if let Some(c) = self.cells.iter().find(|c| c.grid == Some(grid)) {
                self.land.under = Some(c.form);
            }
        }
        if self.drawing() && escape && !typing {
            self.cancel_stroke(r);
            return;
        }
        if over && scaling && !typing && !self.drawing() {
            self.land.resize(delta.x / RADIUS_WAY);
        }

        let mut first = false;
        if !self.drawing() && resp.contains_pointer() && !mods.any() {
            let buttons = [PointerButton::Primary, PointerButton::Secondary];
            let pressed = buttons.into_iter().find(|b| ui.input(|i| i.pointer.button_pressed(*b)));
            if let (Some(button), Some(p)) = (pressed, hit) {
                match self.land.tool(button, p.z) {
                    None => out.error = Some(tl("Choose a landscape texture to paint with").into()),
                    Some((tool, fixed, amount)) => {
                        let cell = self.land.under.or(self.cell);
                        let begun = cell.map(|c| s.land_begin(c, tool));
                        if let Some(stroke) = begun.and_then(|b| self.done(b, out)) {
                            let last = (p + self.origin).truncate();
                            let passed = Instant::now();
                            self.land.live = Some(Live { stroke, button, last, amount, fixed, passed, old: HashMap::new() });
                            first = true;
                        }
                    }
                }
            }
        }
        let brush = self.land.brush();
        let origin = self.origin;
        if let Some(l) = &mut self.land.live {
            let to = match hit {
                Some(p) if !l.fixed => (p + origin).truncate(),
                _ => l.last,
            };
            if l.fixed && !first {
                l.amount -= delta.y * LIFT;
            }
            let go = if l.stroke.tool() == LandTool::Smooth {
                ui.ctx().request_repaint();
                l.passed.elapsed().as_secs_f32() >= PASS
            } else {
                (l.fixed && delta.y != 0.0) || to != l.last
            };
            if first || go {
                let drawn = s.land_draw(&mut l.stroke, brush, l.last.to_array(), to.to_array(), l.amount);
                l.last = to;
                l.passed = Instant::now();
                match drawn.map_err(|e| e.to_string()).and_then(|v| self.show_lands(r, v)) {
                    Ok(old) => {
                        let l = self.land.live.as_mut().unwrap();
                        for (cell, land) in old {
                            l.old.entry(cell).or_insert(land);
                        }
                    }
                    Err(e) => {
                        out.error = Some(e);
                        self.cancel_stroke(r);
                    }
                }
            }
        }
        if let Some(b) = self.land.live.as_ref().map(|l| l.button)
            && !ui.input(|i| i.pointer.button_down(b))
        {
            let l = self.land.live.take().unwrap();
            // On an error `done` has the scene read again.
            if let Some(changed) = self.done(s.land_commit(l.stroke), out) {
                out.changed |= changed;
            }
        }
    }

    /// `false`: the key is one of the common ones.
    pub(super) fn land_key(&mut self, mods: Mods, key: Key, r: &mut Renderer) -> bool {
        if (mods, key) == (PLAIN, Key::H) {
            self.set_land_mode(!self.land.on, Some(r));
            return true;
        }
        self.land.on && self.land.key(mods, key)
    }

    /// The circle of the brush on the ground, and the one inside which the strength is full.
    pub(super) fn push_brush(&self, out: &mut Vec<Line>) {
        const N: usize = 64;
        let Some(at) = self.land.at.filter(|_| self.land.on && self.land.show_radius) else { return };
        let brush = self.land.brush();
        for (radius, color) in [(brush.radius, BRUSH), (brush.radius * (1.0 - brush.falloff), CORE)] {
            if radius < 1.0 {
                continue;
            }
            let point = |i: usize| {
                let (sin, cos) = (i as f32 / N as f32 * std::f32::consts::TAU).sin_cos();
                let (x, y) = (at.x + radius * cos, at.y + radius * sin);
                let z = if self.land.flow.on { at.z } else { ground_at(&self.cells, self.origin, x, y).unwrap_or(at.z) };
                Vec3::new(x, y, z + 8.0)
            };
            out.extend((0..N).map(|i| Line { a: point(i), b: point(i + 1), color }));
        }
    }

    pub(super) fn land_status(&self, s: &Session) -> String {
        let l = &self.land;
        let Some(p) = l.at else { return format!("{}  (H)", tl("Landscape editing")) };
        let w = p + self.origin;
        let z = ground_at(&self.cells, self.origin, p.x, p.y).unwrap_or(p.z);
        let cell = l.under.map(|c| s.editor_id(c)).unwrap_or_default();
        let mut t = format!("{:.0}, {:.0}  {}: {z:.0}", w.x, w.y, tl("Height"));
        t += &format!("  ({}, {}) {cell}  {}: {:.0}", (w.x / CELL).floor(), (w.y / CELL).floor(), tl("Radius"), l.radius);
        if let Some(v) = l.live.as_ref().filter(|v| v.fixed) {
            t += &format!("  {:+.0}", v.amount);
        }
        t
    }

    /// The CK's Landscape Edit Settings.
    pub fn land_window(&mut self, ctx: &egui::Context, s: &mut Session, generation: u64) -> Outcome {
        let mut out = Outcome::default();
        if !self.land.on {
            return out;
        }
        let mut open = true;
        dock::window(ctx, tl("Landscape Edit Settings"))
            .id(egui::Id::new("land_edit"))
            .open(&mut open)
            .default_width(330.0)
            .resizable(false)
            .show(ctx, |ui| self.land_settings(ui, s, generation, &mut out));
        if !open {
            self.set_land_mode(false, None);
        }
        out
    }

    fn land_settings(&mut self, ui: &mut egui::Ui, s: &mut Session, generation: u64, out: &mut Outcome) {
        let l = &mut self.land;
        egui::Grid::new("land_brush").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(tl("Edit radius"));
            ui.add(egui::Slider::new(&mut l.radius, RADII).step_by(1.0)).on_hover_text("[ ]  1–9  \\");
            ui.end_row();
            if !l.flow.on {
                ui.label(tl("Edit falloff"));
                ui.add(egui::Slider::new(&mut l.falloff, 0.0..=100.0).suffix(" %").fixed_decimals(0));
                ui.end_row();
            }
        });
        ui.checkbox(&mut l.show_radius, tl("Show edit radius"));

        ui.separator();
        let mut flow = l.flow.on;
        let switched = ui.checkbox(&mut flow, RichText::new(tl("Water Flow Mode")).strong()).changed();
        if flow {
            self.flow_settings(ui, s);
        }
        if switched {
            self.set_flow_mode(flow);
        }
        if flow {
            return;
        }
        let l = &mut self.land;

        ui.separator();
        ui.label(RichText::new(tl("Heights: left button")).strong());
        ui.add_enabled_ui(!l.colors, |ui| {
            for (shape, label, key) in [(Shape::Flatten, "Flatten vertices", "F"), (Shape::Soften, "Soften vertices", "S")] {
                let mut on = l.shape == shape;
                if ui.checkbox(&mut on, tl(label)).on_hover_text(key).changed() {
                    l.shape = if on { shape } else { Shape::Heights };
                }
            }
            ui.add_enabled_ui(l.shape == Shape::Heights, |ui| {
                ui.horizontal(|ui| {
                    let (raise, lower) = if l.absolute { ("Raise to", "Lower to") } else { ("Raise by", "Lower by") };
                    for (h, label) in [(Height::Delta, "By the mouse"), (Height::Raise, raise), (Height::Lower, lower)] {
                        ui.radio_value(&mut l.height, h, tl(label)).on_hover_text("R");
                    }
                });
                ui.add_enabled_ui(l.height != Height::Delta, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tl("Height"));
                        ui.add(egui::DragValue::new(&mut l.value).speed(8.0).range(-60_000.0..=60_000.0));
                        ui.checkbox(&mut l.absolute, tl("Absolute height"));
                    });
                });
            });
        });

        ui.separator();
        ui.label(RichText::new(tl("Texture: right button")).strong());
        if l.list.as_ref().is_none_or(|(g, _)| *g != generation) {
            l.list = Some((generation, forms(s, &[Sig(*b"LTEX")])));
        }
        let list = &l.list.as_ref().unwrap().1;
        let name = |g: Option<GlobalId>| match g {
            None => format!("({})", tl("none")),
            Some(GlobalId(0)) => tl("Default texture").to_string(),
            Some(g) => list.iter().find(|(x, _)| *x == g).map_or_else(|| s.describe(g), |(_, t)| t.clone()),
        };
        let shown = name(l.texture);
        if let Some(i) = ui.scope(|ui| combo(ui, "land_texture", &shown, list.len(), |i| list[i].1.clone())).inner {
            l.texture = i.map(|i| list[i].0);
        }
        if l.picture.as_ref().map(|p| p.0) != l.texture {
            l.picture = l.texture.map(|g| (g, picture(ui.ctx(), s, g)));
        }
        if let Some((_, Some(t))) = &l.picture {
            ui.image((t.id(), egui::Vec2::splat(PICTURE)));
        }
        ui.horizontal(|ui| {
            ui.label(tl("Max opacity"));
            ui.add(egui::Slider::new(&mut l.opacity, 1.0..=100.0).suffix(" %").fixed_decimals(0));
        });
        let cell = l.under.or(self.cell);
        ui.checkbox(&mut l.uses, tl("Textures of the cell")).on_hover_text("I");
        if let Some(cell) = cell.filter(|_| l.uses) {
            if l.used.as_ref().is_none_or(|(c, g, _)| (*c, *g) != (cell, generation)) {
                l.used = Some((cell, generation, s.land_uses(cell)));
            }
            let quarters = ["South-west", "South-east", "North-west", "North-east"];
            egui::ScrollArea::vertical().id_salt("land_uses").max_height(220.0).show(ui, |ui| {
                egui::Grid::new("land_uses_grid").num_columns(3).striped(true).show(ui, |ui| {
                    for u in &l.used.as_ref().unwrap().2 {
                        ui.label(tl(quarters[usize::from(u.quadrant & 3)]));
                        if ui.selectable_label(l.texture == Some(u.texture), name(Some(u.texture))).clicked() {
                            l.texture = Some(u.texture);
                        }
                        ui.label(format!("{} %", (u.points * 100).div_ceil(289)));
                        ui.end_row();
                    }
                });
            });
        }

        ui.separator();
        ui.checkbox(&mut l.colors, RichText::new(tl("Edit vertex colors")).strong()).on_hover_text("E");
        ui.horizontal(|ui| {
            for (ink, label) in l.ink.iter_mut().zip(["Left button", "Right button"]) {
                ui.color_edit_button_srgb(ink);
                ui.label(tl(label));
            }
        });
        egui::Grid::new("land_swatches").spacing([3.0, 3.0]).show(ui, |ui| {
            for (i, c) in l.swatches.iter_mut().enumerate() {
                let fill = Color32::from_rgb(c[0], c[1], c[2]);
                let b = ui.add(egui::Button::new("").fill(fill).min_size(egui::vec2(30.0, 18.0)));
                let b = b.on_hover_text(tl("Left or right click takes the color; Ctrl+click keeps the left one here"));
                if b.clicked() && ui.input(|i| i.modifiers.ctrl) {
                    *c = l.ink[0];
                } else if b.clicked() {
                    l.ink[0] = *c;
                } else if b.secondary_clicked() {
                    l.ink[1] = *c;
                }
                if i % 8 == 7 {
                    ui.end_row();
                }
            }
        });

        ui.separator();
        let open = self.cells.iter().find(|c| Some(c.form) == self.cell);
        if open.is_some_and(|c| c.grid.is_none()) {
            ui.label(RichText::new(tl("An interior has no landscape")).weak());
        }
        let bare = open.filter(|c| c.grid.is_some() && c.land.is_none()).map(|c| c.form);
        if let Some(cell) = bare
            && ui.button(tl("Create the landscape of the cell")).clicked()
        {
            out.changed |= self.done(s.create_land(cell), out).is_some();
        }
        if ui.button(tl("Turn off landscape editing")).on_hover_text("H").clicked() {
            self.set_land_mode(false, None);
        }
    }
}

/// The colour texture of a landscape texture, a small level of it.
fn picture(ctx: &egui::Context, s: &Session, ltex: GlobalId) -> Option<egui::TextureHandle> {
    let file = s.fs.read(&s.land_picture(ltex)?).ok()??;
    let d = Dds::parse(&file).ok()?;
    let mip = (0..d.mip_count.max(1)).find(|m| d.width >> m <= 2 * PICTURE as u32).unwrap_or(0);
    let mut i = d.decode(&file, 0, mip).ok()?;
    // The alpha is not opacity here.
    i.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    let image = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
    Some(ctx.load_texture("land_texture", image, egui::TextureOptions::LINEAR))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: PointerButton = PointerButton::Primary;
    const RIGHT: PointerButton = PointerButton::Secondary;

    #[test]
    fn buttons() {
        let mut l = LandEdit::default();
        assert_eq!(l.tool(LEFT, 50.0), Some((LandTool::Raise, true, 0.0)));
        assert_eq!(l.tool(RIGHT, 50.0), None, "no texture is chosen");
        l.key(PLAIN, Key::R);
        assert_eq!(l.tool(LEFT, 50.0), Some((LandTool::Raise, false, 128.0)));
        l.key(PLAIN, Key::R);
        assert_eq!(l.tool(LEFT, 50.0), Some((LandTool::Raise, false, -128.0)));
        l.absolute = true;
        assert_eq!(l.tool(LEFT, 50.0), Some((LandTool::Level { z: 128.0, up: false, down: true }, false, 0.0)));
        l.key(PLAIN, Key::F);
        assert_eq!(l.tool(LEFT, 50.0), Some((LandTool::Level { z: 50.0, up: true, down: true }, false, 0.0)));
        l.key(PLAIN, Key::S);
        assert_eq!(l.tool(LEFT, 50.0), Some((LandTool::Smooth, false, 0.0)));
        l.key(PLAIN, Key::S);
        l.texture = Some(GlobalId(5));
        l.opacity = 50.0;
        assert_eq!(l.tool(RIGHT, 0.0), Some((LandTool::Paint { texture: GlobalId(5), strength: 0.5 }, false, 0.0)));
        l.key(PLAIN, Key::E);
        assert_eq!(l.tool(LEFT, 0.0), Some((LandTool::Color { rgb: [0; 3], strength: 0.5 }, false, 0.0)));
        assert_eq!(l.tool(RIGHT, 0.0), Some((LandTool::Color { rgb: [255; 3], strength: 0.5 }, false, 0.0)));
    }

    #[test]
    fn radius_keys() {
        let mut l = LandEdit::default();
        assert!(l.key(PLAIN, Key::Num1) && l.radius == 1.0);
        assert!(l.key(PLAIN, Key::OpenBracket) && l.radius == 1.0);
        assert!(l.key(PLAIN, Key::Num9) && l.radius == 9.0);
        (0..9).for_each(|_| l.resize(1.0));
        assert_eq!(l.radius, 15.0);
        assert!(!l.key(PLAIN, Key::B) && !l.key((true, false, false), Key::F), "the common keys stay");
    }

    #[test]
    fn ground_between_points() {
        let land = SceneLand {
            form: GlobalId(1),
            heights: (0..33 * 33).map(|i| (i % 33) as f32 * 8.0).collect(),
            normals: None,
            colors: None,
            quadrants: Default::default(),
        };
        let cell = SceneCell { form: GlobalId(2), grid: Some((-1, 2)), land: Some(land), water: None, water_look: None, light: None, image: None, rooms: None, refs: Vec::new() };
        let origin = Vec3::new(-CELL, 2.0 * CELL, 0.0);
        let at = |x, y| ground_at(std::slice::from_ref(&cell), origin, x, y);
        assert_eq!((at(64.0, 10.0), at(4095.9, 0.0).map(f32::round)), (Some(4.0), Some(256.0)));
        assert_eq!(at(-1.0, 0.0), None);
    }
}
