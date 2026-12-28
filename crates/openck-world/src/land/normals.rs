//! Landscape point normals from heights.
//!
//! VNML is i8 triples (x, y, z), vector length ≈127, z up. A normal is computed from the heights of neighbouring
//! points; at a cell edge, from the points of the neighbouring cell. Which kernel the CK uses: see [`Kernel`] and
//! docs/formats/land.md#нормали.

use crate::land::format::{POINTS, SIDE, SPACING};

/// Difference kernel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kernel {
    /// Central differences over four neighbours.
    Central,
    /// 3 × 3 Sobel (diagonal neighbours weighted 1, axial ones 2).
    Sobel,
    /// Sum of the normalized normals of four triangles (the point and two axial neighbours).
    Faces4,
    /// As the CK does ([`normal_for`]).
    Ck,
}

/// The default kernel is the CK rule, docs/formats/land.md#нормали.
pub const DEFAULT: Kernel = Kernel::Ck;

/// The normal of world point `(gx, gy)`. `z` is as in [`normal_at`].
pub fn normal_for(kernel: Kernel, gx: i32, gy: i32, z: impl Fn(i32, i32) -> Option<f32>) -> [i8; 3] {
    match kernel {
        Kernel::Ck => normal_ck(gx, gy, z),
        k => normal_at(k, z),
    }
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.map(|x| x / l)
}

/// Packing as the CK does: ×127 and the fraction dropped.
fn pack(v: [f32; 3]) -> [i32; 3] {
    v.map(|x| (x * 127.0) as i32)
}

/// Unpacking as the CK does when reading: /127 and normalization (`1 / √`, then multiplication).
fn unpack(n: [i32; 3]) -> [f32; 3] {
    let v = n.map(|x| x as f32 / 127.0);
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l <= 0.0 {
        return [0.0; 3];
    }
    let s = 1.0 / l;
    v.map(|x| x * s)
}

/// The CK (Gamebryo) fast square root: the mantissa of √x comes from a 256-entry table indexed by the seven top
/// mantissa
/// bits of x and the exponent parity; the table holds the roots of the lower ends of these intervals, so the root is
/// slightly below the exact one.
fn fast_sqrt(x: f32) -> f32 {
    use std::sync::OnceLock;
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0; 256];
        for i in 0..128u32 {
            t[i as usize] = f32::from_bits((0x3f80 | i) << 16).sqrt().to_bits() & 0x7f_ffff;
            t[128 + i as usize] = f32::from_bits((0x4000 | i) << 16).sqrt().to_bits() & 0x7f_ffff;
        }
        t
    });
    if x == 0.0 {
        return 0.0;
    }
    let b = x.to_bits();
    let e = ((b >> 23) as u16).wrapping_sub(0x7f) as i16;
    let mut m = b & 0x7f_ffff;
    if e & 1 != 0 {
        m |= 0x80_0000;
    }
    f32::from_bits(t[(m >> 16) as usize] | (((e >> 1) + 0x7f) as u32) << 23)
}

/// Normalization with the fast root, as for face normals in the CK.
fn unit_fast(v: [f32; 3]) -> [f32; 3] {
    let l2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    let s = if l2 == 0.0 { 0.0 } else { 1.0 / fast_sqrt(l2) };
    v.map(|x| x * s)
}

/// The CK rule (from the CK code 2026-12-02, checked against LAND saved by CK 1.7.99). Squares are split into triangles
/// in
/// a checkerboard pattern: eight triangles meet at a point with an even coordinate sum, four at an odd one. Triangle
/// normals are normalized with the fast root ([`fast_sqrt`]) and summed from zero separately per cell quadrant
/// (17 × 17); the sum is normalized exactly, ×127, the fraction dropped. A point on a quadrant or cell seam gets the
/// average of the unpacked normals of all quadrants containing it, ×127, the fraction dropped. Then the normal is
/// unpacked
/// and packed again until it stops changing: this is how the CK rewrites the neighbours' normals on every cell
/// recompute.
fn normal_ck(gx: i32, gy: i32, z: impl Fn(i32, i32) -> Option<f32>) -> [i8; 3] {
    const RING: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
    let z0 = z(0, 0).unwrap_or(0.0);
    let edge = |(x, y): (i32, i32)| {
        let h = z(y, x).unwrap_or(z0) - z0;
        [x as f32 * SPACING, y as f32 * SPACING, h]
    };
    let face = |a: [f32; 3], b: [f32; 3]| {
        unit_fast([
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ])
    };
    let (seam_x, seam_y) = (gx.rem_euclid(16) == 0, gy.rem_euclid(16) == 0);
    // Sums per quadrant: [west/east][south/north]; off the seam, all in one.
    let mut sums = [[[0f32; 3]; 2]; 2];
    let mut used = [[false; 2]; 2];
    for i in (0..8).step_by(2) {
        let (a, m, b) = (RING[i], RING[i + 1], RING[(i + 2) % 8]);
        let (qx, qy) = (usize::from(seam_x && m.0 > 0), usize::from(seam_y && m.1 > 0));
        used[qx][qy] = true;
        let q = &mut sums[qx][qy];
        let mut add = |p, r| {
            let n = face(edge(p), edge(r));
            (0..3).for_each(|k| q[k] += n[k]);
        };
        if (gx + gy).rem_euclid(2) == 0 {
            add(a, m);
            add(m, b);
        } else {
            add(a, b);
        }
    }
    let parts: Vec<[i32; 3]> = (0..4)
        .filter(|i| used[i / 2][i % 2])
        .map(|i| pack(unit(sums[i / 2][i % 2])))
        .collect();
    let mut n = if let [one] = parts[..] {
        one
    } else {
        let mut s = [0f32; 3];
        for p in &parts {
            let u = unpack(*p);
            (0..3).for_each(|k| s[k] += u[k]);
        }
        pack(s.map(|v| v / parts.len() as f32))
    };
    if n == [0; 3] {
        return [0, 0, 127];
    }
    // Converges in one or two passes; the limit guards against looping at a rounding boundary.
    for _ in 0..4 {
        let next = pack(unpack(n));
        if next == n {
            break;
        }
        n = next;
    }
    n.map(|v| v as i8)
}

/// A point's normal: `z(dr, dc)` is the height of the point shifted by `dr` rows and `dc` columns, `None` means
/// no point (the edge of the world); then the point's own height is used.
pub fn normal_at(kernel: Kernel, z: impl Fn(i32, i32) -> Option<f32>) -> [i8; 3] {
    let z0 = z(0, 0).unwrap_or(0.0);
    let h = |dr: i32, dc: i32| z(dr, dc).unwrap_or(z0);
    let (dx, dy, dz) = match kernel {
        // The CK rule needs the point's place: without it, the closest kernel that needs no place.
        Kernel::Ck => return normal_at(Kernel::Faces4, z),
        Kernel::Central => (h(0, -1) - h(0, 1), h(-1, 0) - h(1, 0), 2.0 * SPACING),
        Kernel::Sobel => {
            let dx = (h(1, -1) + 2.0 * h(0, -1) + h(-1, -1)) - (h(1, 1) + 2.0 * h(0, 1) + h(-1, 1));
            let dy = (h(-1, -1) + 2.0 * h(-1, 0) + h(-1, 1)) - (h(1, -1) + 2.0 * h(1, 0) + h(1, 1));
            (dx, dy, 8.0 * SPACING)
        }
        Kernel::Faces4 => {
            let e = |dr: i32, dc: i32| [dc as f32 * SPACING, dr as f32 * SPACING, h(dr, dc) - z0];
            let face = |a: [f32; 3], b: [f32; 3]| {
                let n = [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ];
                let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                n.map(|v| v / l)
            };
            let ring = [e(0, 1), e(1, 0), e(0, -1), e(-1, 0)];
            let mut s = [0f32; 3];
            for i in 0..4 {
                let f = face(ring[i], ring[(i + 1) % 4]);
                for k in 0..3 {
                    s[k] += f[k];
                }
            }
            (s[0], s[1], s[2])
        }
    };
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    [dx, dy, dz].map(|v| (v / len * 127.0).trunc() as i8)
}

/// Normals of a whole cell: `z(row, col)` is the height of a cell point or (with `row`/`col` outside 0..=32)
/// of a point of the neighbouring cell.
pub fn cell_normals(kernel: Kernel, z: impl Fn(i32, i32) -> Option<f32>) -> Vec<[u8; 3]> {
    let mut out = Vec::with_capacity(POINTS);
    for r in 0..SIDE as i32 {
        for c in 0..SIDE as i32 {
            let n = normal_for(kernel, c, r, |dr, dc| z(r + dr, c + dc));
            out.push(n.map(|v| v as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::fast_sqrt;

    #[test]
    fn fast_sqrt_like_ck() {
        // Ends of the table intervals are exact; inside an interval, the root of its lower end.
        assert_eq!(fast_sqrt(4.0), 2.0);
        assert_eq!(fast_sqrt(2.0), 2f32.sqrt());
        assert_eq!(fast_sqrt(1.5), 1.5f32.sqrt());
        assert_eq!(fast_sqrt(1.505), 1.5f32.sqrt());
        assert_eq!(fast_sqrt(6.02), 6f32.sqrt());
        assert_eq!(fast_sqrt(0.0), 0.0);
    }
}
