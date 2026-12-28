//! «Preview Terrain» of the Heightmap Editor: the chosen part of the map, or all of it, in three dimensions. The heights
//! are drawn by the painter from the farthest cell to the nearest one, which is right for a map of heights.

use eframe::egui::{self, Color32, Rect, Sense, Vec2, epaint};
use openck_session::heightmap::{Area, HeightMap};

/// The most cells on a side of the picture.
const CELLS: usize = 160;
/// Game units from point to point.
const POINT: f32 = 128.0;

pub struct Solid {
    pub open: bool,
    yaw: f32,
    pitch: f32,
    /// In parts of the side of the area.
    dist: f32,
    /// How many times higher than it is.
    tall: f32,
    /// Where the camera looks, in points of the map; `None`: the middle.
    pub focus: Option<[f32; 2]>,
    /// The points of the grid, in game units, and their colours; made again when the map changes.
    grid: Option<Grid>,
}

struct Grid {
    area: Area,
    /// Points on the sides.
    size: [usize; 2],
    at: Vec<[f32; 3]>,
    color: Vec<Color32>,
}

/// The camera: where it is, and its right, up and forward.
struct Eye {
    at: [f32; 3],
    axes: [[f32; 3]; 3],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Eye {
    /// Looks at a point from a distance; the pitch is down from the horizon.
    fn new(to: [f32; 3], yaw: f32, pitch: f32, dist: f32) -> Eye {
        let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
        let forward = [sy * cp, cy * cp, -sp];
        let axes = [[cy, -sy, 0.0], [sy * sp, cy * sp, cp], forward];
        Eye { at: std::array::from_fn(|i| to[i] - forward[i] * dist), axes }
    }

    /// The place on the screen in halves of its height from the middle, and the depth.
    fn see(&self, p: [f32; 3]) -> ([f32; 2], f32) {
        let d = std::array::from_fn(|i| p[i] - self.at[i]);
        let [x, y, z] = self.axes.map(|a| dot(a, d));
        // A view of 60°.
        let k = 1.732 / z.max(1e-3);
        ([x * k, y * k], z)
    }
}

/// The numbers up to `n` from the farthest from `eye` to the nearest one.
fn far_first(n: usize, eye: f32) -> impl Iterator<Item = usize> + Clone {
    let mid = (eye.max(0.0) as usize).min(n);
    (0..mid).chain((mid..n).rev())
}

impl Grid {
    fn new(map: &HeightMap, area: Area, color: impl Fn(f32) -> [f32; 3]) -> Grid {
        let step = area.size().map(|s| (s - 1).div_ceil(CELLS).max(1));
        let size = [0, 1].map(|i| (area.size()[i] - 1).div_ceil(step[i]).max(1) + 1);
        let last = map.side() - 1;
        let point = |i: usize, n: usize| (area.from[i] + n * step[i]).min(area.to[i]);
        let (mut at, mut colors) = (Vec::new(), Vec::new());
        for r in 0..size[1] {
            for c in 0..size[0] {
                let (x, y) = (point(0, c), point(1, r));
                let z = map.z(x, y);
                // The light is from the north-west, as on the map.
                let slope = |a: [usize; 2], b: [usize; 2]| (map.z(a[0], a[1]) - map.z(b[0], b[1])) / (POINT * 2.0);
                let e = slope([(x + 1).min(last), y], [x.saturating_sub(1), y]);
                let n = slope([x, (y + 1).min(last)], [x, y.saturating_sub(1)]);
                let light = (0.75 + (e - n) * 0.35 / (1.0 + e * e + n * n).sqrt()).clamp(0.25, 1.15);
                let [r, g, b] = color(z).map(|v| (v.max(24.0) * light).min(255.0) as u8);
                at.push([x as f32 * POINT, y as f32 * POINT, z]);
                colors.push(Color32::from_rgb(r, g, b));
            }
        }
        Grid { area, size, at, color: colors }
    }

    fn mesh(&self, eye: &Eye, tall: f32, rect: Rect) -> epaint::Mesh {
        let half = rect.height() * 0.5;
        let near = 16.0;
        let mut mesh = epaint::Mesh::default();
        let mut depth = Vec::with_capacity(self.at.len());
        for (p, color) in self.at.iter().zip(&self.color) {
            let (xy, z) = eye.see([p[0], p[1], p[2] * tall]);
            depth.push(z);
            mesh.colored_vertex(rect.center() + Vec2::new(xy[0], -xy[1]) * half, *color);
        }
        let [w, h] = self.size;
        // The cell the camera is over, by the lines of the grid.
        let over = |axis: usize| {
            let n = self.size[axis];
            let line = |i: usize| self.at[if axis == 0 { i } else { i * w }][axis];
            (0..n).take_while(|i| line(*i) <= eye.at[axis]).count().saturating_sub(1) as f32
        };
        let (columns, rows) = (far_first(w - 1, over(0)), far_first(h - 1, over(1)));
        for r in rows {
            for c in columns.clone() {
                let i = r * w + c;
                let q = [i, i + 1, i + w, i + w + 1];
                if q.iter().all(|i| depth[*i] > near) {
                    let [a, b, c, d] = q.map(|i| i as u32);
                    mesh.add_triangle(a, b, d);
                    mesh.add_triangle(a, d, c);
                }
            }
        }
        mesh
    }
}

impl Default for Solid {
    fn default() -> Solid {
        Solid { open: false, yaw: 0.5, pitch: 0.7, dist: 1.2, tall: 1.0, focus: None, grid: None }
    }
}

impl Solid {
    /// The map has changed.
    pub fn stale(&mut self) {
        self.grid = None;
    }

    /// The left button turns, the right one moves, the wheel comes nearer.
    pub fn show(&mut self, ui: &mut egui::Ui, map: &HeightMap, color: impl Fn(f32) -> [f32; 3], tall: &str) {
        ui.add(egui::Slider::new(&mut self.tall, 1.0..=8.0).fixed_decimals(1).text(tall));
        let (rect, resp) = ui.allocate_exact_size(ui.available_size().max(Vec2::splat(64.0)), Sense::click_and_drag());
        let area = map.chosen();
        if self.grid.as_ref().is_none_or(|g| g.area != area) {
            self.grid = Some(Grid::new(map, area, color));
        }
        let side = area.size().map(|s| s as f32).into_iter().fold(1.0, f32::max);
        let d = resp.drag_delta();
        if resp.dragged_by(egui::PointerButton::Primary) {
            self.yaw += d.x * 0.008;
            self.pitch = (self.pitch + d.y * 0.008).clamp(0.05, 1.55);
        }
        let mut focus = self.focus.unwrap_or([0, 1].map(|i| (area.from[i] + area.to[i]) as f32 * 0.5));
        if resp.dragged_by(egui::PointerButton::Secondary) {
            let k = self.dist * side / rect.height();
            let (s, c) = self.yaw.sin_cos();
            focus = [focus[0] - (d.x * c - d.y * s) * k, focus[1] + (d.x * s + d.y * c) * k];
            self.focus = Some(focus);
        }
        if resp.contains_pointer() {
            self.dist = (self.dist * (-ui.input(|i| i.smooth_scroll_delta.y) / 300.0).exp()).clamp(0.05, 4.0);
        }
        let point = focus.map(|v| v.round().clamp(0.0, map.side() as f32 - 1.0) as usize);
        let to = [focus[0] * POINT, focus[1] * POINT, map.z(point[0], point[1]) * self.tall];
        let eye = Eye::new(to, self.yaw, self.pitch, self.dist * side * POINT);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 0.0, Color32::from_rgb(40, 48, 60));
        painter.add(egui::Shape::mesh(self.grid.as_ref().unwrap().mesh(&eye, self.tall, rect)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera() {
        let e = Eye::new([0.0, 0.0, 0.0], 0.0, 0.5, 100.0);
        assert!(e.at[1] < 0.0 && e.at[2] > 0.0, "from the south and from above");
        let (xy, z) = e.see([0.0; 3]);
        assert!(xy[0].abs() + xy[1].abs() < 1e-4 && (z - 100.0).abs() < 1e-3);
        // The east is to the right, the north and what is high are up; what is to the north is farther.
        assert!(e.see([10.0, 0.0, 0.0]).0[0] > 0.0);
        assert!(e.see([0.0, 10.0, 0.0]).0[1] > 0.0 && e.see([0.0, 10.0, 0.0]).1 > z);
        assert!(e.see([0.0, 0.0, 10.0]).0[1] > 0.0);
        // To the east after a quarter of a turn.
        let e = Eye::new([0.0; 3], std::f32::consts::FRAC_PI_2, 0.5, 100.0);
        assert!(e.at[0] < 0.0 && e.see([0.0, 10.0, 0.0]).0[0] < 0.0);
        assert_eq!(far_first(5, 2.0).collect::<Vec<_>>(), [0, 1, 4, 3, 2]);
        assert_eq!(far_first(3, -1.0).collect::<Vec<_>>(), [2, 1, 0]);
        assert_eq!(far_first(3, 9.0).collect::<Vec<_>>(), [0, 1, 2]);
    }

    #[test]
    fn grid_of_a_map() {
        let map = HeightMap::new([0, 0], 8, 80.0);
        let g = Grid::new(&map, map.whole(), |_| [100.0; 3]);
        // 256 cells by two.
        assert_eq!((g.size, g.at.len()), ([129, 129], 129 * 129));
        assert_eq!(g.at.last(), Some(&[256.0 * POINT, 256.0 * POINT, 80.0]));
        assert_eq!(g.color[0], Color32::from_rgb(75, 75, 75));
        let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(100.0));
        let middle = [128.0 * POINT, 128.0 * POINT, 80.0];
        let m = g.mesh(&Eye::new(middle, 0.3, 0.8, 256.0 * POINT * 2.0), 1.0, rect);
        assert_eq!(m.indices.len(), 128 * 128 * 6);
        assert!(m.is_valid() && m.vertices.iter().all(|v| v.pos.x.is_finite()));
        // From within it, what is behind the camera is not drawn.
        let n = g.mesh(&Eye::new(middle, 0.3, 0.3, 256.0), 1.0, rect).indices.len();
        assert!(n > 0 && n < 128 * 128 * 6, "{n}");
        let small = Grid::new(&map, Area { from: [3, 3], to: [3, 4] }, |_| [0.0; 3]);
        assert_eq!(small.size, [2, 2]);
    }
}
