//! A region area: a closed polygon in world coordinates.

use crate::CELL_SIZE;

use crate::region::{Error, Result};

#[derive(Clone, PartialEq, Debug)]
pub struct Area {
    /// Edge falloff (RPLI); new CK areas have 1024.
    pub falloff: u32,
    /// Points (RPLD); `None` means no subrecord.
    pub points: Option<Vec<[f32; 2]>>,
}

fn side(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f64 {
    let d = |p: [f32; 2], k: usize| p[k] as f64 - a[k] as f64;
    d(b, 0) * d(c, 1) - d(b, 1) * d(c, 0)
}

/// Whether segments `ab` and `cd` intersect, touching counts (this is how the CK checks).
fn segments_meet(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    for k in 0..2 {
        let (l1, h1) = (a[k].min(b[k]), a[k].max(b[k]));
        let (l2, h2) = (c[k].min(d[k]), c[k].max(d[k]));
        if h1 < l2 || h2 < l1 {
            return false;
        }
    }
    let s = |p, q, r| side(p, q, r);
    let (d1, d2) = (s(a, b, c), s(a, b, d));
    let (d3, d4) = (s(c, d, a), s(c, d, b));
    (d1 * d2 <= 0.0) && (d3 * d4 <= 0.0)
}

impl Area {
    pub fn new(points: Vec<[f32; 2]>) -> Area {
        Area {
            falloff: 1024,
            points: Some(points),
        }
    }

    pub fn points(&self) -> &[[f32; 2]] {
        self.points.as_deref().unwrap_or(&[])
    }

    fn edges(&self) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
        let p = self.points();
        (0..p.len()).map(move |i| (p[i], p[(i + 1) % p.len()]))
    }

    /// The point is inside.
    pub fn contains(&self, p: [f32; 2]) -> bool {
        let mut inside = false;
        for (a, b) in self.edges() {
            if (a[1] > p[1]) != (b[1] > p[1]) {
                let t = (p[1] - a[1]) as f64 / (b[1] - a[1]) as f64;
                inside ^= (p[0] as f64) < a[0] as f64 + t * (b[0] - a[0]) as f64;
            }
        }
        inside
    }

    /// Whether the area touches a cell: the rule by which the CK puts the region into XCLR (from the CK code,
    /// 2026-12-04).
    /// The cell is a square `[x0, x1] × [y0, y1]` with side 4096, all in f32. The area touches it if:
    ///
    /// 1. its bounds (with the fractional part dropped) are inside: `x0 ≤ min x`, `max x < x1`, the same for y;
    /// 2. or the cell centre is inside the polygon;
    /// 3. or the boundary crosses (touching counts) one of the cell sides; the right and top sides are shifted
    ///    inward by 0.001, so a boundary along the shared side of two cells touches only the right (top) one.
    pub fn covers(&self, x: i32, y: i32) -> bool {
        let p = self.points();
        if p.len() < 3 {
            return false;
        }
        let (x0, y0) = (x as f32 * CELL_SIZE, y as f32 * CELL_SIZE);
        let (x1, y1) = (x0 + CELL_SIZE, y0 + CELL_SIZE);
        let lo = |k: usize| p.iter().map(|v| v[k]).fold(f32::MAX, f32::min) as i32 as f32;
        let hi = |k: usize| p.iter().map(|v| v[k]).fold(f32::MIN, f32::max) as i32 as f32;
        if x0 <= lo(0) && hi(0) < x1 && y0 <= lo(1) && hi(1) < y1 {
            return true;
        }
        if self.contains([(x0 + x1) / 2.0, (y0 + y1) / 2.0]) {
            return true;
        }
        const E: f32 = 0.001;
        let sides = [
            ([x0, y0], [x1 - E, y0]),
            ([x0, y0], [x0, y1 - E]),
            ([x1 - E, y0], [x1 - E, y1 - E]),
            ([x0, y1 - E], [x1 - E, y1 - E]),
        ];
        sides.iter().any(|&(a, b)| self.edges().any(|(c, d)| segments_meet(a, b, c, d)))
    }

    /// Whether the boundary crosses itself (shared ends of adjacent edges are not a crossing).
    pub fn self_crossing(&self) -> bool {
        let e: Vec<_> = self.edges().collect();
        for i in 0..e.len() {
            for j in i + 1..e.len() {
                let ((a, b), (c, d)) = (e[i], e[j]);
                let s = |p, q, r| side(p, q, r).partial_cmp(&0.0);
                let apart = |x, y| {
                    x != y
                        && x != Some(std::cmp::Ordering::Equal)
                        && y != Some(std::cmp::Ordering::Equal)
                };
                if apart(s(a, b, c), s(a, b, d)) && apart(s(c, d, a), s(c, d, b)) {
                    return true;
                }
            }
        }
        false
    }

    /// Whether the area is fit to be written.
    pub fn validate(&self, index: usize) -> Result<()> {
        let p = self.points();
        if p.len() < 3 {
            return Err(Error::FewPoints(index));
        }
        if p.iter().flatten().any(|v| !v.is_finite()) {
            return Err(Error::NotFinite(index));
        }
        if self.self_crossing() {
            return Err(Error::SelfCrossing(index));
        }
        Ok(())
    }
}
