//! Navmesh generation from cell collision (docs/formats/navmesh.md#генерация). Recast (the `rerecast` port) is inside;
//! its types do not leak out, so the engine can be replaced.

mod build;
pub mod ck;
pub mod cover;
pub mod cut;
mod finish;
mod place;
pub mod refine;
mod seeds;

pub use build::{build, build_ck};
pub use cut::build_cut;
use openck_lang::tr;
pub use refine::refine;
pub use place::{Built, Doors, Extras, find_cover, link_doors, place, water};
pub use seeds::{cell, seeds};

use std::collections::HashMap;

/// Parameters. Lengths are in game units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Plan cell side; for an exterior, 4096 must be divisible by it.
    pub cell: f32,
    pub cell_height: f32,
    /// Height above the floor needed to pass.
    pub height: f32,
    /// Margin from walls.
    pub radius: f32,
    /// A step that can be climbed.
    pub climb: f32,
    /// The largest slope, in degrees.
    pub slope: f32,
    /// Contour deviation, in cells.
    pub error: f32,
    /// The minimum and merge regions, in cells².
    pub min_region: u16,
    pub merge_region: u16,
    /// How far an edge may deviate from the floor in height, and down to what length to subdivide it.
    pub off: f32,
    pub edge: f32,
    /// Margin for narrow passages; `None` means no passages narrower than the normal margin.
    pub tight: Option<f32>,
    /// The smallest narrow passage, in cells.
    pub passage: usize,
    /// The largest floor gap that is stepped over; 0 means gaps are not bridged.
    pub gap: f32,
    /// The smallest area of a separate piece.
    pub island: f32,
}

impl Default for Params {
    fn default() -> Params {
        Params { cell: 8.0, cell_height: 4.0, height: 112.0, radius: 16.0, climb: 32.0, slope: 50.0, error: 2.0, min_region: 16, merge_region: 400, off: 24.0, edge: 96.0, tight: Some(8.0), passage: 12, gap: 40.0, island: 16384.0 }
    }
}

/// What to build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// Everything there is (an interior).
    All,
    /// An exterior cell; collision is needed with a margin past the edge.
    Cell { x: i32, y: i32 },
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Navmesh(#[from] openck_world::navmesh::Error),
    #[error(transparent)]
    Collision(#[from] openck_world::collision::Error),
    #[error("{}", tr!("cell {_0} is not in the loaded plugins", "ячейки {_0} нет в наборе"))]
    NoCell(openck_plugins::GlobalId),
    #[error("{}", tr!("the cell already has navmesh {_0}", "в ячейке уже есть навмеш {_0}"))]
    Exists(openck_plugins::GlobalId),
    #[error("{}", tr!("there is nowhere to walk: the mesh is empty", "ходить негде: сетка пуста"))]
    Empty,
    #[error("{}", tr!("the cell is too large: {_0} × {_1} squares", "ячейка слишком велика: {_0} × {_1} клеток"))]
    Size(usize, usize),
    #[error("{}", tr!("parameters: {_0}", "параметры: {_0}"))]
    Params(&'static str),
    #[error("{}", tr!("the mesh has {_0} vertices, but a navmesh holds 65,535", "в сетке {_0} вершин, а навмеш вмещает 65 535"))]
    Many(usize),
    #[error("Recast: {0}")]
    Recast(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The built mesh: counter-clockwise winding seen from above.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u16; 3]>,
}

impl Mesh {
    pub fn corners(&self, t: usize) -> [[f32; 3]; 3] {
        self.triangles[t].map(|v| self.vertices[v as usize])
    }

    /// The connected piece index of each triangle.
    pub fn parts(&self) -> Vec<usize> {
        let mut up: Vec<usize> = (0..self.triangles.len()).collect();
        fn root(up: &mut [usize], mut i: usize) -> usize {
            while up[i] != i {
                up[i] = up[up[i]];
                i = up[i];
            }
            i
        }
        let mut edges: HashMap<(u16, u16), usize> = HashMap::new();
        for (t, v) in self.triangles.iter().enumerate() {
            for e in 0..3 {
                let (a, b) = (v[e], v[(e + 1) % 3]);
                if let Some(o) = edges.insert((a.min(b), a.max(b)), t) {
                    let (x, y) = (root(&mut up, o), root(&mut up, t));
                    up[x] = y;
                }
            }
        }
        (0..up.len()).map(|i| root(&mut up, i)).collect()
    }

}

/// Distance from a point to a triangle: in plan and in height (the height at the nearest point).
pub fn distance(t: [[f32; 3]; 3], p: [f32; 3]) -> [f32; 2] {
    let cross = |a: [f32; 3], b: [f32; 3], x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let w = [cross(t[1], t[2], p[0], p[1]), cross(t[2], t[0], p[0], p[1]), cross(t[0], t[1], p[0], p[1])];
    let s = w[0] + w[1] + w[2];
    if s != 0.0 && (w.iter().all(|x| *x >= 0.0) || w.iter().all(|x| *x <= 0.0)) {
        let z = (w[0] * t[0][2] + w[1] * t[1][2] + w[2] * t[2][2]) / s;
        return [0.0, (p[2] - z).abs()];
    }
    let mut best = [f32::MAX; 2];
    for e in 0..3 {
        let (a, b) = (t[e], t[(e + 1) % 3]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = d[0] * d[0] + d[1] * d[1];
        let k = if l > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
        let q: [f32; 3] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k);
        let h = ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt();
        if h < best[0] {
            best = [h, (q[2] - p[2]).abs()];
        }
    }
    best
}
