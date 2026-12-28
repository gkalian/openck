//! A reference's position, rotation and scale.
//!
//! In the record: `DATA` is the position (3 × f32) and rotation (3 × f32, radians), `XSCL` the scale (absent means 1).
//! The CK shows the rotation in degrees.
//!
//! The rotation order: see [`Order`] and docs/formats/world.md#поворот.

/// A row-major 3×3 matrix: `v' = M · v` for a column `v`.
pub type Mat3 = [[f32; 3]; 3];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Transform {
    pub pos: [f32; 3],
    /// Radians, as in `DATA`.
    pub rot: [f32; 3],
    pub scale: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            pos: [0.0; 3],
            rot: [0.0; 3],
            scale: 1.0,
        }
    }
}

fn f32_at(b: &[u8], i: usize) -> f32 {
    b.get(i * 4..i * 4 + 4)
        .map_or(0.0, |s| f32::from_le_bytes(s.try_into().unwrap()))
}

/// The order of rotation axes. The engine uses [`Order::ZYX`]: checked against LOD: the LOD models of
/// 3,341 Tamriel references placed by `DATA` match Bethesda's BTO only in this order
/// (test `rotation_order` in `tests/rotation.rs`). The others are for experiments.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    /// First X, then Y, then Z around the world axes, clockwise (looking from the end of the
    /// axis): `M = Rz(−z)·Ry(−y)·Rx(−x)`.
    XYZ,
    /// The engine: first Z, then Y, then X around the world axes (equivalently X, Y, Z around the model axes),
    /// clockwise: `M = Rx(−x)·Ry(−y)·Rz(−z)`.
    ZYX,
    /// Like `XYZ`, but counter-clockwise: `M = Rz(z)·Ry(y)·Rx(x)`.
    XYZccw,
    /// Like `ZYX`, but counter-clockwise: `M = Rx(x)·Ry(y)·Rz(z)`.
    ZYXccw,
}

fn mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut m = [[0.0; 3]; 3];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, c) in row.iter_mut().enumerate() {
            *c = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

fn rx(a: f64) -> [[f64; 3]; 3] {
    let (s, c) = a.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}
fn ry(a: f64) -> [[f64; 3]; 3] {
    let (s, c) = a.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}
fn rz(a: f64) -> [[f64; 3]; 3] {
    let (s, c) = a.sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

/// A rotation matrix from angles (radians) in the given order.
pub fn rotation_with(rot: [f32; 3], order: Order) -> Mat3 {
    let [x, y, z] = rot.map(f64::from);
    let m = match order {
        Order::XYZ => mul(&mul(&rz(-z), &ry(-y)), &rx(-x)),
        Order::ZYX => mul(&mul(&rx(-x), &ry(-y)), &rz(-z)),
        Order::XYZccw => mul(&mul(&rz(z), &ry(y)), &rx(x)),
        Order::ZYXccw => mul(&mul(&rx(x), &ry(y)), &rz(z)),
    };
    m.map(|r| r.map(|v| v as f32))
}

/// Engine angles ([`Order::ZYX`]) from a rotation matrix (the inverse of [`rotation_with`]); each angle is
/// in `[0, 2π)`, as the CK writes it.
pub fn angles_of(m: &Mat3) -> [f32; 3] {
    // M = Rx(a)·Ry(b)·Rz(c), a = −x, b = −y, c = −z:
    // M[0][2] = sin b, M[1][2] = −sin a·cos b, M[2][2] = cos a·cos b, M[0][1] = −cos b·sin c,
    // M[0][0] = cos b·cos c.
    let m = m.map(|r| r.map(f64::from));
    let sb = m[0][2].clamp(-1.0, 1.0);
    let b = sb.asin();
    let (a, c) = if sb.abs() < 0.999_999 {
        ((-m[1][2]).atan2(m[2][2]), (-m[0][1]).atan2(m[0][0]))
    } else {
        // Gimbal lock: X and Z rotate around the same axis, the whole rotation is attributed to Z.
        (0.0, m[1][0].atan2(m[1][1]))
    };
    [-a, -b, -c].map(|v| normalize(v) as f32)
}

fn normalize(a: f64) -> f64 {
    let t = std::f64::consts::TAU;
    let r = a.rem_euclid(t);
    if r >= t - 1e-9 { 0.0 } else { r }
}

impl Transform {
    /// From the `DATA` and `XSCL` subrecords (no `DATA` means zeros).
    pub fn from_fields(data: Option<&[u8]>, scale: Option<&[u8]>) -> Transform {
        let d = data.unwrap_or(&[]);
        Transform {
            pos: [f32_at(d, 0), f32_at(d, 1), f32_at(d, 2)],
            rot: [f32_at(d, 3), f32_at(d, 4), f32_at(d, 5)],
            scale: scale.filter(|s| s.len() >= 4).map_or(1.0, |s| f32_at(s, 0)),
        }
    }

    /// `DATA` bytes.
    pub fn data_bytes(&self) -> [u8; 24] {
        let mut b = [0u8; 24];
        for (i, v) in self.pos.iter().chain(&self.rot).enumerate() {
            b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// The rotation as the engine does it ([`Order::ZYX`]).
    pub fn rotation(&self) -> Mat3 {
        rotation_with(self.rot, Order::ZYX)
    }

    /// Model point → world point: `pos + scale · R · p`.
    pub fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let m = self.rotation();
        std::array::from_fn(|i| {
            self.pos[i] + self.scale * (0..3).map(|k| m[i][k] * p[k]).sum::<f32>()
        })
    }

    /// Set the rotation from a matrix.
    pub fn set_rotation(&mut self, m: &Mat3) {
        self.rot = angles_of(m);
    }

    /// Rotate around world axis `axis` (0 is X, 1 Y, 2 Z) by `angle` radians clockwise,
    /// like the CK rotation gizmo.
    pub fn rotate_world(&mut self, axis: usize, angle: f32) {
        let r = match axis {
            0 => rx(-f64::from(angle)),
            1 => ry(-f64::from(angle)),
            _ => rz(-f64::from(angle)),
        };
        let m = self.rotation().map(|r| r.map(f64::from));
        self.set_rotation(&mul(&r, &m).map(|r| r.map(|v| v as f32)));
    }

    /// Angles in degrees, as in the CK reference window.
    pub fn degrees(&self) -> [f32; 3] {
        self.rot.map(f32::to_degrees)
    }

    pub fn set_degrees(&mut self, d: [f32; 3]) {
        self.rot = d.map(|v| normalize(f64::from(v).to_radians()) as f32);
    }
}
