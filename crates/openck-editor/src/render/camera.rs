//! An orbit camera without OpenGL: it looks at a point from a distance. Game axes: X east, Y north, Z up.

use glam::camera::rh::{proj, view};
use glam::{Mat4, Vec3};

use super::pick::Ray;

const FOV: f32 = 60.0;
/// How close to straight up or down the camera may look, radians.
const PITCH_LIMIT: f32 = 1.55;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    /// Around Z; 0 looks north (+Y).
    pub yaw: f32,
    /// Negative looks down.
    pub pitch: f32,
    pub distance: f32,
    /// Without perspective; the target is seen at the same size.
    pub ortho: bool,
}

impl Default for Camera {
    fn default() -> Self {
        // From the front and a little above: models face +Y, so the camera looks south.
        Camera { target: Vec3::ZERO, yaw: std::f32::consts::PI + 0.45, pitch: -0.3, distance: 300.0, ortho: false }
    }
}

impl Camera {
    /// Straight before the model, as the CK puts the camera of its pictures.
    pub fn front() -> Camera {
        Camera { yaw: std::f32::consts::PI, pitch: 0.0, ..Camera::default() }
    }

    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(-sy * cp, cy * cp, sp)
    }

    pub fn right(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        Vec3::new(cy, sy, 0.0)
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward())
    }

    pub fn eye(&self) -> Vec3 {
        self.target - self.forward() * self.distance
    }

    pub fn view(&self) -> Mat4 {
        view::look_at_mat4(self.eye(), self.target, Vec3::Z)
    }

    /// The projection for a scene of radius `reach` around the target.
    pub fn projection(&self, aspect: f32, reach: f32) -> Mat4 {
        let far = (self.distance + reach) * 1.5 + 100.0;
        if self.ortho {
            let h = self.distance * (FOV.to_radians() * 0.5).tan();
            let w = h * aspect.max(0.01);
            return proj::opengl::orthographic(-w, w, -h, h, -far, far);
        }
        // The depth buffer is 32-bit float, still the near plane must not be needlessly close.
        let near = (self.distance * 0.02).clamp(0.05, 10.0);
        proj::opengl::perspective(FOV.to_radians(), aspect.max(0.01), near, far)
    }

    /// The ray through a point of the picture, −1..1 with Y up. Not from the inverse of the matrices: their depth range
    /// is too wide for `f32`.
    pub fn ray(&self, x: f32, y: f32, aspect: f32) -> Ray {
        let h = self.distance * (FOV.to_radians() * 0.5).tan();
        let p = self.target + self.right() * (x * h * aspect) + self.up() * (y * h);
        if self.ortho {
            return Ray { origin: p - self.forward() * (self.distance + 50_000.0), dir: self.forward() };
        }
        Ray { origin: self.eye(), dir: (p - self.eye()).normalize() }
    }

    /// Turn by a mouse move in points: the model follows the pointer.
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        const SPEED: f32 = 0.008;
        self.yaw = (self.yaw - dx * SPEED).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch - dy * SPEED).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Move the target so that the point under the pointer stays under it. `height` is the picture's, in points.
    pub fn pan(&mut self, dx: f32, dy: f32, height: f32) {
        let k = 2.0 * self.distance * (FOV.to_radians() * 0.5).tan() / height.max(1.0);
        self.target += (self.up() * dy - self.right() * dx) * k;
    }

    /// Turn round a point: it stays where it is in the picture. Round the eye the camera turns in its place.
    pub fn orbit(&mut self, pivot: Vec3, dx: f32, dy: f32) {
        let axes = |c: &Camera| [c.right(), c.up(), c.forward()];
        let from = self.target - pivot;
        let [r, u, f] = axes(self).map(|a| a.dot(from));
        self.rotate(dx, dy);
        let [right, up, forward] = axes(self);
        self.target = pivot + right * r + up * u + forward * f;
    }

    /// How much of the scene one point of a picture `height` points high covers at `p`.
    pub fn unit_at(&self, p: Vec3, height: f32) -> f32 {
        let depth = if self.ortho { self.distance } else { (p - self.eye()).dot(self.forward()).max(1.0) };
        2.0 * depth * (FOV.to_radians() * 0.5).tan() / height.max(1.0)
    }

    /// Positive steps come closer.
    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * 0.88f32.powf(steps)).clamp(0.5, 400_000.0);
    }

    /// Look at a sphere so that it fits the picture; the direction stays.
    pub fn focus(&mut self, center: Vec3, radius: f32) {
        self.target = center;
        self.distance = (radius.max(1.0) / (FOV.to_radians() * 0.5).sin() * 1.05).clamp(2.0, 400_000.0);
    }

    /// Come as near as the whole box is still in a picture of the aspect (width to height).
    pub fn fit(&mut self, lo: Vec3, hi: Vec3, aspect: f32) {
        self.target = (lo + hi) * 0.5;
        let half = (hi - lo) * 0.5;
        let t = (FOV.to_radians() * 0.5).tan();
        let (right, up, forward) = (self.right(), self.up(), self.forward());
        let far = (0..8)
            .map(|i| half * Vec3::new([-1.0, 1.0][i & 1], [-1.0, 1.0][i >> 1 & 1], [-1.0, 1.0][i >> 2]))
            .map(|p| (p.dot(right).abs() / aspect.max(0.05)).max(p.dot(up).abs()) / t - p.dot(forward))
            .fold(1.0, f32::max);
        self.distance = (far * 1.1).clamp(2.0, 400_000.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_screen(c: &Camera, p: Vec3) -> Vec3 {
        (c.projection(1.0, 1000.0) * c.view()).project_point3(p)
    }

    #[test]
    fn a_box_fits() {
        for (size, aspect) in [(Vec3::new(1.0, 60.0, 3.0), 0.4), (Vec3::new(40.0, 30.0, 120.0), 0.5), (Vec3::splat(10.0), 2.0)] {
            let mut c = Camera::default();
            let lo = Vec3::new(5.0, -7.0, 100.0);
            c.fit(lo, lo + size, aspect);
            let most = (0..8)
                .map(|i| lo + size * Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32))
                .map(|p| (c.projection(aspect, 1000.0) * c.view()).project_point3(p))
                .fold(0.0, |m: f32, p| m.max(p.x.abs()).max(p.y.abs()));
            assert!((0.7..1.0).contains(&most), "{most}");
        }
    }

    #[test]
    fn turning() {
        let mut c = Camera::default();
        let (eye, pivot) = (c.eye(), Vec3::new(40.0, -20.0, 10.0));
        c.orbit(eye, 30.0, 10.0);
        assert!((c.eye() - eye).length() < 1e-2);
        let before = on_screen(&c, pivot);
        c.orbit(pivot, 50.0, 20.0);
        assert!((on_screen(&c, pivot) - before).length() < 1e-3);
    }

    #[test]
    fn axes_and_focus() {
        let c = Camera { yaw: 0.0, pitch: 0.0, ..Default::default() };
        assert!((c.forward() - Vec3::Y).length() < 1e-6);
        assert!((c.right() - Vec3::X).length() < 1e-6);
        assert!((c.up() - Vec3::Z).length() < 1e-6);

        let mut c = Camera::default();
        c.focus(Vec3::new(10.0, -20.0, 30.0), 50.0);
        let p = on_screen(&c, c.target);
        assert!(p.x.abs() < 1e-4 && p.y.abs() < 1e-4 && (-1.0..1.0).contains(&p.z), "{p}");
        // The sphere's edges stay in the picture.
        for d in [c.right(), -c.right(), c.up(), -c.up()] {
            let p = on_screen(&c, c.target + d * 50.0);
            assert!(p.x.abs() < 1.0 && p.y.abs() < 1.0, "{p}");
        }
    }

    #[test]
    fn mouse() {
        let mut c = Camera::default();
        c.focus(Vec3::ZERO, 100.0);
        // Pan: the target point moves with the pointer (the picture is 400 points high; screen Y goes down).
        let mut d = c;
        d.pan(40.0, 20.0, 400.0);
        let p = on_screen(&d, Vec3::ZERO);
        assert!((p.x - 0.2).abs() < 1e-3 && (p.y + 0.1).abs() < 1e-3, "{p}");
        // Rotation: the near side of the model goes where the pointer goes.
        let near = -c.forward() * 50.0;
        let mut d = c;
        d.rotate(30.0, 0.0);
        assert!(on_screen(&d, near).x > 0.0);
        let mut d = c;
        d.rotate(0.0, 30.0);
        assert!(on_screen(&d, near).y < 0.0);
        d.rotate(0.0, -100_000.0);
        assert!(d.pitch <= PITCH_LIMIT && d.view().is_finite());
        let mut d = c;
        d.zoom(1.0);
        assert!(d.distance < c.distance);
        d.zoom(1e9);
        assert!(d.distance >= 0.5);
    }
}
