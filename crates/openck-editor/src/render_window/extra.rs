//! What the View menu adds to the scene on demand: the grass of the landscape and the collision of the models.

use std::collections::HashMap;
use std::time::Instant;

use glam::{Mat4, Vec3};
use openck_plugins::GlobalId;
use openck_session::{SceneGrass, Session};

use super::{LAND_TIME, RenderWindow, corner};
use crate::render::made;
use crate::render::{CrowdId, Draw, ModelId, Renderer};

/// Cells round the middle one whose collision is shown: it is heavy.
const NEAR: i32 = 1;
const FADE: f32 = 0.55;

/// The grass of a cell as it was in this generation of the session.
#[derive(Default)]
pub(super) struct Grown {
    generation: Option<u64>,
    crowds: Vec<(ModelId, CrowdId)>,
}

impl Grown {
    pub(super) fn free(self, r: &mut Renderer) {
        self.crowds.into_iter().for_each(|(_, c)| r.free_crowd(c));
    }
}

/// `None` inside: there is nothing, or it could not be read.
#[derive(Default)]
pub(super) struct Solid {
    generation: Option<u64>,
    models: HashMap<GlobalId, Option<ModelId>>,
}

/// The places of the tufts as the renderer takes them.
fn places(g: &SceneGrass) -> Vec<[f32; 16]> {
    g.tufts
        .iter()
        .map(|t| {
            let [x, y, z] = t.axes;
            [x[0], x[1], x[2], t.shade, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, t.pos[0], t.pos[1], t.pos[2], 1.0]
        })
        .collect()
}

impl RenderWindow {
    pub(super) fn read_grass(&mut self, s: &Session, r: &mut Renderer) {
        if !self.show.grass || self.read.is_none() {
            return;
        }
        let start = Instant::now();
        for c in &self.cells {
            let Some(g) = self.ground.get_mut(&c.form).filter(|g| g.grass.generation != self.read) else { continue };
            let new = s.scene_grass(&g.land, c.water);
            let crowds = new.iter().filter_map(|n| Some((r.model(&n.model), r.crowd(&places(n)).ok()?))).collect();
            // The old one is seen until the new one is ready.
            std::mem::replace(&mut g.grass, Grown { generation: self.read, crowds }).free(r);
            if start.elapsed() > LAND_TIME {
                return;
            }
        }
    }

    /// One cell in a frame, the middle one first.
    pub(super) fn read_solid(&mut self, s: &Session, r: &mut Renderer) {
        if self.solid.generation != self.read || !self.show.collision {
            self.solid.models.drain().filter_map(|m| m.1).for_each(|m| r.free(m));
            self.solid.generation = self.read;
        }
        if !self.show.collision || self.read.is_none() {
            return;
        }
        let Some(c) = self.solid_cells().find(|c| !self.solid.models.contains_key(c)) else { return };
        let origin = self.origin;
        let model = s.scene_collision(c).ok().filter(|t| !t.is_empty()).and_then(|t| {
            let near: Vec<[Vec3; 3]> = t.iter().map(|t| t.map(|p| Vec3::from(p) - origin)).collect();
            r.make(&made::solid(&near)).ok()
        });
        self.solid.models.insert(c, model);
    }

    fn solid_cells(&self) -> impl Iterator<Item = GlobalId> + '_ {
        let middle = self.cells.iter().find(|c| Some(c.form) == self.cell).and_then(|c| c.grid);
        let near = move |g: Option<(i32, i32)>| match (g, middle) {
            (Some(g), Some(m)) => (g.0 - m.0).abs().max((g.1 - m.1).abs()) <= NEAR,
            _ => true,
        };
        let rest = self.cells.iter().filter(move |c| near(c.grid)).map(|c| c.form).filter(|c| Some(*c) != self.cell);
        self.cell.into_iter().chain(rest)
    }

    /// Something asked for is still being made.
    pub(super) fn extra_busy(&self) -> bool {
        self.show.grass && self.ground.values().any(|g| g.grass.generation != self.read)
            || self.show.collision && self.solid_cells().any(|c| !self.solid.models.contains_key(&c))
    }

    pub(super) fn push_extra(&self, draws: &mut Vec<Draw>) {
        if self.show.grass && self.show.land {
            for c in &self.cells {
                let (Some(grid), Some(g)) = (c.grid, self.ground.get(&c.form)) else { continue };
                let at = Mat4::from_translation(corner(grid) - self.origin);
                draws.extend(g.grass.crowds.iter().map(|(m, crowd)| Draw { crowd: Some(*crowd), ..Draw::new(*m, at) }));
            }
        }
        if self.show.collision {
            draws.extend(self.solid.models.values().flatten().map(|m| Draw { fade: FADE, ..Draw::new(*m, Mat4::IDENTITY) }));
        }
    }
}
