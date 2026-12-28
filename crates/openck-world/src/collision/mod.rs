//! Cell collision in world coordinates, docs/formats/nif.md#треугольники-коллизии: static bodies of the models of all
//! enabled references plus landscape. The basis for navmesh generation and checks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use openck_data::DataFs;
use crate::land::Land;
use openck_mesh::nif::Nif;
use openck_mesh::nif::collision::{Collision, collision};
use openck_plugins::{GlobalId, PluginSet};
use crate::{CellKind, RefInfo, World};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Data(#[from] openck_data::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Havok layers that are walked on and that block the way: Static, AnimStatic, Transparent, Trees, Props, Terrain,
/// Ground, TransparentSmall, TransparentSmallAnim, StairHelper.
pub const SOLID: [u8; 10] = [1, 2, 3, 9, 10, 13, 17, 26, 28, 31];

/// Doors, items and actors do not form the path.
const BASES: [&[u8; 4]; 8] = [b"STAT", b"MSTT", b"ACTI", b"FURN", b"TREE", b"CONT", b"FLOR", b"TACT"];

const CELL: f32 = 4096.0;
/// Side of a search grid cell.
const STEP: f32 = 128.0;

/// Cell triangles.
#[derive(Clone, Debug, Default)]
pub struct Soup {
    pub triangles: Vec<[[f32; 3]; 3]>,
    /// The reference the triangle comes from; `None` means landscape.
    pub source: Vec<Option<GlobalId>>,
    grid: HashMap<(i32, i32), Vec<u32>>,
}

impl Soup {
    pub fn push(&mut self, t: [[f32; 3]; 3], source: Option<GlobalId>) {
        let key = |v: f32| (v / STEP).floor() as i32;
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for v in &t {
            for k in 0..2 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        // Non-numeric and huge coordinates (a broken record) do not blow up the grid.
        if !t.iter().flatten().all(|x| x.is_finite() && x.abs() < 1e7) || hi[0] - lo[0] > 1e5 || hi[1] - lo[1] > 1e5 {
            return;
        }
        let i = self.triangles.len() as u32;
        self.triangles.push(t);
        self.source.push(source);
        for x in key(lo[0])..=key(hi[0]) {
            for y in key(lo[1])..=key(hi[1]) {
                self.grid.entry((x, y)).or_default().push(i);
            }
        }
    }

    /// Surface heights above a plan point (all intersections with the vertical) and the triangle index.
    pub fn heights(&self, x: f32, y: f32) -> Vec<(f32, u32)> {
        let key = ((x / STEP).floor() as i32, (y / STEP).floor() as i32);
        let mut out = Vec::new();
        for &i in self.grid.get(&key).map_or(&[][..], Vec::as_slice) {
            if let Some(z) = height(&self.triangles[i as usize], x, y) {
                out.push((z, i));
            }
        }
        out
    }

    /// Whether something is between two points; what touches an end does not count.
    pub fn blocked(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        let d: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let steps = (d[0].hypot(d[1]) / (STEP * 0.5)).ceil().max(1.0);
        if !d.iter().chain(&a).all(|v| v.is_finite()) || steps > 1e5 {
            return false;
        }
        let key = |p: f32, side: f32| ((p + side) / STEP).floor() as i32;
        let mut seen = std::collections::HashSet::new();
        for k in 0..=steps as u32 {
            let p: [f32; 2] = std::array::from_fn(|i| a[i] + d[i] * k as f32 / steps);
            // Half a step to every side: a corner of a square of the grid may lie between two points of the walk.
            let half = STEP * 0.25;
            for x in key(p[0], -half)..=key(p[0], half) {
                for y in key(p[1], -half)..=key(p[1], half) {
                    if seen.insert((x, y)) && self.grid.get(&(x, y)).is_some_and(|l| l.iter().any(|&i| crosses(&self.triangles[i as usize], a, d))) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The surface nearest in height: signed distance (point minus surface).
    pub fn gap(&self, p: [f32; 3]) -> Option<f32> {
        self.heights(p[0], p[1]).into_iter().map(|(z, _)| p[2] - z).min_by(|a, b| a.abs().total_cmp(&b.abs()))
    }
}

/// Whether the way `d` from `a` goes through a triangle.
fn crosses(t: &[[f32; 3]; 3], a: [f32; 3], d: [f32; 3]) -> bool {
    let sub = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| a[i] - b[i]) };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (e, f, s) = (sub(t[1], t[0]), sub(t[2], t[0]), sub(a, t[0]));
    let p = cross(d, f);
    let det = dot(e, p);
    if det.abs() < 1e-6 {
        return false;
    }
    let q = cross(s, e);
    let (u, v, k) = (dot(s, p) / det, dot(d, q) / det, dot(f, q) / det);
    u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (1e-3..=1.0 - 1e-3).contains(&k)
}

/// Height of a triangle above a plan point; a vertical one gives `None`.
fn height(t: &[[f32; 3]; 3], x: f32, y: f32) -> Option<f32> {
    let [a, b, c] = t.map(|v| v.map(f64::from));
    let (x, y) = (f64::from(x), f64::from(y));
    let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if d.abs() < 1e-6 {
        return None;
    }
    let u = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / d;
    let v = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / d;
    let w = 1.0 - u - v;
    // Tolerance for the seam between adjacent triangles.
    let e = -1e-4;
    (u >= e && v >= e && w >= e).then_some((u * a[2] + v * b[2] + w * c[2]) as f32)
}

/// What the cell was missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// References with collision.
    pub placed: usize,
    /// The model is missing or unreadable: reference and path.
    pub broken: Vec<(GlobalId, String)>,
}

/// Builder: models are read once; can be called from several threads.
pub struct Collider<'a> {
    set: &'a PluginSet,
    fs: &'a DataFs,
    world: &'a World,
    models: Mutex<HashMap<String, Option<Arc<Collision>>>>,
}

impl<'a> Collider<'a> {
    pub fn new(set: &'a PluginSet, fs: &'a DataFs, world: &'a World) -> Self {
        Collider {
            set,
            fs,
            world,
            models: Mutex::default(),
        }
    }

    fn model(&self, path: &str) -> Result<Option<Arc<Collision>>> {
        if let Some(m) = self.models.lock().unwrap().get(path) {
            return Ok(m.clone());
        }
        let c = match self.fs.read(path)? {
            None => None,
            Some(b) => Nif::parse(&b).and_then(|n| collision(&n)).ok().map(Arc::new),
        };
        self.models.lock().unwrap().insert(path.to_string(), c.clone());
        Ok(c)
    }

    /// Whether the reference takes part: not deleted, not initially disabled, the base object is static.
    fn path_of(&self, r: &RefInfo) -> Result<Option<String>> {
        if r.deleted || r.disabled || r.sig.0 != *b"REFR" {
            return Ok(None);
        }
        let Some((_, rec)) = r.base.and_then(|b| self.set.winner(b)) else { return Ok(None) };
        if !BASES.contains(&&rec.sig().0) {
            return Ok(None);
        }
        let f = rec.fields()?;
        Ok(f.iter().find(|x| x.sig.0 == *b"MODL").map(|x| {
            let s = String::from_utf8_lossy(&x.data);
            format!("meshes\\{}", s.trim_end_matches('\0').to_lowercase())
        }))
    }

    /// All triangles of the cell: references and landscape.
    pub fn cell(&self, cell: GlobalId) -> Result<(Soup, Report)> {
        let mut soup = Soup::default();
        let mut rep = Report::default();
        self.add_refs(cell, &mut soup, &mut rep)?;
        if let Some(CellKind::Exterior { x, y, .. }) = self.world.cells.get(&cell).map(|c| c.kind) {
            self.add_land(cell, x, y, &mut soup)?;
        }
        Ok((soup, rep))
    }

    /// Cell references, added to what is already collected (exterior neighbours).
    pub fn add_refs(&self, cell: GlobalId, soup: &mut Soup, rep: &mut Report) -> Result<()> {
        self.add_some(self.world.refs_in(cell), soup, rep)
    }

    /// These references only.
    pub fn add_some(&self, refs: impl IntoIterator<Item = GlobalId>, soup: &mut Soup, rep: &mut Report) -> Result<()> {
        for id in refs {
            let Some(r) = self.world.refs.get(&id) else { continue };
            let Some(path) = self.path_of(r)? else { continue };
            let Some(c) = self.model(&path)? else {
                rep.broken.push((id, path));
                continue;
            };
            let m = r.transform.rotation();
            let t = &r.transform;
            let mut any = false;
            for mesh in c.meshes.iter().filter(|m| m.fixed && SOLID.contains(&m.layer)) {
                any = true;
                let place = |p: [f32; 3]| -> [f32; 3] {
                    std::array::from_fn(|i| t.pos[i] + t.scale * (m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2]))
                };
                for tri in &mesh.triangles {
                    soup.push(tri.map(|i| place(mesh.vertices[i as usize])), Some(id));
                }
            }
            rep.placed += usize::from(any);
        }
        Ok(())
    }

    /// Cell landscape. A grid square is split along a diagonal that alternates in a checkerboard pattern.
    pub fn add_land(&self, cell: GlobalId, x: i32, y: i32, soup: &mut Soup) -> Result<()> {
        let Some((_, rec)) = self.world.land_of(cell).and_then(|l| self.set.winner(l)) else { return Ok(()) };
        let land = Land::decode(&rec.fields()?);
        let Some(h) = &land.heights else { return Ok(()) };
        let z = h.zs();
        let p = |r: usize, c: usize| {
            [x as f32 * CELL + c as f32 * 128.0, y as f32 * CELL + r as f32 * 128.0, z[r * 33 + c]]
        };
        for r in 0..32 {
            for c in 0..32 {
                let (a, b, d, e) = (p(r, c), p(r, c + 1), p(r + 1, c), p(r + 1, c + 1));
                let pair = if (r + c) % 2 == 0 { [[a, b, e], [a, e, d]] } else { [[a, b, d], [b, e, d]] };
                pair.into_iter().for_each(|t| soup.push(t, None));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sight() {
        let mut s = Soup::default();
        // A wall across X at 1000, 200 high.
        s.push([[1000.0, -500.0, 0.0], [1000.0, 500.0, 0.0], [1000.0, 500.0, 200.0]], None);
        s.push([[1000.0, -500.0, 0.0], [1000.0, 500.0, 200.0], [1000.0, -500.0, 200.0]], None);
        assert!(s.blocked([0.0, 0.0, 100.0], [2000.0, 30.0, 100.0]) && s.blocked([2000.0, 30.0, 100.0], [0.0, 0.0, 100.0]));
        assert!(!s.blocked([0.0, 0.0, 300.0], [2000.0, 0.0, 300.0]), "over it");
        assert!(!s.blocked([0.0, 0.0, 100.0], [990.0, 0.0, 100.0]) && !s.blocked([0.0, 600.0, 100.0], [2000.0, 600.0, 100.0]));
    }

    #[test]
    fn floor_and_gap() {
        let mut s = Soup::default();
        s.push([[0.0, 0.0, 10.0], [300.0, 0.0, 10.0], [0.0, 300.0, 40.0]], None);
        s.push([[0.0, 0.0, 200.0], [300.0, 0.0, 200.0], [0.0, 300.0, 200.0]], None);
        // A wall: the vertical does not cross it.
        s.push([[0.0, 50.0, 0.0], [300.0, 50.0, 0.0], [0.0, 50.0, 90.0]], None);
        assert_eq!(s.heights(50.0, 100.0).len(), 2);
        assert!((s.gap([50.0, 100.0, 25.0]).unwrap() - 5.0).abs() < 1e-3);
        assert!((s.gap([50.0, 100.0, 190.0]).unwrap() + 10.0).abs() < 1e-3);
        assert!(s.gap([400.0, 400.0, 0.0]).is_none());
        s.push([[f32::NAN; 3]; 3], None);
        assert_eq!(s.triangles.len(), 3);
    }
}
