//! The passes of the CK's dialog «Advanced NavMesh Generation» over a mesh there is already
//! (docs/ck/navmesh-edit.md): each is one of those [`crate::finish`] and [`crate::cut`] go through.

use crate::finish::Gen;
use crate::{Error, Mesh, Result};
use openck_lang::pick;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Join corners that nearly touch, take out slivers and T-junctions.
    Cleanup,
    /// Take out what is steeper than the angle, degrees.
    Unwalkable,
    /// Fewer triangles by moving corners together.
    Collapse,
    /// Better triangles by turning common sides.
    Swap,
    /// Divide sides longer than the length.
    Balance,
    /// Take out places too narrow to pass.
    Thin,
    /// Take out pieces smaller than a square of the side.
    Islands,
}

impl Pass {
    pub const ALL: [Pass; 7] = [Pass::Cleanup, Pass::Unwalkable, Pass::Collapse, Pass::Swap, Pass::Balance, Pass::Thin, Pass::Islands];

    /// The number the pass takes: the CK's default and the limits.
    pub fn value(self) -> Option<(f32, f32, f32)> {
        match self {
            Pass::Unwalkable => Some((45.0, 1.0, 89.0)),
            Pass::Balance => Some((512.0, 32.0, 4096.0)),
            Pass::Islands => Some((150.0, 0.0, 4096.0)),
            Pass::Cleanup | Pass::Collapse | Pass::Swap | Pass::Thin => None,
        }
    }
}

/// `corner`: of an exterior cell; places at its sides are not narrow, the mesh goes on behind them.
pub fn refine(triangles: &[[[f32; 3]; 3]], corner: Option<[f32; 2]>, pass: Pass, value: f32) -> Result<Mesh> {
    if let Some((_, lo, hi)) = pass.value()
        && !(value >= lo && value <= hi)
    {
        return Err(Error::Params(pick("slope 1…89°, side length 32…4096, island 0…4096",
            "уклон 1…89°, длина стороны 32…4096, остров 0…4096")));
    }
    let polygons: Vec<Vec<[f32; 3]>> = triangles.iter().map(|t| t.to_vec()).collect();
    let mut g = Gen::new(&polygons, corner.map(|c| (c, c.map(|v| v + 4096.0))));
    match pass {
        Pass::Cleanup => g.clean(),
        Pass::Unwalkable => g.remove_steep(value.to_radians()),
        Pass::Collapse => g.simplify(),
        Pass::Swap => g.swap(),
        Pass::Balance => g.cut_long_edges(value),
        Pass::Thin => g.remove_thin(),
        Pass::Islands => {}
    }
    if g.vertices() > usize::from(u16::MAX) {
        return Err(Error::Many(g.vertices()));
    }
    let mut m = g.mesh();
    crate::build::manifold(&mut m);
    if pass == Pass::Islands {
        crate::cut::islands(&mut m, value * value);
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f32, w: f32, z: f32) -> [[[f32; 3]; 3]; 2] {
        let (a, b, c, d) = ([x, 0.0, 0.0], [x + w, 0.0, z], [x + w, w, z], [x, w, 0.0]);
        [[a, b, c], [a, c, d]]
    }

    #[test]
    fn every_pass() {
        let run = |t: &[[[f32; 3]; 3]], p: Pass, v: f32| refine(t, None, p, v).unwrap().triangles.len();
        let big = square(0.0, 1000.0, 0.0);
        for p in Pass::ALL {
            let same = run(&big, p, p.value().map_or(0.0, |v| v.0));
            assert!(if p == Pass::Balance { same > 4 } else { same == 2 }, "{p:?}: {same}");
        }
        // A small piece apart, and a steep one.
        let two = [big, square(2000.0, 100.0, 0.0)].concat();
        assert_eq!((run(&two, Pass::Islands, 150.0), run(&two, Pass::Islands, 50.0)), (2, 4));
        let steep = [big, square(2000.0, 100.0, 80.0)].concat();
        assert_eq!((run(&steep, Pass::Unwalkable, 45.0), run(&steep, Pass::Unwalkable, 30.0)), (4, 2));
        // Corners 1 apart become one.
        let near = [square(0.0, 500.0, 0.0), square(501.0, 500.0, 0.0)].concat();
        let m = refine(&near, None, Pass::Cleanup, 0.0).unwrap();
        assert_eq!((m.vertices.len(), m.triangles.len()), (6, 4));
        assert!(refine(&big, None, Pass::Balance, 1.0).is_err());
    }
}
