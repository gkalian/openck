//! The distant LOD of a world round the loaded cells (docs/ck/world-lod.md): the finished files as the game would take them.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use glam::Mat4;
use openck_session::{LodBlock, LodOf, ModelRef, Session, WaterLook};

use super::{CELL, LAND_TIME, RenderWindow, corner};
use crate::render::made;
use crate::render::{Draw, ModelId, Renderer};

/// ⚠ fBlockMaximumDistance and fTreeLoadDistance of the game's defaults.
pub(super) const FAR: f32 = 250_000.0;
const TREES: f32 = 75_000.0;
/// The blocks are chosen anew when the camera has gone over this many cells.
const STEP: i32 = 4;

#[derive(Default)]
pub(super) struct Lod {
    of: Option<LodOf>,
    /// The scene the world was looked up for, and the cell the blocks were chosen for.
    read: Option<u64>,
    at: Option<[i32; 2]>,
    /// A block with the models of its land and its objects.
    blocks: Vec<(LodBlock, [Option<ModelId>; 2])>,
    /// `None` inside: there was nothing to show, or a bad file.
    trees: BTreeMap<(i32, i32), Option<ModelId>>,
    wanted: Vec<(i32, i32)>,
    water: Option<Arc<WaterLook>>,
}

impl RenderWindow {
    pub(super) fn read_lod(&mut self, s: &Session, r: &mut Renderer) {
        let world = self.cell.filter(|_| self.show.lod).and_then(|c| s.world()?.cells.get(&c)?.kind.world());
        let l = &mut self.lod;
        let Some(world) = world else {
            l.trees.values().flatten().for_each(|m| r.free(*m));
            *l = Lod::default();
            return;
        };
        if l.read != self.read {
            l.read = self.read;
            let of = s.lod_of(world);
            if of != l.of {
                l.trees.values().flatten().for_each(|m| r.free(*m));
                *l = Lod { of, read: self.read, ..Default::default() };
            }
            l.water = s.lod_water(world);
        }
        let Some(of) = &l.of else { return };
        let eye = ((self.camera.target + self.origin) / CELL).floor();
        let at = [eye.x as i32, eye.y as i32].map(|v| v.div_euclid(STEP) * STEP + STEP / 2);
        if l.at != Some(at) {
            l.at = Some(at);
            l.blocks = s
                .lod_blocks(of, at, FAR)
                .into_iter()
                .map(|b| {
                    let models = [&b.land, &b.objects]
                        .map(|p| p.as_ref().map(|p| r.model(&ModelRef { path: p.to_lowercase().replace('\\', "/"), ..Default::default() })));
                    (b, models)
                })
                .collect();
            l.wanted = s.lod_tree_blocks(of, at, TREES);
            let near: HashSet<(i32, i32)> = l.wanted.iter().copied().collect();
            l.trees.retain(|k, m| {
                let keep = near.contains(k);
                if !keep && let Some(m) = m {
                    r.free(*m);
                }
                keep
            });
        }
        let start = Instant::now();
        for &k in &l.wanted {
            if start.elapsed() > LAND_TIME {
                break;
            }
            l.trees.entry(k).or_insert_with(|| {
                let t = s.lod_trees(of, k).ok().filter(|t| !t.trees.is_empty())?;
                r.make(&made::trees(&t, corner(k))).ok()
            });
        }
    }

    pub(super) fn push_lod(&self, draws: &mut Vec<Draw>) {
        if !self.show.lod {
            return;
        }
        // The loaded cells are a rectangle.
        let grids = || self.cells.iter().filter_map(|c| c.grid);
        let mut hole = [0.0; 4];
        if !self.show.lod_here
            && let (Some(w), Some(e)) = (grids().map(|g| g.0).min(), grids().map(|g| g.0).max())
            && let (Some(s), Some(n)) = (grids().map(|g| g.1).min(), grids().map(|g| g.1).max())
        {
            let (lo, hi) = (corner((w, s)) - self.origin, corner((e + 1, n + 1)) - self.origin);
            hole = [lo.x, lo.y, hi.x, hi.y];
        }
        let place = |g: (i32, i32)| Mat4::from_translation(corner(g) - self.origin);
        for (b, models) in &self.lod.blocks {
            // A landscape is in its own square, the objects are in the world's coordinates.
            let at = [place((b.x, b.y)), Mat4::from_translation(-self.origin)];
            draws.extend(models.iter().zip(at).filter_map(|(m, at)| Some(Draw { hole, water: self.lod.water.clone(), ..Draw::new((*m)?, at) })));
        }
        if self.show.trees {
            draws.extend(self.lod.trees.iter().filter_map(|(g, m)| Some(Draw { hole, ..Draw::new((*m)?, place(*g)) })));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use openck_session::{LodTree, LodTrees};

    #[test]
    fn trees_stand_where_they_are() {
        let tree = LodTree { kind: 0, pos: [4196.0, 4096.0, 50.0], rotation: 0.0, scale: 2.0 };
        let t = LodTrees { atlas: "a.dds".into(), types: vec![([100.0, 300.0], [0.0, 0.0, 0.5, 1.0])], trees: vec![tree; 9000] };
        let m = made::trees(&t, corner((1, 1)));
        assert_eq!((m.meshes.len(), m.triangles), (2, 36_000));
        assert_eq!(m.bounds, Some((Vec3::new(0.0, -100.0, 50.0), Vec3::new(200.0, 100.0, 650.0))));
    }
}
