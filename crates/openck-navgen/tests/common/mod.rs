use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use openck_world::collision::Collider;
use openck_data::DataFs;
use openck_navgen::{Mesh, Params, build, cell};
use openck_plugins::{GlobalId, LoadOrder, PluginSet};
use openck_world::{CellKind, World};

pub struct Game {
    pub set: PluginSet,
    pub fs: DataFs,
    pub world: World,
}

type Tri = [[f32; 3]; 3];

/// Triangles by 128 × 128 plan cells.
struct Index(HashMap<(i32, i32), Vec<usize>>, Vec<Tri>);

impl Index {
    fn new(t: Vec<Tri>) -> Index {
        let mut m: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, t) in t.iter().enumerate() {
            let r = |k: usize, f: fn(f32, f32) -> f32| (t.iter().map(|v| v[k]).reduce(f).unwrap() / 128.0).floor() as i32;
            for x in r(0, f32::min)..=r(0, f32::max) {
                for y in r(1, f32::min)..=r(1, f32::max) {
                    m.entry((x, y)).or_default().push(i);
                }
            }
        }
        Index(m, t)
    }

    /// Whether there is a triangle above a plan point no farther than `reach` in height.
    fn covers(&self, p: [f32; 3], reach: f32) -> bool {
        let key = ((p[0] / 128.0).floor() as i32, (p[1] / 128.0).floor() as i32);
        self.0.get(&key).is_some_and(|v| {
            v.iter().any(|i| {
                let d = openck_navgen::distance(self.1[*i], p);
                d[0] == 0.0 && d[1] <= reach
            })
        })
    }
}

/// Points of a triangle's area: a grid with step 16 in plan.
fn points(t: &Tri) -> Vec<[f32; 3]> {
    let r = |k: usize, f: fn(f32, f32) -> f32| (t.iter().map(|v| v[k]).reduce(f).unwrap() / 16.0).floor() as i32;
    let mut o = Vec::new();
    for x in r(0, f32::min)..=r(0, f32::max) {
        for y in r(1, f32::min)..=r(1, f32::max) {
            let (px, py) = (x as f32 * 16.0 + 7.3, y as f32 * 16.0 + 8.1);
            let d = openck_navgen::distance(*t, [px, py, 0.0]);
            if d[0] == 0.0 {
                let z = plane(t, px, py);
                o.push([px, py, z]);
            }
        }
    }
    o
}

fn plane(t: &Tri, x: f32, y: f32) -> f32 {
    let d = (t[1][1] - t[2][1]) * (t[0][0] - t[2][0]) + (t[2][0] - t[1][0]) * (t[0][1] - t[2][1]);
    let u = ((t[1][1] - t[2][1]) * (x - t[2][0]) + (t[2][0] - t[1][0]) * (y - t[2][1])) / d;
    let v = ((t[2][1] - t[0][1]) * (x - t[2][0]) + (t[0][0] - t[2][0]) * (y - t[2][1])) / d;
    u * t[0][2] + v * t[1][2] + (1.0 - u - v) * t[2][2]
}

#[derive(Clone, Debug, Default)]
pub struct Score {
    pub cells: usize,
    /// Skipped: their navmesh is not on the collision.
    pub off: usize,
    pub failed: Vec<String>,
    pub theirs: usize,
    pub found: usize,
    /// Found with a tolerance of 24 in plan: no rim along walls.
    pub close: usize,
    /// Control with the same tolerance: the mesh shifted by 256 along X.
    pub close_control: usize,
    pub ours: usize,
    pub right: usize,
    /// Control: our mesh shifted by 256 along X.
    pub control: usize,
    pub tri: [usize; 2],
    pub gaps: [usize; 2],
    pub parts: [usize; 2],
    pub bad: Vec<(f32, f32, String)>,
}

impl Score {
    pub fn recall(&self) -> f64 {
        self.found as f64 * 100.0 / self.theirs.max(1) as f64
    }
    pub fn precision(&self) -> f64 {
        self.right as f64 * 100.0 / self.ours.max(1) as f64
    }
}

impl std::fmt::Display for Score {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut bad = self.bad.clone();
        bad.sort_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)));
        writeln!(f, "ячеек {}, без пола {}, отказов {:?}", self.cells, self.off, self.failed)?;
        writeln!(f, "полнота {:.1} % (с допуском 24: {:.1} %, контроль {:.1} %), точность {:.1} %, контроль (сдвиг) {:.1} %", self.recall(), self.close as f64 * 100.0 / self.theirs.max(1) as f64, self.close_control as f64 * 100.0 / self.theirs.max(1) as f64, self.precision(), self.control as f64 * 100.0 / self.theirs.max(1) as f64)?;
        writeln!(f, "треугольников: их {}, наших {}; середина дальше 16 от пола: {} из {}; кусков {:?}", self.tri[0], self.tri[1], self.gaps[0], self.gaps[1], self.parts)?;
        for b in bad.iter().take(12) {
            writeln!(f, "  полнота {:.0} точность {:.0} {}", b.0 * 100.0, b.1 * 100.0, b.2)?;
        }
        let mut med: Vec<f32> = bad.iter().map(|b| b.0).collect();
        med.sort_by(f32::total_cmp);
        write!(f, "медиана полноты по ячейкам {:.0} %", med.get(med.len() / 2).unwrap_or(&0.0) * 100.0)
    }
}

impl Game {
    pub fn load() -> Option<Game> {
        Game::with(None)
    }

    /// The same set with Dwarfsphere.esp taken from another file: a CK sample made from its copy.
    pub fn with(sample: Option<&std::path::Path>) -> Option<Game> {
        let data = openck_testdata::data_dir()?;
        let all = LoadOrder::build(&data, &[("Dwarfsphere.esp".into(), true)], &[]).unwrap();
        let order = all.with_masters_of("Dwarfsphere.esp").unwrap();
        let set = PluginSet::load_files(&order, |n| match sample {
            Some(p) if n.eq_ignore_ascii_case("Dwarfsphere.esp") => p.to_path_buf(),
            _ => data.join(n),
        })
        .unwrap();
        let (fs, _) = DataFs::for_game(data.parent().unwrap(), &order).unwrap();
        let world = World::build(&set).unwrap();
        Some(Game { set, fs, world })
    }

    pub fn theirs(&self, cell: GlobalId) -> Vec<Tri> {
        let mut o = Vec::new();
        for n in self.world.navmeshes_in(cell) {
            if self.world.navmeshes[n].deleted {
                continue;
            }
            let Some((_, r)) = self.set.winner(*n) else { continue };
            // Navmesh Gen Cell: a stub, nothing is built from the cell.
            if r.header.flags.0 & 0x8000_0000 != 0 {
                continue;
            }
            let Ok(Some(g)) = openck_world::navmesh::geometry_of(r) else { continue };
            o.extend(g.triangles.iter().map(|t| t.vertices.map(|v| g.vertices[v as usize])));
        }
        o
    }

    /// Interiors of half `half` (0 for tuning, 1 for validation), every `step`-th one.
    pub fn interiors(&self, half: usize, p: &Params, step: usize) -> Score {
        let mut cells: Vec<_> = self.world.interiors().into_iter().filter(|c| !c.deleted && !self.world.navmeshes_in(c.id).is_empty()).map(|c| c.id).collect();
        cells.sort();
        let cells: Vec<_> = cells.into_iter().skip(half).step_by(2).step_by(step).collect();
        self.score(&cells, p)
    }

    pub fn score(&self, cells: &[GlobalId], p: &Params) -> Score {
        let col = Collider::new(&self.set, &self.fs, &self.world);
        let next = AtomicUsize::new(0);
        let parts: Vec<Score> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..8).map(|_| s.spawn(|| { let mut o = Score::default(); while let Some(c) = cells.get(next.fetch_add(1, Ordering::Relaxed)) { self.one(&col, *c, p, &mut o) } o })).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let mut o = Score::default();
        for x in parts {
            o.cells += x.cells;
            o.off += x.off;
            o.failed.extend(x.failed);
            o.theirs += x.theirs;
            o.found += x.found;
            o.close += x.close;
            o.close_control += x.close_control;
            o.ours += x.ours;
            o.right += x.right;
            o.control += x.control;
            for k in 0..2 {
                o.tri[k] += x.tri[k];
                o.gaps[k] += x.gaps[k];
                o.parts[k] += x.parts[k];
            }
            o.bad.extend(x.bad);
        }
        o
    }

    pub fn make(&self, col: &Collider, id: GlobalId, p: &Params) -> Result<(Mesh, openck_world::collision::Soup), String> {
        let (soup, area, start) = cell(col, &self.world, &self.set, id).map_err(|e| e.to_string())?;
        Ok((build(&soup, area, &start, p).map_err(|e| e.to_string())?, soup))
    }

    /// Exteriors with a navmesh: every `step`-th one, offset by `half`.
    pub fn exteriors(&self, half: usize, p: &Params, step: usize) -> Score {
        let ext = |c: &&openck_world::CellInfo| !c.deleted && matches!(c.kind, CellKind::Exterior { .. }) && !self.world.navmeshes_in(c.id).is_empty();
        let mut cells: Vec<_> = self.world.cells.values().filter(ext).map(|c| c.id).collect();
        cells.sort();
        let cells: Vec<_> = cells.into_iter().skip(half).step_by(2 * step).collect();
        self.score(&cells, p)
    }

    fn one(&self, col: &Collider, cell: GlobalId, p: &Params, o: &mut Score) {
        let t = self.theirs(cell);
        if t.is_empty() {
            return;
        }
        let name = &self.world.cells[&cell].edid;
        let (m, soup) = match self.make(col, cell, p) {
            Ok(x) => x,
            Err(e) => return o.failed.push(format!("{name}: {e}")),
        };
        // Test cells: the navmesh does not sit on the collision, there is nothing to build from.
        let on = t.iter().filter(|x| {
            let c: [f32; 3] = std::array::from_fn(|k| x.iter().map(|v| v[k]).sum::<f32>() / 3.0);
            soup.gap(c).is_some_and(|g| g.abs() <= 32.0)
        });
        if on.count() * 2 < t.len() {
            o.off += 1;
            return;
        }
        o.cells += 1;
        let ours: Vec<Tri> = (0..m.triangles.len()).map(|i| m.corners(i)).collect();
        o.tri[0] += t.len();
        o.tri[1] += ours.len();
        let parts: std::collections::HashSet<_> = m.parts().into_iter().collect();
        o.parts[0] += parts.len();
        for x in &ours {
            let c: [f32; 3] = std::array::from_fn(|k| x.iter().map(|v| v[k]).sum::<f32>() / 3.0);
            o.gaps[1] += 1;
            o.gaps[0] += usize::from(soup.gap(c).is_none_or(|g| g.abs() > 16.0));
        }
        let (a, b) = (Index::new(t), Index::new(ours));
        let (mut n, mut k, mut n2, mut k2) = (0, 0, 0, 0);
        for q in a.1.iter().flat_map(points) {
            n += 1;
            k += usize::from(b.covers(q, 48.0));
            o.control += usize::from(b.covers([q[0] + 256.0, q[1], q[2]], 48.0));
        }
        for q in b.1.iter().flat_map(points) {
            n2 += 1;
            k2 += usize::from(a.covers(q, 48.0));
        }
        const RIM: [(f32, f32); 8] = [(24.0, 0.0), (-24.0, 0.0), (0.0, 24.0), (0.0, -24.0), (17.0, 17.0), (-17.0, 17.0), (17.0, -17.0), (-17.0, -17.0)];
        let rim = |q: &[f32; 3]| [0.5, 1.0].into_iter().any(|k| RIM.iter().any(|d| b.covers([q[0] + d.0 * k, q[1] + d.1 * k, q[2]], 64.0)));
        o.close += a.1.iter().flat_map(points).filter(|q| b.covers(*q, 48.0) || rim(q)).count();
        o.close_control += a.1.iter().flat_map(points).map(|q| [q[0] + 256.0, q[1], q[2]]).filter(|q| b.covers(*q, 48.0) || rim(q)).count();
        o.theirs += n;
        o.found += k;
        o.ours += n2;
        o.right += k2;
        if n > 500 {
            o.bad.push((k as f32 / n as f32, k2 as f32 / n2.max(1) as f32, format!("{name} {cell}, точек {n}")));
        }
    }
}
