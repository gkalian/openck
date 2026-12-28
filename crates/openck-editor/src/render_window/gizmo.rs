//! The handles of the selection, painted by egui over the picture: arrows to move and scale along, rings to turn.

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, vec2};
use glam::{Mat4, Vec3};

/// The length of an arrow and the radius of a ring, points.
const SIZE: f32 = 86.0;
/// How far the head of an arrow goes beyond its line.
const HEAD: f32 = 11.0;
/// How far from a handle the pointer still takes it.
const REACH: f32 = 7.0;
const COLORS: [Color32; 3] = [Color32::from_rgb(230, 60, 60), Color32::from_rgb(70, 190, 70), Color32::from_rgb(70, 120, 240)];
const HOT: Color32 = Color32::from_rgb(255, 220, 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Move,
    Rotate,
    Scale,
}

/// From the scene to the screen.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub rect: Rect,
    pub view_projection: Mat4,
}

impl Screen {
    /// `None` behind the camera.
    pub fn project(&self, p: Vec3) -> Option<Pos2> {
        let c = self.view_projection * p.extend(1.0);
        (c.w > 1e-3).then(|| {
            let half = self.rect.size() * 0.5;
            self.rect.center() + vec2(c.x / c.w * half.x, -c.y / c.w * half.y)
        })
    }

    /// The point in the picture's own coordinates, −1..1 with Y up.
    pub fn unit(&self, p: Pos2) -> (f32, f32) {
        let d = (p - self.rect.center()) / (self.rect.size() * 0.5);
        (d.x, -d.y)
    }
}

pub fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let (d, w) = (b - a, p - a);
    let t = if d.length_sq() > 1e-6 { (w.dot(d) / d.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    (w - d * t).length()
}

/// The handles in their place.
pub struct Gizmo {
    lines: [Vec<Pos2>; 3],
    tool: Tool,
}

impl Gizmo {
    /// `unit` is how much of the scene one point covers at the pivot.
    pub fn new(tool: Tool, screen: &Screen, pivot: Vec3, axes: [Vec3; 3], unit: f32) -> Option<Gizmo> {
        screen.project(pivot)?;
        let r = SIZE * unit;
        let lines = std::array::from_fn(|i| {
            let points: Vec<Option<Pos2>> = if tool == Tool::Rotate {
                let (a, b) = (axes[(i + 1) % 3] * r, axes[(i + 2) % 3] * r);
                let turn = |k: usize| (k as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
                (0..=48).map(|k| screen.project(pivot + a * turn(k).1 + b * turn(k).0)).collect()
            } else {
                vec![screen.project(pivot), screen.project(pivot + axes[i] * r)]
            };
            points.into_iter().collect::<Option<Vec<_>>>().unwrap_or_default()
        });
        Some(Gizmo { lines, tool })
    }

    /// The axis whose handle is under the pointer.
    pub fn hit(&self, p: Pos2) -> Option<usize> {
        let head = if self.tool == Tool::Move { HEAD } else { 0.0 };
        let near = |l: &Vec<Pos2>| {
            let far = |w: &[Pos2]| segment_distance(p, w[0], w[1] + (w[1] - w[0]).normalized() * head);
            l.windows(2).map(far).fold(f32::INFINITY, f32::min)
        };
        // The common start of the arrows belongs to none of them.
        if self.tool != Tool::Rotate && self.lines.iter().filter_map(|l| l.first()).any(|c| c.distance(p) < REACH) {
            return None;
        }
        let best = (0..3).map(|i| (near(&self.lines[i]), i)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        (best.0 <= REACH).then_some(best.1)
    }

    pub fn paint(&self, painter: &Painter, hot: Option<usize>) {
        for (i, l) in self.lines.iter().enumerate() {
            let color = if hot == Some(i) { HOT } else { COLORS[i] };
            for w in l.windows(2) {
                painter.line_segment([w[0], w[1]], Stroke::new(2.5_f32, color));
            }
            let [a, b] = l[..] else { continue };
            match self.tool {
                Tool::Move if a.distance(b) > 4.0 => {
                    let d = (b - a).normalized() * HEAD;
                    let side = vec2(-d.y, d.x) * 0.45;
                    painter.add(eframe::egui::Shape::convex_polygon(vec![b + d, b + side, b - side], color, Stroke::NONE));
                }
                _ => {
                    painter.rect_filled(Rect::from_center_size(b, vec2(9.0, 9.0)), 0.0, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::camera::Camera;

    #[test]
    fn handles() {
        let rect = Rect::from_min_size(Pos2::new(100.0, 50.0), vec2(800.0, 600.0));
        let c = Camera { yaw: 0.0, pitch: 0.0, ..Default::default() };
        let screen = Screen { rect, view_projection: c.projection(800.0 / 600.0, 1000.0) * c.view() };
        let mid = rect.center();
        assert!((screen.project(Vec3::ZERO).unwrap() - mid).length() < 0.1);
        assert_eq!(screen.project(Vec3::Y * -1000.0), None, "behind");
        let unit = c.unit_at(Vec3::ZERO, rect.height());
        let g = Gizmo::new(Tool::Move, &screen, Vec3::ZERO, Vec3::AXES, unit).unwrap();
        // The camera looks north: X goes right, Z up, both at their full length.
        assert!((g.lines[0][1] - (mid + vec2(SIZE, 0.0))).length() < 0.5, "{:?}", g.lines[0]);
        assert_eq!((g.hit(mid + vec2(50.0, 3.0)), g.hit(mid + vec2(0.0, -50.0))), (Some(0), Some(2)));
        assert_eq!(g.hit(mid + vec2(SIZE + HEAD, 0.0)), Some(0), "the head of the arrow");
        assert_eq!((g.hit(mid), g.hit(mid + vec2(50.0, 40.0))), (None, None));
        // The ring round Y is a circle now.
        let g = Gizmo::new(Tool::Rotate, &screen, Vec3::ZERO, Vec3::AXES, unit).unwrap();
        assert_eq!(g.hit(mid + vec2(SIZE, SIZE) * std::f32::consts::FRAC_1_SQRT_2), Some(1));
        assert_eq!(screen.unit(rect.min), (-1.0, 1.0));
    }
}
