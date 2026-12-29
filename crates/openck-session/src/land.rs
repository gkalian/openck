//! Landscape editing of the Render Window (docs/ck/land-edit.md). A stroke lives in the window while the button is
//! held: [`Session::land_draw`] shows it, and only [`Session::land_commit`] writes the plugin, as one undo step.

use std::collections::BTreeMap;

use openck_esp::{FormId, Sig};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;
use openck_world::land::format::{Land, Layer, SPACING};
use openck_world::land::terrain::{Fill, Op, State, Stroke, Terrain, apply_edits, exterior_of};
use openck_world::{CellPart, World};

use crate::scene::SceneLand;
use crate::{Result, Session, other};

/// Units between two points of the landscape.
pub const LAND_SPACING: f32 = SPACING;

/// How much of the way to the neighbours one pass of smoothing goes.
const SMOOTHING: f32 = 0.5;

/// What a stroke does with the points it passes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LandTool {
    /// By the amount of [`Session::land_draw`]: the whole way of the pointer, not a step of it.
    Raise,
    /// To a height; `up` and `down` tell which points may move.
    Level { z: f32, up: bool, down: bool },
    /// Every call of [`Session::land_draw`] smooths once more.
    Smooth,
    /// `strength` 0..1 is the most a stroke gives, however many times it passes a point.
    Color { rgb: [u8; 3], strength: f32 },
    /// The null form is the default texture.
    Paint { texture: GlobalId, strength: f32 },
}

/// The circle of the brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    /// Game units.
    pub radius: f32,
    /// The part of the radius the strength falls off in, 0..1.
    pub falloff: f32,
}

/// A stroke that is being drawn.
pub struct LandStroke {
    space: GlobalId,
    tool: LandTool,
    /// The cells before the stroke; for smoothing, before the next pass.
    before: State,
    after: State,
    /// The strongest weight each world point has got.
    mask: BTreeMap<(i32, i32), f32>,
}

/// A texture of a landscape quadrant and how many of its 289 points show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LandUse {
    pub quadrant: u8,
    /// The null form is the default texture.
    pub texture: GlobalId,
    pub points: usize,
}

impl LandStroke {
    pub fn tool(&self) -> LandTool {
        self.tool
    }
}

impl Session {
    /// The landscape of `space` as the active plugin will see it when it has all the masters it needs.
    pub(crate) fn terrain(&self, world: &World, space: GlobalId, state: State, f: impl FnOnce(&mut Terrain) -> Result<()>) -> Result<State> {
        let strings = &self.strings;
        let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> {
            Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec())
        };
        // The terrain borrows from `world` and from the set.
        let mut t = Terrain::new(world, &self.set, self.active, space, Some(&lookup)).resume(state);
        f(&mut t)?;
        Ok(t.into_state())
    }

    /// Begin a stroke in the world `cell` belongs to; an interior has no landscape.
    pub fn land_begin(&mut self, cell: GlobalId, tool: LandTool) -> Result<LandStroke> {
        let Some((space, ..)) = exterior_of(self.build_world()?, cell) else {
            return other(pick("an interior has no landscape", "в интерьере нет ландшафта"));
        };
        if let LandTool::Paint { texture, .. } = tool
            && texture.0 != 0
            && self.base_version(texture).is_none()
        {
            return other(tr!("texture {} is only in the plugins after the active one",
                "текстура {} есть только в плагинах после активного", self.describe(texture)));
        }
        Ok(LandStroke { space, tool, before: State::default(), after: State::default(), mask: BTreeMap::new() })
    }

    /// Lead the stroke along the way from `from` to `to` (world coordinates). `amount` is for [`LandTool::Raise`].
    /// Returns the changed cells of the stroke as they look now.
    pub fn land_draw(&self, k: &mut LandStroke, brush: Brush, from: [f32; 2], to: [f32; 2], amount: f32) -> Result<Vec<(GlobalId, SceneLand)>> {
        let Some(w) = self.world() else { return Ok(Vec::new()) };
        // A point is the least the brush takes: a circle between the points would change nothing.
        let radius = brush.radius.max(SPACING * 0.75);
        let way = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let steps = (way / (radius * 0.25)).ceil().clamp(1.0, 256.0) as usize;
        let mut pass: BTreeMap<(i32, i32), f32> = BTreeMap::new();
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let center = [0, 1].map(|a| from[a] + (to[a] - from[a]) * t);
            let dab = Stroke { center, radius, hardness: 1.0 - brush.falloff.clamp(0.0, 1.0), op: Op::Raise(0.0) };
            for (x, y, w) in Terrain::points(&dab) {
                let old = pass.entry((x, y)).or_default();
                *old = old.max(w);
            }
        }
        if k.tool == LandTool::Smooth {
            let points: Vec<_> = pass.into_iter().map(|((x, y), w)| (x, y, w)).collect();
            let before = std::mem::take(&mut k.before);
            let state = self.terrain(w, k.space, before.clone(), |t| Ok(t.apply(&points, Op::Smooth(SMOOTHING))?));
            // A failed pass leaves the stroke as it was.
            k.before = before;
            k.after = state?;
            k.before = k.after.clone();
        } else {
            for (p, w) in pass {
                let old = k.mask.entry(p).or_default();
                *old = old.max(w);
            }
            // The cells of new points are read into the state the stroke starts from.
            let near: Vec<_> = k.mask.iter().map(|((x, y), w)| (*x, *y, *w)).collect();
            let before = self.terrain(w, k.space, k.before.clone(), |t| Ok(t.apply(&near, Op::Raise(0.0))?))?;
            k.before = before.clone();
            let tool = k.tool;
            k.after = self.terrain(w, k.space, before, |t| {
                let mut points = near;
                let op = match tool {
                    LandTool::Raise => Op::Raise(amount),
                    LandTool::Level { z, up, down } => {
                        points.retain(|(x, y, _)| t.height(*x, *y).is_some_and(|h| if h < z { up } else { down }));
                        Op::Flatten { z, strength: 1.0 }
                    }
                    LandTool::Color { rgb, strength } => Op::Color { rgb, strength },
                    LandTool::Paint { texture, strength } => Op::Paint { texture, strength },
                    LandTool::Smooth => unreachable!(),
                };
                Ok(t.apply(&points, op)?)
            })?;
        }
        let mut out = Vec::new();
        self.terrain(w, k.space, k.after.clone(), |t| {
            for (x, y) in t.dirty() {
                if let (Some(cell), Some((form, land))) = (w.cell_at(k.space, x, y), t.shown(x, y))
                    && let Some(l) = self.scene_of(form, land, GlobalId)
                {
                    out.push((cell, l));
                }
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// Write the stroke into the active plugin with the masters and the cells it needs. `false` if it changed nothing.
    pub fn land_commit(&mut self, k: LandStroke) -> Result<bool> {
        self.write_land(pick("Edit Landscape", "Правка ландшафта"), k.space, k.after)
    }

    /// A landscape for an exterior cell without one: at the default height of the world, as the CK makes it, joined to
    /// the neighbours.
    pub fn create_land(&mut self, cell: GlobalId) -> Result<()> {
        let Some((space, x, y)) = exterior_of(self.build_world()?, cell) else {
            return other(pick("an interior has no landscape", "в интерьере нет ландшафта"));
        };
        let state = self.terrain(self.world().unwrap(), space, State::default(), |t| Ok(t.create(x, y, Fill::Default).map(|_| ())?))?;
        self.write_land(pick("New Landscape", "Новый ландшафт"), space, state)?;
        Ok(())
    }

    fn write_land(&mut self, label: &str, space: GlobalId, state: State) -> Result<bool> {
        self.build_world()?;
        let mut sources = Default::default();
        let mut changed = false;
        let state = self.terrain(self.world().unwrap(), space, state, |t| {
            sources = t.sources();
            changed = !t.dirty().is_empty();
            Ok(())
        })?;
        if !changed {
            return Ok(false);
        }
        self.placing(label, |s| s.store_land(space, state, sources))?;
        Ok(true)
    }

    /// Write the changed cells of `state` inside an open step; `sources` are the forms they need.
    pub(crate) fn store_land(&mut self, space: GlobalId, state: State, sources: impl IntoIterator<Item = GlobalId>) -> Result<()> {
        for g in sources {
            self.masters_of(g)?;
        }
        let mut edits = Vec::new();
        self.terrain(self.world.as_ref().unwrap(), space, state, |t| {
            edits = t.edits()?;
            Ok(())
        })?;
        let p = self.active;
        let parts: Vec<_> = edits.iter().map(|e| (e.cell, e.land)).collect();
        self.edit_refs(|_, history, plugin| {
            apply_edits(history, plugin, edits)?;
            Ok(Vec::new())
        })?;
        for (cell, land) in parts {
            let id = self.set.to_global(p, land);
            self.world.as_mut().unwrap().put_land(CellPart { id, plugin: p, cell, deleted: false });
        }
        Ok(())
    }

    /// What the landscape of a cell is painted with, by quadrants from the lowest layer up.
    pub fn land_uses(&self, cell: GlobalId) -> Vec<LandUse> {
        let land = self.world().and_then(|w| w.land_of(cell)).and_then(|g| self.shown(g));
        let Some((p, fields)) = land.and_then(|(p, r)| Some((p, r.fields().ok()?))) else { return Vec::new() };
        let land = Land::decode(&fields);
        let mut out = Vec::new();
        for quadrant in 0..4 {
            let mut layers: Vec<&Layer> = land.quadrant_layers(quadrant).collect();
            layers.sort_by_key(|l| match l {
                Layer::Base(_) => -1,
                Layer::Alpha(h, _) => i32::from(h.layer),
            });
            for l in layers {
                let texture = match l.header().texture {
                    0 => GlobalId(0),
                    id => self.set.to_global(p, FormId(id)),
                };
                let points = match l {
                    Layer::Base(_) => 289,
                    Layer::Alpha(_, a) => a.iter().flatten().filter(|a| a.opacity > 0.0).count(),
                };
                out.push(LandUse { quadrant, texture, points });
            }
        }
        out
    }

    /// The colour texture of a landscape texture (LTEX), for a preview.
    pub fn land_picture(&self, ltex: GlobalId) -> Option<String> {
        self.land_slots(ltex).map(|t| t[0].clone()).filter(|t| !t.is_empty())
    }
}

