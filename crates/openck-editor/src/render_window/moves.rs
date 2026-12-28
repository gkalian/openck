//! What the Render Window does to the transforms of the selected references. No window and no session here.

use glam::{Mat3, Mat4, Quat, Vec3};
use openck_plugins::GlobalId;
use openck_world::Transform;

pub type Places = Vec<(GlobalId, Transform)>;

/// The scale limits of XSCL as the CK's reference window has them ⚠.
const SCALE: std::ops::RangeInclusive<f32> = 0.01..=10.0;

fn rotation(t: &Transform) -> Mat3 {
    Mat3::from_cols_array_2d(&t.rotation()).transpose()
}

/// Where a model stands relative to `origin`: the picture is drawn near zero, far from it `f32` is too coarse.
pub fn matrix(t: &Transform, origin: Vec3) -> Mat4 {
    Mat4::from_translation(Vec3::from(t.pos) - origin) * Mat4::from_mat3(rotation(t)) * Mat4::from_scale(Vec3::splat(t.scale))
}

/// The axis of a reference (0 X, 1 Y, 2 Z), or of the world.
pub fn axis(t: Option<&Transform>, i: usize) -> Vec3 {
    t.map_or(Vec3::AXES[i], |t| rotation(t).col(i))
}

pub fn snap(v: f32, step: f32) -> f32 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

/// The delta that puts the point on the grid along the world axes it moves on.
pub fn snap_delta(from: Vec3, delta: Vec3, step: f32) -> Vec3 {
    Vec3::from_array(std::array::from_fn(|i| if delta[i].abs() < 1e-4 { 0.0 } else { snap(from[i] + delta[i], step) - from[i] }))
}

/// The point of the grid that stands and is turned as a reference is, nearest to `p`.
pub fn on_grid_of(frame: &Transform, p: Vec3, step: f32) -> Vec3 {
    if step <= 0.0 {
        return p;
    }
    let (at, turn) = (Vec3::from(frame.pos), rotation(frame));
    let own = turn.transpose() * (p - at);
    // Halves go away from zero, as in the CK.
    at + turn * Vec3::from_array(own.to_array().map(|v| (v / step).round() * step))
}

/// The angles, whole steps of degrees away from those of a reference; each axis by itself, as in the CK.
pub fn on_angles_of(frame: &Transform, rot: [f32; 3], step: f32) -> [f32; 3] {
    std::array::from_fn(|i| {
        let d = (rot[i] - frame.rot[i]).to_degrees();
        (snap(d, step).to_radians() + frame.rot[i]).rem_euclid(std::f32::consts::TAU)
    })
}

pub fn moved(from: &[(GlobalId, Transform)], delta: Vec3) -> Places {
    let put = |t: &Transform| Transform { pos: (Vec3::from(t.pos) + delta).to_array(), ..*t };
    from.iter().map(|(g, t)| (*g, put(t))).collect()
}

/// Turn everything round the line through `pivot` along the unit `axis`, counterclockwise seen from its end.
pub fn turned(from: &[(GlobalId, Transform)], pivot: Vec3, axis: Vec3, angle: f32) -> Places {
    let q = Quat::from_axis_angle(axis, angle);
    let turn = |t: &Transform| {
        let mut out = *t;
        out.pos = (pivot + q * (Vec3::from(t.pos) - pivot)).to_array();
        out.set_rotation(&(Mat3::from_quat(q) * rotation(t)).transpose().to_cols_array_2d());
        out
    };
    from.iter().map(|(g, t)| (*g, turn(t))).collect()
}

/// Every reference is scaled in its place.
pub fn scaled(from: &[(GlobalId, Transform)], k: f32) -> Places {
    let put = |t: &Transform| Transform { scale: (t.scale * k).clamp(*SCALE.start(), *SCALE.end()), ..*t };
    from.iter().map(|(g, t)| (*g, put(t))).collect()
}

/// The middle of the positions; for one reference its own.
pub fn pivot(from: &[(GlobalId, Transform)]) -> Vec3 {
    // From the first one, so that nothing is lost in the sum of large coordinates.
    let Some(first) = from.first().map(|(_, t)| Vec3::from(t.pos)) else { return Vec3::ZERO };
    first + from.iter().map(|(_, t)| Vec3::from(t.pos) - first).sum::<Vec3>() / from.len() as f32
}

/// The one-click changes of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    /// To the last selected one, along one axis.
    AlignPos(usize),
    AlignAllPos,
    AlignRotation,
    AlignScale,
    ResetRotation,
    ResetScale,
    RandomTurn,
    RandomScale,
}

/// The last of `from` is the last selected one. `random` gives numbers 0..1.
pub fn quick(from: &[(GlobalId, Transform)], what: Quick, mut random: impl FnMut() -> f32) -> Places {
    let Some((_, last)) = from.last().copied() else { return Vec::new() };
    let mut change = |t: &Transform| {
        let mut t = *t;
        match what {
            Quick::AlignPos(i) => t.pos[i] = last.pos[i],
            Quick::AlignAllPos => t.pos = last.pos,
            Quick::AlignRotation => t.rot = last.rot,
            Quick::AlignScale => t.scale = last.scale,
            Quick::ResetRotation => t.rot = [0.0; 3],
            Quick::ResetScale => t.scale = 1.0,
            Quick::RandomTurn => t = turned(&[(GlobalId(0), t)], Vec3::from(t.pos), Vec3::Z, random() * std::f32::consts::TAU)[0].1,
            Quick::RandomScale => t.scale = 0.8 + 0.4 * random(),
        }
        t
    };
    from.iter().map(|(g, t)| (*g, change(t))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pos: [f32; 3], rot: [f32; 3], scale: f32) -> Transform {
        Transform { pos, rot, scale }
    }

    #[test]
    fn matrix_is_the_transform() {
        let t = at([100_000.0, -50_000.0, 30.0], [0.3, -1.1, 2.0], 1.5);
        let origin = Vec3::new(98_304.0, -53_248.0, 0.0);
        let p = [10.0, 20.0, -5.0];
        let want = Vec3::from(t.apply(p)) - origin;
        assert!((matrix(&t, origin).transform_point3(Vec3::from(p)) - want).length() < 0.05);
        assert!((axis(Some(&t), 2) - rotation(&t) * Vec3::Z).length() < 1e-6);
    }

    #[test]
    fn grid() {
        assert_eq!((snap(33.0, 64.0), snap(31.0, 64.0), snap(31.0, 0.0)), (64.0, 0.0, 31.0));
        // Only the axes that move get on the grid.
        assert_eq!(snap_delta(Vec3::new(10.0, 10.0, 7.0), Vec3::new(50.0, 0.0, 0.0), 64.0), Vec3::new(54.0, 0.0, 0.0));
    }

    #[test]
    fn grid_of_a_reference() {
        let f = at([10.0, 20.0, 5.0], [0.0, 0.0, std::f32::consts::FRAC_PI_2], 1.0);
        let p = on_grid_of(&f, Vec3::new(75.0, 20.0 + 100.0, 5.0 - 33.0), 64.0);
        assert!((p - Vec3::new(74.0, 148.0, -59.0)).length() < 1e-3, "{p}");
        assert_eq!(on_grid_of(&f, Vec3::ONE, 0.0), Vec3::ONE);
        let r = on_angles_of(&f, [0.0, 50f32.to_radians(), 130f32.to_radians()], 45.0).map(|a| a.to_degrees().round());
        assert_eq!(r, [0.0, 45.0, 135.0]);
    }

    #[test]
    fn turning() {
        let (a, b) = (GlobalId(1), GlobalId(2));
        let from = [(a, at([0.0; 3], [0.0; 3], 1.0)), (b, at([10.0, 0.0, 0.0], [0.4, 0.2, 0.0], 1.0))];
        assert_eq!(pivot(&from), Vec3::new(5.0, 0.0, 0.0));
        let r = turned(&from, Vec3::ZERO, Vec3::Z, std::f32::consts::FRAC_PI_2);
        assert!((Vec3::from(r[1].1.pos) - Vec3::Y * 10.0).length() < 1e-4);
        // A point of the object goes with it.
        let p = Vec3::from(from[1].1.apply([1.0, 2.0, 3.0]));
        assert!((Vec3::from(r[1].1.apply([1.0, 2.0, 3.0])) - Vec3::new(-p.y, p.x, p.z)).length() < 1e-4);
        // The angles of the CK go clockwise.
        assert!((r[0].1.rot[2].rem_euclid(std::f32::consts::TAU) - 1.5 * std::f32::consts::PI).abs() < 1e-4);
        assert_eq!(scaled(&from, 100.0)[0].1.scale, 10.0);
    }

    #[test]
    fn quick_changes() {
        let from = [(GlobalId(1), at([1.0, 2.0, 3.0], [0.5; 3], 2.0)), (GlobalId(2), at([4.0, 5.0, 6.0], [0.1; 3], 0.5))];
        let q = |w| quick(&from, w, || 0.5)[0].1;
        assert_eq!(q(Quick::AlignPos(1)).pos, [1.0, 5.0, 3.0]);
        assert_eq!(q(Quick::AlignAllPos).pos, [4.0, 5.0, 6.0]);
        assert_eq!(q(Quick::AlignRotation).rot, [0.1; 3]);
        assert_eq!((q(Quick::AlignScale).scale, q(Quick::ResetScale).scale, q(Quick::RandomScale).scale), (0.5, 1.0, 1.0));
        assert_eq!(q(Quick::ResetRotation).rot, [0.0; 3]);
        assert_eq!(q(Quick::RandomTurn).pos, [1.0, 2.0, 3.0]);
        assert!(quick(&[], Quick::ResetScale, || 0.0).is_empty());
    }
}
