//! The NVNM search grid: which triangles touch a cell.
//!
//! The rule was derived from the data (docs/formats/navmesh.md#сетка): the divisor, bounds and step are as in the CK,
//! cell lists match for 97–99 % of cells. The CK's check has a bug: it writes some triangles that do not touch the
//! cell into it. We repeat what is seen in the data; an extra
//! triangle in a cell is harmless.

use crate::navmesh::nvnm::{Geometry, Grid};

/// Cell offset towards the origin.
const EPS: f64 = 1e-4;

/// Grid divisor by the number of triangles.
pub fn divisor(triangles: usize) -> u32 {
    match triangles {
        0..=16 => 1,
        17..=49 => 2,
        n => (n as u32 / 50 + 2).min(12),
    }
}

/// Whether a triangle falls into cell `lo..hi` (already offset).
fn touches(t: &[[f64; 2]; 3], lo: [f64; 2], hi: [f64; 2]) -> bool {
    for k in 0..2 {
        let min = t.iter().map(|v| v[k]).fold(f64::MAX, f64::min);
        let max = t.iter().map(|v| v[k]).fold(f64::MIN, f64::max);
        if max < lo[k] || min > hi[k] {
            return false;
        }
    }
    for k in 0..3 {
        let a = t[k];
        let b = t[(k + 1) % 3];
        // The inward normal (counter-clockwise winding) and the cell corner nearest to the inside.
        let (nx, ny) = (a[1] - b[1], b[0] - a[0]);
        let px = if nx > 0.0 { hi[0] } else { lo[0] };
        let py = if ny > 0.0 { hi[1] } else { lo[1] };
        if (px - a[0]) * nx + (py - a[1]) * ny >= 0.0 {
            continue;
        }
        // The cell is entirely outside the edge, but in these cases the CK does not reject it.
        let low_right = nx > 0.0 && ny <= 0.0;
        let kept = match k {
            0 => low_right && t[2][1] >= lo[1],
            1 => nx <= 0.0 && ny <= 0.0,
            _ => low_right && t[1][0] <= hi[0],
        };
        if !kept {
            return false;
        }
    }
    true
}

/// A grid from the geometry; `None` means no vertices. Degenerate (deleted) triangles are not included.
pub fn build(g: &Geometry) -> Option<Grid> {
    let (min, max) = g.bounds()?;
    let divisor = divisor(g.triangles.len());
    // Multiplication by the reciprocal in f32, not division: this way the step matches the CK exactly.
    let inv = 1.0f32 / divisor as f32;
    let size = [(max[0] - min[0]) * inv, (max[1] - min[1]) * inv];
    let n = divisor as usize;
    let mut cells = vec![Vec::new(); n * n];
    for (i, t) in g.triangles.iter().enumerate() {
        if g.degenerate(t) || t.vertices.iter().any(|v| *v as usize >= g.vertices.len()) {
            continue;
        }
        let pts = t.vertices.map(|v| {
            let v = g.vertices[v as usize];
            [v[0] as f64, v[1] as f64]
        });
        // Cells the bounding box touches, with a margin of one.
        let span = |k: usize| {
            let lo = pts.iter().map(|p| p[k]).fold(f64::MAX, f64::min) - min[k] as f64;
            let hi = pts.iter().map(|p| p[k]).fold(f64::MIN, f64::max) - min[k] as f64;
            if size[k] <= 0.0 {
                return (0, n - 1);
            }
            let cell = |v: f64| ((v / size[k] as f64).floor() as i64).clamp(0, n as i64 - 1);
            let (a, b) = (cell(lo), cell(hi));
            ((a - 1).max(0) as usize, (b + 1).min(n as i64 - 1) as usize)
        };
        let ((x0, x1), (y0, y1)) = (span(0), span(1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let corner = |k: usize, i: usize| min[k] as f64 + size[k] as f64 * i as f64 - EPS;
                let lo = [corner(0, x), corner(1, y)];
                let hi = [corner(0, x + 1), corner(1, y + 1)];
                if touches(&pts, lo, hi) {
                    cells[y * n + x].push(i as u16);
                }
            }
        }
    }
    Some(Grid {
        divisor,
        size,
        min,
        max,
        cells,
    })
}
