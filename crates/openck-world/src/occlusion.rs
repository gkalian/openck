//! Occlusion planes (`PlaneMarker` with `XOCP`): the game does not draw what is behind them,
//! docs/formats/world.md#окклюзия.

use openck_plugins::{GlobalId, PluginSet};

use crate::transform::Transform;
use crate::{World, u32_at};

/// `XOCP`: engine-ready numbers the CK computes from `DATA` and `XPRM`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// Half width and half height.
    pub half: [f32; 2],
    pub pos: [f32; 3],
    /// Rotation: axis and angle.
    pub axis: [f32; 3],
    pub angle: f32,
}

impl Plane {
    pub fn decode(d: &[u8]) -> Option<Plane> {
        if d.len() != 36 {
            return None;
        }
        let v: Vec<f32> = (0..9).filter_map(|i| u32_at(d, 4 * i)).map(f32::from_bits).collect();
        Some(Plane { half: [v[0], v[1]], pos: [v[2], v[3], v[4]], axis: [v[5], v[6], v[7]], angle: v[8] })
    }

    pub fn encode(&self) -> Vec<u8> {
        [&self.half[..], &self.pos, &self.axis, &[self.angle]].concat().iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// What should be in `XOCP`: `half` is the first and third numbers of `XPRM`, the rest comes from the reference's
    /// transform.
    pub fn of(half: [f32; 3], t: &Transform) -> Plane {
        let m = t.rotation();
        // The CK measures the angle clockwise, like the reference's rotation itself.
        let cos = ((m[0][0] + m[1][1] + m[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
        let v = [m[1][2] - m[2][1], m[2][0] - m[0][2], m[0][1] - m[1][0]];
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let axis = match n > 1e-6 {
            true => v.map(|x| x / n),
            // A half turn: the axis comes from a column; without rotation, the X axis, as the CK writes it.
            false if cos < 0.0 => {
                let k = (0..3).max_by(|a, b| m[*a][*a].total_cmp(&m[*b][*b])).unwrap_or(0);
                let d = ((m[k][k] + 1.0) / 2.0).max(0.0).sqrt().max(1e-6);
                std::array::from_fn(|i| if i == k { d } else { (m[i][k] + m[k][i]) / (4.0 * d) })
            }
            false => [1.0, 0.0, 0.0],
        };
        Plane { half: [half[0], half[2]], pos: t.pos, axis, angle: cos.acos() }
    }

    /// How much they differ: angles in degrees; position and sizes in units.
    pub fn off(&self, o: &Plane) -> (f32, f32) {
        let q = |p: &Plane| {
            let (s, c) = (p.angle / 2.0).sin_cos();
            [p.axis[0] * s, p.axis[1] * s, p.axis[2] * s, c]
        };
        let d: f32 = q(self).iter().zip(q(o)).map(|(a, b)| a * b).sum();
        let far = self.half.iter().zip(&o.half).chain(self.pos.iter().zip(&o.pos)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        (2.0 * d.abs().min(1.0).acos().to_degrees(), far)
    }
}

/// A cell's plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Occluder {
    pub id: GlobalId,
    /// What is written in `XOCP`.
    pub stored: Plane,
    /// Computed from `DATA` and `XPRM`.
    pub actual: Plane,
}

impl Occluder {
    /// `XOCP` was not recomputed after the reference was edited: the game will occlude the wrong place.
    pub fn stale(&self) -> bool {
        let (angle, far) = self.stored.off(&self.actual);
        angle > 0.5 || far > 1.0
    }
}

/// A cell's occlusion planes.
pub fn of_cell(world: &World, set: &PluginSet, cell: GlobalId) -> Vec<Occluder> {
    let one = |id: GlobalId| -> Option<Occluder> {
        let r = world.refs.get(&id).filter(|r| !r.deleted && !r.disabled)?;
        let (_, rec) = set.winner(id)?;
        let f = rec.fields().ok()?;
        let get = |s: &[u8; 4]| f.iter().find(|f| f.sig.0 == *s).map(|f| &f.data[..]);
        let stored = Plane::decode(get(b"XOCP")?)?;
        let prim = get(b"XPRM").unwrap_or(&[]);
        let half = std::array::from_fn(|i| u32_at(prim, 4 * i).map_or(0.0, f32::from_bits));
        Some(Occluder { id, stored, actual: Plane::of(half, &r.transform) })
    };
    world.refs_in(cell).into_iter().filter_map(one).collect()
}
