//! Water Flow Mode of the landscape settings (docs/ck/water-flow.md): brushes for the flow maps, and arrows that show them.

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui::{self, Key, PointerButton, RichText};
use glam::{Vec2, Vec3};
use openck_plugins::GlobalId;
use openck_session::{Brush, FlowMap, FlowStroke, FlowTool, Session};

use super::gizmo::Screen;
use super::{Outcome, RenderWindow, corner};
use crate::i18n::tl;
use crate::render::Line;
use crate::render::made::CELL;
use crate::render::pick::Ray;

/// Seconds between two passes of the speed and of the scale.
const PASS: f32 = 0.1;
/// What a pass adds at full strength.
const STEP: f32 = 0.1;
/// The way of the brush that gives a direction.
const WAY: f32 = 48.0;
/// Points of a map from arrow to arrow, in the open cell and round it.
const ARROWS: [usize; 2] = [4, 8];
/// The colours of the arrows by the scale.
const SMALL: [f32; 3] = [60.0, 220.0, 255.0];
const LARGE: [f32; 3] = [255.0, 225.0, 60.0];

struct Live {
    stroke: FlowStroke,
    button: PointerButton,
    last: Vec2,
    passed: Instant,
}

pub(super) struct FlowEdit {
    pub on: bool,
    direction: bool,
    speed: bool,
    scale: bool,
    /// Percent.
    strength: f32,
    /// Percent.
    falloff: f32,
    live: Option<Live>,
    /// By cell, from its corner in the scene; empty for a cell without a map.
    arrows: HashMap<GlobalId, Vec<Line>>,
}

impl Default for FlowEdit {
    fn default() -> Self {
        // iFlowStrength and iFlowFalloff of the CK are 100.
        FlowEdit { on: false, direction: true, speed: false, scale: false, strength: 100.0, falloff: 100.0, live: None, arrows: HashMap::new() }
    }
}

impl FlowEdit {
    pub fn drawing(&self) -> bool {
        self.live.is_some()
    }

    /// The scene or the maps have changed.
    pub fn forget(&mut self) {
        self.live = None;
        self.arrows.clear();
    }

    pub fn brush(&self, radius: f32) -> Brush {
        Brush { radius, falloff: self.falloff / 100.0 }
    }

    /// The CK's keys of the mode; `false` for another one.
    pub fn key(&mut self, key: Key) -> bool {
        let part = match key {
            Key::Z => &mut self.direction,
            Key::X => &mut self.speed,
            Key::C => &mut self.scale,
            _ => return false,
        };
        *part = !*part;
        true
    }

    /// A pass that stays in place: what the button does to the speed and the scale.
    fn press(&self, button: PointerButton) -> FlowTool {
        let step = self.strength / 100.0 * if button == PointerButton::Primary { STEP } else { -STEP };
        let of = |on: bool| if on { step } else { 0.0 };
        FlowTool { direction: false, speed: of(self.speed), scale: of(self.scale), strength: 0.0 }
    }

    fn turn(&self) -> FlowTool {
        FlowTool { direction: self.direction, speed: 0.0, scale: 0.0, strength: self.strength / 100.0 }
    }
}

/// Arrows over the water `z` of a cell, from its corner: longer where it is faster, more yellow where the waves are
/// larger.
fn arrows(m: &FlowMap, z: f32, every: usize) -> Vec<Line> {
    let side = CELL / 64.0;
    let mut out = Vec::new();
    for r in (every / 2..64).step_by(every) {
        for c in (every / 2..64).step_by(every) {
            let to = Vec2::from(m.direction(r, c)).normalize_or_zero();
            if to == Vec2::ZERO {
                continue;
            }
            let scale = m.scale(r, c);
            let color: [f32; 3] = std::array::from_fn(|i| SMALL[i] + (LARGE[i] - SMALL[i]) * scale);
            let color = [color[0] as u8, color[1] as u8, color[2] as u8, 255];
            let long = every as f32 * side * (0.15 + 0.65 * m.speed(r, c));
            let middle = Vec2::new(c as f32 + 0.5, 63.5 - r as f32) * side;
            let (tail, head) = (middle - to * long * 0.5, middle + to * long * 0.5);
            let wing = long * 0.3;
            let back = head - to * wing;
            let up = |p: Vec2| p.extend(z + 6.0);
            out.push(Line { a: up(tail), b: up(head), color });
            for s in [-0.6, 0.6] {
                out.push(Line { a: up(head), b: up(back + to.perp() * wing * s), color });
            }
        }
    }
    out
}

impl RenderWindow {
    pub fn set_flow_mode(&mut self, on: bool) {
        self.land.flow.forget();
        self.land.flow.on = on;
        if on {
            self.show.water = true;
        }
    }

    /// The nearest water under the pointer: the parameter of the ray and the cell.
    fn hit_water(&self, ray: &Ray) -> Option<(f32, GlobalId)> {
        let hits = self.cells.iter().filter_map(|c| {
            let at = corner(c.grid?) - self.origin + Vec3::Z * c.water?;
            let t = ray.plane(at, Vec3::Z).filter(|t| *t > 0.0)?;
            let p = ray.at(t) - at;
            (p.x >= 0.0 && p.y >= 0.0 && p.x < CELL && p.y < CELL).then_some((t, c.form))
        });
        hits.min_by(|a, b| a.0.total_cmp(&b.0))
    }

    fn arrows_of(&self, cell: GlobalId, m: &FlowMap) -> Vec<Line> {
        let z = self.cells.iter().find(|c| c.form == cell).and_then(|c| c.water).unwrap_or(0.0);
        arrows(m, z, ARROWS[usize::from(Some(cell) != self.cell)])
    }

    /// Read the maps that are not shown yet.
    fn read_flows(&mut self, s: &mut Session) {
        let new: Vec<GlobalId> =
            self.cells.iter().filter(|c| c.water.is_some() && !self.land.flow.arrows.contains_key(&c.form)).map(|c| c.form).collect();
        for cell in new {
            // A map of water that does not flow is not read by the game.
            let map = s.flow_water(cell).filter(|w| w.flows).and_then(|_| s.flow_map(cell));
            let lines = map.map_or_else(Vec::new, |m| self.arrows_of(cell, &m));
            self.land.flow.arrows.insert(cell, lines);
        }
    }

    pub(super) fn push_flows(&self, out: &mut Vec<Line>) {
        if !self.land.on || !self.land.flow.on || !self.show.water {
            return;
        }
        for c in &self.cells {
            let (Some(grid), Some(lines)) = (c.grid, self.land.flow.arrows.get(&c.form)) else { continue };
            let at = corner(grid) - self.origin;
            out.extend(lines.iter().map(|l| Line { a: l.a + at, b: l.b + at, color: l.color }));
        }
    }

    /// The mouse in Water Flow Mode: the left button adds speed and scale, the right one takes them away, both turn the
    /// water along the way.
    pub(super) fn flow_input(&mut self, ui: &egui::Ui, resp: &egui::Response, screen: &Screen, s: &mut Session, out: &mut Outcome) {
        self.read_flows(s);
        let (pointer, mods, escape) = ui.input(|i| (i.pointer.latest_pos(), i.modifiers, i.key_pressed(Key::Escape)));
        let over = resp.contains_pointer() || self.land.flow.drawing();
        let hit = pointer.filter(|_| over).and_then(|p| {
            let ray = self.ray(screen, p);
            self.hit_water(&ray).map(|(t, cell)| (ray.at(t), cell))
        });
        self.land.at = hit.map(|h| h.0);
        if let Some((_, cell)) = hit {
            self.land.under = Some(cell);
        }
        if self.land.flow.drawing() && escape {
            self.land.flow.forget();
            return;
        }
        if !self.land.flow.drawing() && resp.contains_pointer() && !mods.any() {
            let buttons = [PointerButton::Primary, PointerButton::Secondary];
            let pressed = buttons.into_iter().find(|b| ui.input(|i| i.pointer.button_pressed(*b)));
            if let (Some(button), Some((p, cell))) = (pressed, hit)
                && let Some(stroke) = self.done(s.flow_begin(cell), out)
            {
                let long_ago = Instant::now().checked_sub(std::time::Duration::from_secs(1)).unwrap_or_else(Instant::now);
                self.land.flow.live = Some(Live { stroke, button, last: (p + self.origin).truncate(), passed: long_ago });
            }
        }
        let brush = self.land.flow.brush(self.land.brush().radius);
        let origin = self.origin;
        let (press, turn) = (self.land.flow.live.as_ref().map(|l| self.land.flow.press(l.button)), self.land.flow.turn());
        let mut drawn = Vec::new();
        if let (Some(l), Some((p, _))) = (&mut self.land.flow.live, hit) {
            let to = (p + origin).truncate();
            if to.distance(l.last) >= WAY {
                drawn.extend(s.flow_draw(&mut l.stroke, turn, brush, l.last.to_array(), to.to_array()));
                l.last = to;
            }
            if l.passed.elapsed().as_secs_f32() >= PASS {
                l.passed = Instant::now();
                drawn.extend(s.flow_draw(&mut l.stroke, press.unwrap_or(turn), brush, to.to_array(), to.to_array()));
            }
            ui.ctx().request_repaint();
        }
        for (cell, m) in drawn {
            let lines = self.arrows_of(cell, &m);
            self.land.flow.arrows.insert(cell, lines);
        }
        if let Some(b) = self.land.flow.live.as_ref().map(|l| l.button)
            && !ui.input(|i| i.pointer.button_down(b))
        {
            let l = self.land.flow.live.take().unwrap();
            out.changed |= s.flow_commit(l.stroke);
        }
    }

    pub(super) fn flow_settings(&mut self, ui: &mut egui::Ui, s: &Session) {
        let f = &mut self.land.flow;
        ui.add_enabled_ui(f.on, |ui| {
            for (part, label, key) in
                [(&mut f.direction, "Adjust flow direction", "Z"), (&mut f.speed, "Adjust flow speed", "X"), (&mut f.scale, "Adjust flow scale", "C")]
            {
                ui.checkbox(part, tl(label)).on_hover_text(key);
            }
            egui::Grid::new("flow_brush").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                for (value, label) in [(&mut f.strength, "Edit strength"), (&mut f.falloff, "Edit falloff")] {
                    ui.label(tl(label));
                    ui.add(egui::Slider::new(value, 0.0..=100.0).suffix(" %").fixed_decimals(0));
                    ui.end_row();
                }
            });
        });
        if !f.on {
            return;
        }
        ui.label(RichText::new(tl("Left button: more, right button: less")).weak());
        let water = self.land.under.or(self.cell).map(|c| s.flow_water(c));
        let text = match water {
            Some(Some(w)) if w.flows => s.describe(w.form),
            Some(Some(w)) => format!("{}: {}", s.describe(w.form), tl("Enable Flowmap is off")),
            _ => tl("The cell has no water").to_string(),
        };
        ui.add(egui::Label::new(RichText::new(text).weak()).wrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_point_along() {
        let a = arrows(&FlowMap::still(270.0), 100.0, 8);
        assert_eq!(a.len(), 8 * 8 * 3);
        let d = a[0].b - a[0].a;
        assert!(d.y > 400.0 && d.x.abs() < 5.0 && d.z == 0.0, "to the north: {d}");
        assert!(a.iter().all(|l| l.a.z == 106.0 && l.a.x > 0.0 && l.a.x < CELL && l.b.y > 0.0 && l.b.y < CELL));
        assert!(a[0].a.y > a[a.len() - 1].a.y, "the first row is the north one");
    }

    #[test]
    fn buttons() {
        let mut f = FlowEdit::default();
        assert!(f.key(Key::X) && f.key(Key::Z) && !f.key(Key::R));
        f.strength = 50.0;
        let t = f.press(PointerButton::Primary);
        assert_eq!((t.speed, t.scale, f.turn().direction), (0.05, 0.0, false));
        assert_eq!(f.press(PointerButton::Secondary).speed, -0.05);
    }
}
