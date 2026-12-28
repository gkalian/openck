//! Lines drawn with the scene: boxes, spheres, cell borders.

use glam::{Mat4, Vec3};
use openck_session::SceneLand;

use crate::render::{Face, Line};

pub fn box_corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z })
    })
}

/// The edges as pairs of the numbers of [`box_corners`].
pub fn box_edges() -> impl Iterator<Item = (usize, usize)> {
    (0..8).flat_map(|i| [1, 2, 4].into_iter().filter(move |bit| i & bit == 0).map(move |bit| (i, i | bit)))
}

pub fn push_box(out: &mut Vec<Line>, world: &Mat4, (lo, hi): (Vec3, Vec3), color: [u8; 4]) {
    let c = box_corners(lo, hi).map(|p| world.transform_point3(p));
    out.extend(box_edges().map(|(a, b)| Line { a: c[a], b: c[b], color }));
}

/// Three circles; `half` are the radii along the axes.
pub fn push_sphere(out: &mut Vec<Line>, world: &Mat4, half: Vec3, color: [u8; 4]) {
    const N: usize = 40;
    for i in 0..3 {
        let (a, b) = (Vec3::AXES[(i + 1) % 3] * half, Vec3::AXES[(i + 2) % 3] * half);
        let at = |k: usize| {
            let (s, c) = (k as f32 / N as f32 * std::f32::consts::TAU).sin_cos();
            world.transform_point3(a * c + b * s)
        };
        out.extend((0..N).map(|k| Line { a: at(k), b: at(k + 1), color }));
    }
}

/// The faces of a sphere: ten turns and ten belts, as the CK makes the one of Test Radius.
pub fn push_ball(out: &mut Vec<Face>, world: &Mat4, radius: f32, color: [u8; 4]) {
    const N: usize = 10;
    let at = |turn: usize, belt: usize| {
        let (a, b) = (turn as f32 / N as f32 * std::f32::consts::TAU, belt as f32 / N as f32 * std::f32::consts::PI);
        world.transform_point3(Vec3::new(a.cos() * b.sin(), a.sin() * b.sin(), b.cos()) * radius)
    };
    for (i, k) in (0..N).flat_map(|i| (0..N).map(move |k| (i, k))) {
        let [a, b, c, d] = [at(i, k), at(i + 1, k), at(i + 1, k + 1), at(i, k + 1)];
        // At the poles one side of the quad is a point.
        if k > 0 {
            out.push(Face { points: [a, b, c], color });
        }
        if k + 1 < N {
            out.push(Face { points: [a, c, d], color });
        }
    }
}

/// The edges of a landscape, a little above it. `corner` is its south-western corner.
/// The grid of a picture without perspective, as the CK's: in the plane of two axes of the world that is nearest to the picture, by the
/// steps of the snap; when there would be more than 32 lines one way, by so many steps that there are not.
/// `half` is how much of the scene is seen to each side of `middle`.
pub fn push_grid(out: &mut Vec<Line>, step: f32, middle: Vec3, origin: Vec3, [right, up, forward]: [Vec3; 3], half: [f32; 2], color: [u8; 4]) {
    const MOST: f32 = 32.0;
    let f = forward.abs();
    let (a, b) = if f.z >= f.x && f.z >= f.y { (0, 1) } else if f.y >= f.x { (0, 2) } else { (1, 2) };
    let span = |i: usize| right[i].abs() * half[0] + up[i].abs() * half[1];
    let step = step.max(1.0);
    let long = span(a).max(span(b)) * 2.0;
    let step = step * (long / (step * MOST)).ceil().max(1.0);
    // The lines are where the world has them, not the scene.
    let ends = |i: usize| (((middle[i] + origin[i] - span(i)) / step).ceil() as i64, ((middle[i] + origin[i] + span(i)) / step).floor() as i64);
    for (across, along) in [(a, b), (b, a)] {
        let (from, to) = ends(across);
        for n in from..=to {
            let mut p = middle;
            p[across] = (n as f64 * f64::from(step) - f64::from(origin[across])) as f32;
            let mut q = p;
            (p[along], q[along]) = (middle[along] - span(along), middle[along] + span(along));
            out.push(Line { a: p, b: q, color });
        }
    }
}

pub fn push_border(out: &mut Vec<Line>, land: &SceneLand, corner: Vec3, color: [u8; 4]) {
    const N: usize = 32;
    let at = |x: usize, y: usize| {
        let z = land.heights.get(y * (N + 1) + x).copied().unwrap_or(0.0);
        corner + Vec3::new(x as f32 * 128.0, y as f32 * 128.0, z + 6.0)
    };
    for i in 0..N {
        for (a, b) in [((i, 0), (i + 1, 0)), ((i, N), (i + 1, N)), ((0, i), (0, i + 1)), ((N, i), (N, i + 1))] {
            out.push(Line { a: at(a.0, a.1), b: at(b.0, b.1), color });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes() {
        let mut out = Vec::new();
        push_box(&mut out, &Mat4::from_translation(Vec3::X), (Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)), [0; 4]);
        assert_eq!(out.len(), 12);
        assert!(out.iter().all(|l| [1.0, 2.0, 3.0].contains(&(l.b - l.a).length())));
        out.clear();
        push_sphere(&mut out, &Mat4::IDENTITY, Vec3::splat(5.0), [0; 4]);
        assert!(out.iter().all(|l| (l.a.length() - 5.0).abs() < 1e-3));
        let mut ball = Vec::new();
        push_ball(&mut ball, &Mat4::from_scale(Vec3::splat(2.0)), 5.0, [0; 4]);
        assert_eq!(ball.len(), 180);
        assert!(ball.iter().flat_map(|f| f.points).all(|p| (p.length() - 10.0).abs() < 1e-3));
        assert!(ball.iter().all(|f| (f.points[1] - f.points[0]).cross(f.points[2] - f.points[0]).length() > 0.1));
    }
}
