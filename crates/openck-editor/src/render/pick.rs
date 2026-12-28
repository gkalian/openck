//! Rays against models, and what the camera sees: no OpenGL here.

use glam::{Mat4, Vec3, Vec4};

use super::load::{ModelData, flag};

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    /// Any length: distances are counted in it.
    pub dir: Vec3,
}

impl Ray {
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }

    fn inside(&self, inverse: &Mat4) -> Ray {
        Ray { origin: inverse.transform_point3(self.origin), dir: inverse.transform_vector3(self.dir) }
    }

    /// The front of a triangle is where its corners go counterclockwise; `both` counts the back too.
    pub fn triangle(&self, [a, b, c]: [Vec3; 3], both: bool) -> Option<f32> {
        let (e1, e2) = (b - a, c - a);
        let p = self.dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-12 || (det < 0.0 && !both) {
            return None;
        }
        let s = self.origin - a;
        let u = s.dot(p) / det;
        let q = s.cross(e1);
        let v = self.dir.dot(q) / det;
        let t = e2.dot(q) / det;
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
    }

    /// Where the ray enters the box; 0 from the inside.
    pub fn aabb(&self, lo: Vec3, hi: Vec3) -> Option<f32> {
        let (mut enter, mut leave) = (0.0f32, f32::INFINITY);
        for i in 0..3 {
            let (a, b) = ((lo[i] - self.origin[i]) / self.dir[i], (hi[i] - self.origin[i]) / self.dir[i]);
            // `min` and `max` pass over the NaN of a ray that runs along a side.
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        (enter <= leave).then_some(enter)
    }

    /// The box `lo..hi` placed by `world`.
    pub fn placed_box(&self, world: &Mat4, lo: Vec3, hi: Vec3) -> Option<f32> {
        self.inside(&world.inverse()).aabb(lo, hi)
    }

    pub fn plane(&self, point: Vec3, normal: Vec3) -> Option<f32> {
        let d = self.dir.dot(normal);
        let t = (point - self.origin).dot(normal) / d;
        (d.abs() > 1e-5 && t > 0.0).then_some(t)
    }

    /// The parameter of the point of the line `point + s·axis` nearest to the ray; `None` if they are nearly parallel.
    pub fn along(&self, point: Vec3, axis: Vec3) -> Option<f32> {
        let w = point - self.origin;
        let (a, b, c) = (axis.dot(axis), axis.dot(self.dir), self.dir.dot(self.dir));
        let det = a * c - b * b;
        (det > 1e-4 * a * c).then(|| (b * self.dir.dot(w) - c * axis.dot(w)) / det)
    }
}

struct Part {
    world: Mat4,
    points: Vec<Vec3>,
    triangles: Vec<[u16; 3]>,
    both_sides: bool,
}

/// The triangles of a model kept for picking.
pub struct Shape {
    meshes: Vec<Part>,
    bounds: Option<(Vec3, Vec3)>,
    pub bytes: usize,
}

impl Shape {
    pub fn new(d: &ModelData) -> Shape {
        let meshes: Vec<_> = d
            .meshes
            .iter()
            .map(|m| Part {
                world: m.world,
                points: m.vertices.iter().map(|v| Vec3::from(v.position)).collect(),
                triangles: m.indices.clone(),
                both_sides: m.look.flags2 & flag::DOUBLE_SIDED != 0,
            })
            .collect();
        let bytes = meshes.iter().map(|m| m.points.len() * 12 + m.triangles.len() * 6).sum();
        Shape { meshes, bounds: d.bounds, bytes }
    }

    /// The nearest hit of the model placed by `world`. What is not drawn from this side, as a roof from above, is passed.
    pub fn hit(&self, world: &Mat4, ray: &Ray) -> Option<f32> {
        let (lo, hi) = self.bounds?;
        // A flat model still has a box to hit.
        ray.placed_box(world, lo - 0.1, hi + 0.1)?;
        let mut best: Option<f32> = None;
        for m in &self.meshes {
            // The parameter is the same in every space: the direction is not normalized.
            let r = ray.inside(&(world * m.world).inverse());
            for t in m.triangles.iter().filter_map(|t| r.triangle(t.map(|i| m.points[i as usize]), m.both_sides)) {
                if best.is_none_or(|b| t < b) {
                    best = Some(t);
                }
            }
        }
        best
    }
}

/// The planes of the picture's volume.
pub struct Frustum([Vec4; 6]);

impl Frustum {
    pub fn new(view_projection: &Mat4) -> Frustum {
        let m = view_projection.transpose();
        let (x, y, z, w) = (m.x_axis, m.y_axis, m.z_axis, m.w_axis);
        Frustum([w + x, w - x, w + y, w - y, w + z, w - z].map(|p| p / p.truncate().length().max(1e-20)))
    }

    pub fn sees(&self, center: Vec3, radius: f32) -> bool {
        self.0.iter().all(|p| p.truncate().dot(center) + p.w >= -radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::camera::Camera;

    #[test]
    fn rays() {
        let r = Ray { origin: Vec3::new(1.0, 1.0, 10.0), dir: Vec3::NEG_Z };
        let (a, b, c) = (Vec3::ZERO, Vec3::X * 4.0, Vec3::Y * 4.0);
        assert_eq!(r.triangle([a, b, c], false), Some(10.0));
        assert_eq!(r.triangle([a, c, b], true), Some(10.0), "the back side");
        assert_eq!(r.triangle([a, c, b], false), None);
        assert_eq!(r.triangle([a + Vec3::X * 2.0, b, c + Vec3::X * 2.0], true), None);
        assert_eq!(r.aabb(Vec3::ZERO, Vec3::splat(2.0)), Some(8.0));
        assert_eq!(r.aabb(Vec3::ZERO, Vec3::splat(20.0)), Some(0.0), "from the inside");
        assert_eq!(r.aabb(Vec3::splat(2.0), Vec3::splat(3.0)), None);
        assert_eq!(r.plane(Vec3::ZERO, Vec3::Z), Some(10.0));
        assert_eq!(r.plane(Vec3::Z * 20.0, Vec3::Z), None, "behind");
        // The line along X at height 3 passes the ray at x = 1.
        assert!((r.along(Vec3::new(-2.0, 5.0, 3.0), Vec3::X).unwrap() - 3.0).abs() < 1e-5);
        assert_eq!(r.along(Vec3::ZERO, Vec3::Z), None);
        // A moved, doubled box.
        let world = Mat4::from_translation(Vec3::new(1.0, 1.0, -5.0)) * Mat4::from_scale(Vec3::splat(2.0));
        assert_eq!(r.placed_box(&world, Vec3::splat(-1.0), Vec3::splat(1.0)), Some(13.0));
    }

    #[test]
    fn camera_ray_and_frustum() {
        for ortho in [false, true] {
            let c = Camera { target: Vec3::new(100.0, 200.0, 300.0), ortho, ..Default::default() };
            let vp = c.projection(1.5, 1000.0) * c.view();
            let r = c.ray(0.0, 0.0, 1.5);
            let t = r.along(c.target, c.up()).unwrap();
            assert!(t.abs() < 0.1, "the middle of the picture looks at the target: {t}");
            // The ray through a point of the picture is seen at that point.
            let p = vp.project_point3(c.ray(0.5, -0.8, 1.5).at(400.0 + if ortho { 50_000.0 } else { 0.0 }));
            assert!((p.x - 0.5).abs() < 1e-2 && (p.y + 0.8).abs() < 1e-2, "{p}");
            let f = Frustum::new(&vp);
            assert!(f.sees(c.target, 1.0));
            assert!(!f.sees(c.target + c.right() * 2000.0, 100.0));
            assert!(f.sees(c.target + c.right() * 2000.0, 3000.0));
        }
    }
}
