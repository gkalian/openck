//! The map of the Heightmap Editor (docs/ck/heightmap.md): a square of cells of one world as one grid of heights, with
//! brushes, noise and erosion. It knows nothing of records: [`HeightMap::changes`] tells what to write.
//!
//! Heights are in game units. A point is `(column, row)` from the south-western corner; the points on the edge of a cell
//! belong to both cells.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::format::{HEIGHT_STEP, Heights, SIDE};
use super::terrain::MAX_DELTA;

/// Points from cell to cell.
const STEP: usize = SIDE - 1;
/// The side of the CK's map, in cells.
pub const MAP_CELLS: usize = 64;
/// A cell that is not there is made if a point inside it has moved by more than this many map units.
const NEW_CELL: f32 = 3.0;
/// Game units in a unit of the CK's 16-bit map. ⚠ From the CK code, not seen in its files.
pub const MAP_UNIT: f32 = 2.0;
/// iHeightMapEditorShift: the map's value of height 0.
pub const MAP_SHIFT: i32 = 0x1000;
/// The side of one RAW picture.
pub const RAW_SIDE: usize = 1024;

/// Points from the first corner to the last one, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub from: [usize; 2],
    pub to: [usize; 2],
}

impl Area {
    pub fn size(&self) -> [usize; 2] {
        [0, 1].map(|a| self.to[a] - self.from[a] + 1)
    }

    pub fn join(self, o: Area) -> Area {
        Area { from: [0, 1].map(|a| self.from[a].min(o.from[a])), to: [0, 1].map(|a| self.to[a].max(o.to[a])) }
    }
}

/// What a brush does with the points under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MapOp {
    /// By this many units at the centre.
    Raise(f32),
    /// To the height, this much of the way (0..1).
    Level(f32, f32),
    /// To the mean of the four neighbours, this much of the way.
    Smooth(f32),
    /// To the mean of all the square under the brush, this much of the way.
    Smudge(f32),
    /// The noise added, times the factor.
    Noise(Noise, f32),
}

/// The circle of a brush, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    pub center: [f32; 2],
    pub radius: f32,
    /// How fast the strength falls off from the centre, 0..1; with 0 it does not.
    pub falloff: f32,
}

/// A chosen part of the map.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Two opposite corners, both included.
    Rect([[usize; 2]; 2]),
    /// The line of a lasso, closed; what it goes round an even number of times is outside.
    Lasso(Vec<[f32; 2]>),
}

/// Heights copied from a map; `None` where nothing was chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub size: [usize; 2],
    pub z: Vec<Option<f32>>,
}

impl Dab {
    pub fn weight(&self, c: usize, r: usize) -> f32 {
        self.at((c as f32 - self.center[0]).hypot(r as f32 - self.center[1]) / self.radius)
    }

    /// The strength at a part of the radius from the centre, as the CK has it.
    pub fn at(&self, d: f32) -> f32 {
        if d >= 1.0 {
            return 0.0;
        }
        let (f, p) = (1.0 - d.max(0.0), (self.falloff * 6.0).max(1.0));
        p * f.powf(p - 1.0) - (p - 1.0) * f.powf(p)
    }
}

/// How the noise is laid on what is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseMode {
    /// The heights are replaced: the base with the noise round it.
    Replace,
    /// Only up.
    Add,
    /// Only down.
    Subtract,
}

/// Perlin's noise in octaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    /// Waves on the side of a map of 64 cells.
    pub frequency: f32,
    pub amplitude: f32,
    /// The height the noise goes round when it replaces.
    pub base: f32,
    /// How much an octave has of the one before, 0..1.
    pub persistence: f32,
    pub octaves: u32,
    pub seed: u32,
    pub mode: NoiseMode,
}

/// The table of one seed.
struct Perlin {
    order: [u8; 512],
    slopes: [[f32; 2]; 256],
}

impl Perlin {
    fn new(seed: u32) -> Perlin {
        // SplitMix64: the CK's table comes from rand(), and its pictures are not repeated anyway.
        let mut state = u64::from(seed);
        let mut next = move || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let z = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let mut order: [u8; 512] = std::array::from_fn(|i| i as u8);
        for i in (1..256).rev() {
            order.swap(i, (next() % (i as u64 + 1)) as usize);
        }
        order.copy_within(0..256, 256);
        let slopes = std::array::from_fn(|_| {
            let a = (next() >> 40) as f32 / (1u32 << 24) as f32 * std::f32::consts::TAU;
            [a.cos(), a.sin()]
        });
        Perlin { order, slopes }
    }

    /// −1..1.
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (ix, iy) = (x0 as i32 as u8 as usize, y0 as i32 as u8 as usize);
        let dot = |dx: usize, dy: usize| {
            let s = self.slopes[self.order[self.order[(ix + dx) & 255] as usize + ((iy + dy) & 255)] as usize];
            s[0] * (fx - dx as f32) + s[1] * (fy - dy as f32)
        };
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let v = mix(mix(dot(0, 0), dot(1, 0), ease(fx)), mix(dot(0, 1), dot(1, 1), ease(fx)), ease(fy));
        // The largest of the noise with unit slopes is √½.
        (v * std::f32::consts::SQRT_2).clamp(-1.0, 1.0)
    }
}

impl Noise {
    /// What the noise adds at a point of the world, without the base.
    fn sum(&self, p: &Perlin, x: f32, y: f32) -> f32 {
        let (mut amplitude, mut frequency, mut out) = (self.amplitude, self.frequency, 0.0);
        for _ in 0..self.octaves.clamp(1, 16) {
            // As in the CK, the first octave has already lost its part.
            amplitude *= self.persistence;
            let n = p.at(x * frequency, y * frequency);
            out += amplitude
                * match self.mode {
                    NoiseMode::Replace => n,
                    NoiseMode::Add => (n + 1.0) * 0.5,
                    NoiseMode::Subtract => (n - 1.0) * 0.5,
                };
            frequency *= 2.0;
        }
        out
    }
}

/// Water erosion with the settings of the CK's dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Erosion {
    pub iterations: u32,
    /// 1–100.
    pub rate: f32,
    /// 1–100.
    pub sediment: f32,
    /// 0–100.
    pub smoothing: f32,
}

/// The eight neighbours.
const AROUND: [(isize, isize); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
/// No way down.
const PIT: u8 = 8;

impl Erosion {
    /// Erode a piece of the map in place; its outer points stay. `false` if it was stopped, with what has been done by
    /// then. `done` counts the iterations.
    ///
    /// The water of every point runs to its lowest neighbour; what it carries grows with the slope and with the ground
    /// it has gathered from, and what comes from above settles.
    pub fn run(&self, size: [usize; 2], z: &mut [f32], stop: &AtomicBool, done: &AtomicU32) -> bool {
        let [w, h] = size;
        assert_eq!(z.len(), w * h);
        if w < 3 || h < 3 {
            return true;
        }
        // The CK counts in parts of its 16-bit range.
        let whole = 65535.0 * MAP_UNIT;
        let past = self.rate - 50.0;
        let rate = 3e-4 * if past > 0.0 { 1.0 + past / 5.0 } else { 1.0 / (1.0 - past / 5.0) };
        let carry = self.sediment * 0.032;
        let smooth = (self.smoothing / 100.0).clamp(0.0, 1.0) * 0.1;
        let inner = |i: usize| (1..w - 1).contains(&(i % w)) && (1..h - 1).contains(&(i / w));
        let near = |i: usize, k: u8| {
            let (dx, dy) = AROUND[k as usize];
            i.wrapping_add_signed(dy * w as isize + dx)
        };
        let mut down = vec![PIT; w * h];
        let mut ground = vec![1.0f32; w * h];
        let mut flux = vec![0.0f32; w * h];
        let mut come = vec![0.0f32; w * h];
        for n in 0..self.iterations {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            for i in (0..w * h).filter(|i| inner(*i)) {
                let low = (0..8u8).min_by(|a, b| z[near(i, *a)].total_cmp(&z[near(i, *b)])).unwrap();
                down[i] = if z[near(i, low)] < z[i] { low } else { PIT };
            }
            // The ground is gathered anew every third time, as in the CK: it changes little.
            if n % 3 == 0 {
                let mut above = vec![0u8; w * h];
                for i in (0..w * h).filter(|i| down[*i] != PIT) {
                    above[near(i, down[i])] += 1;
                }
                ground.fill(1.0);
                let mut ready: Vec<usize> = (0..w * h).filter(|i| above[*i] == 0).collect();
                while let Some(i) = ready.pop() {
                    if down[i] == PIT {
                        continue;
                    }
                    let to = near(i, down[i]);
                    ground[to] += ground[i];
                    above[to] -= 1;
                    if above[to] == 0 {
                        ready.push(to);
                    }
                }
            }
            come.fill(0.0);
            for i in 0..w * h {
                flux[i] = 0.0;
                if down[i] != PIT {
                    let to = near(i, down[i]);
                    let slope = (z[i] - z[to]) / whole * 1000.0;
                    flux[i] = slope * slope.atan().powf(1.4) * ground[i].powf(0.8);
                    come[to] += flux[i];
                }
            }
            for i in (0..w * h).filter(|i| inner(*i)) {
                if down[i] == PIT {
                    // A pit fills to its lowest edge.
                    z[i] = (0..8).map(|k| z[near(i, k)]).fold(f32::INFINITY, f32::min).max(z[i]);
                } else {
                    let cut = rate * rate * (carry * flux[i] - come[i]) * ground[i];
                    z[i] -= cut.clamp(-0.03 * rate, rate) * whole;
                }
            }
            if smooth > 0.0 {
                // ⚠ The CK's own smoothing looks at the angles; this one is the mean of four.
                let old = &mut come;
                old.copy_from_slice(z);
                for i in (0..w * h).filter(|i| inner(*i)) {
                    let mean = (old[i - 1] + old[i + 1] + old[i - w] + old[i + w]) * 0.25;
                    z[i] += (mean - old[i]) * smooth;
                }
            }
            done.store(n + 1, Ordering::Relaxed);
        }
        true
    }
}

/// What has changed since the map was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    /// World points of the cells that are or will be there, with the new heights.
    pub points: Vec<(i32, i32, f32)>,
    /// Cells without a landscape that get one.
    pub cells: Vec<(i32, i32)>,
}

/// The heights of a square of cells.
#[derive(Clone)]
pub struct HeightMap {
    /// The south-western cell.
    pub corner: [i32; 2],
    cells: usize,
    /// Points on a side: the last ones are the edges of the last cells.
    side: usize,
    z: Vec<f32>,
    /// As they are in the plugins.
    saved: Vec<f32>,
    /// The cells that have a landscape.
    land: Vec<bool>,
    /// The points that may be changed, and the area they lie in; `None`: all.
    free: Option<(Area, Vec<bool>)>,
    /// Heights of the landscape beyond the edge next to points of the edge: VHGT keeps the difference.
    beyond: Vec<(usize, f32)>,
    /// The cells to the east of the map that have a landscape: their first columns are its last one.
    east: Vec<bool>,
}

/// To the step of the landscape; unlike `round`, a shift by whole steps does not change the way of a half.
fn step(z: f32) -> f32 {
    (z / HEIGHT_STEP + 0.5).floor() * HEIGHT_STEP
}

impl HeightMap {
    /// A map without a landscape, all of it at `z`.
    pub fn new(corner: [i32; 2], cells: usize, z: f32) -> HeightMap {
        let side = cells * STEP + 1;
        let z = vec![step(z); side * side];
        HeightMap { corner, cells, side, saved: z.clone(), z, land: vec![false; cells * cells], free: None, beyond: Vec::new(), east: vec![false; cells] }
    }

    /// The landscape of a cell of the world; one outside the map tells only how high its edge may be.
    pub fn put(&mut self, x: i32, y: i32, h: &Heights) {
        let (cx, cy) = (x - self.corner[0], y - self.corner[1]);
        let inside = |v: i32| (0..self.cells as i32).contains(&v);
        if !inside(cx) || !inside(cy) {
            self.put_beside(cx, cy, h);
            return;
        }
        let (cx, cy) = (cx as usize, cy as usize);
        self.land[cy * self.cells + cx] = true;
        for r in 0..SIDE {
            for c in 0..SIDE {
                let i = (cy * STEP + r) * self.side + cx * STEP + c;
                self.z[i] = h.z(r, c);
                self.saved[i] = self.z[i];
            }
        }
    }

    fn put_beside(&mut self, x: i32, y: i32, h: &Heights) {
        let n = self.cells as i32;
        if !(-1..=n).contains(&x) || !(-1..=n).contains(&y) {
            return;
        }
        // Along a row all the differences are kept, along a column only those of the first one.
        for r in 0..SIDE {
            for c in 0..SIDE {
                let (px, py) = (x * STEP as i32 + c as i32, y * STEP as i32 + r as i32);
                if !(0..self.side as i32).contains(&px) || !(0..self.side as i32).contains(&py) {
                    continue;
                }
                let i = py as usize * self.side + px as usize;
                let mut near = |r: usize, c: usize| self.beyond.push((i, h.z(r, c)));
                match (x == -1, x == n) {
                    (true, _) => near(r, c - 1),
                    (_, true) => near(r, c + 1),
                    _ => {}
                }
                if c == 0 && (y == -1 || y == n) {
                    near(if y == -1 { r - 1 } else { r + 1 }, c);
                }
            }
        }
        if x == n && (0..n).contains(&y) {
            self.east[y as usize] = true;
        }
    }

    /// Choose what may be changed, or all but it; `None` for everything.
    pub fn choose(&mut self, shape: Option<&Shape>, inverted: bool) {
        self.free = shape.map(|s| {
            let last = self.side - 1;
            let mut free = vec![false; self.z.len()];
            let mut found: Option<Area> = None;
            let mut row = |r: usize, from: usize, to: usize| {
                free[r * self.side + from..=r * self.side + to].fill(true);
                let a = Area { from: [from, r], to: [to, r] };
                found = Some(found.map_or(a, |f| f.join(a)));
            };
            match s {
                Shape::Rect([a, b]) => {
                    let [x, y] = [0, 1].map(|i| (a[i].min(b[i]).min(last), a[i].max(b[i]).min(last)));
                    (y.0..=y.1).for_each(|r| row(r, x.0, x.1));
                }
                Shape::Lasso(p) => {
                    let (low, high) = p.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
                    let mut cuts: Vec<f32> = Vec::new();
                    for r in low.max(0.0).ceil() as usize..=high.min(last as f32).max(0.0) as usize {
                        let y = r as f32;
                        cuts.clear();
                        for (i, a) in p.iter().enumerate() {
                            let b = p[(i + 1) % p.len()];
                            if (a[1] <= y) != (b[1] <= y) {
                                cuts.push(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
                            }
                        }
                        cuts.sort_by(f32::total_cmp);
                        for c in cuts.as_chunks::<2>().0 {
                            let (from, to) = (c[0].ceil().max(0.0), (c[1].ceil() - 1.0).min(last as f32));
                            if from <= to {
                                row(r, from as usize, to as usize);
                            }
                        }
                    }
                }
            }
            if inverted {
                free.iter_mut().for_each(|f| *f = !*f);
                found = Some(self.whole());
            }
            (found.unwrap_or(Area { from: [0; 2], to: [0; 2] }), free)
        });
    }

    /// Where the points that may be changed lie.
    pub fn chosen(&self) -> Area {
        self.free.as_ref().map_or(self.whole(), |f| f.0)
    }

    fn is_free(&self, i: usize) -> bool {
        self.free.as_ref().is_none_or(|f| f.1[i])
    }

    /// Copy what is chosen; nothing if there is no choice, as in the CK.
    pub fn take(&self) -> Option<Piece> {
        let (a, free) = self.free.as_ref()?;
        let z = (a.from[1]..=a.to[1]).flat_map(|r| (a.from[0]..=a.to[0]).map(move |c| r * self.side + c)).map(|i| free[i].then(|| self.z[i])).collect();
        Some(Piece { size: a.size(), z })
    }

    /// Put a copied piece with its middle at a point, over anything, chosen or not.
    pub fn lay(&mut self, at: [usize; 2], p: &Piece) -> Option<Area> {
        let mut out: Option<Area> = None;
        for (i, z) in p.z.iter().enumerate() {
            let c = (at[0] + i % p.size[0]).checked_sub(p.size[0].div_ceil(2));
            let r = (at[1] + i / p.size[0]).checked_sub(p.size[1].div_ceil(2));
            if let (Some(z), Some(c), Some(r)) = (z, c, r)
                && c < self.side
                && r < self.side
            {
                self.z[r * self.side + c] = *z;
                let a = Area { from: [c, r], to: [c, r] };
                out = Some(out.map_or(a, |o| o.join(a)));
            }
        }
        out
    }

    /// [`HeightMap::paste`] of the points that may be changed.
    pub fn paste_free(&mut self, a: Area, z: &[f32], keep: (f32, f32)) {
        let [w, _] = a.size();
        for (i, new) in z.iter().enumerate() {
            let at = (a.from[1] + i / w) * self.side + a.from[0] + i % w;
            if self.is_free(at) && self.z[at] >= keep.0 && self.z[at] <= keep.1 {
                self.z[at] = *new;
            }
        }
    }

    pub fn cells(&self) -> usize {
        self.cells
    }

    /// Points on a side.
    pub fn side(&self) -> usize {
        self.side
    }

    /// All the heights, the southern row first.
    pub fn heights(&self) -> &[f32] {
        &self.z
    }

    pub fn z(&self, c: usize, r: usize) -> f32 {
        self.z[r * self.side + c]
    }

    /// Whether the cell of the map (not of the world) has a landscape.
    pub fn has_land(&self, x: usize, y: usize) -> bool {
        self.land[y * self.cells + x]
    }

    pub fn whole(&self) -> Area {
        Area { from: [0; 2], to: [self.side - 1; 2] }
    }

    /// The points of the cells of the map from `a` to `b`, in any order.
    pub fn of_cells(&self, a: [usize; 2], b: [usize; 2]) -> Area {
        let last = self.cells - 1;
        Area {
            from: [0, 1].map(|i| a[i].min(b[i]).min(last) * STEP),
            to: [0, 1].map(|i| (a[i].max(b[i]).min(last) + 1) * STEP),
        }
    }

    pub fn is_changed(&self) -> bool {
        self.z != self.saved
    }

    pub fn copy(&self, a: Area) -> Vec<f32> {
        let [w, _] = a.size();
        (a.from[1]..=a.to[1]).flat_map(|r| &self.z[r * self.side + a.from[0]..][..w]).copied().collect()
    }

    pub fn paste(&mut self, a: Area, z: &[f32]) {
        let [w, _] = a.size();
        for (r, row) in (a.from[1]..=a.to[1]).zip(z.chunks_exact(w)) {
            self.z[r * self.side + a.from[0]..][..w].copy_from_slice(row);
        }
    }

    /// The smallest area with all the points where this map is not `old`.
    pub fn differs(&self, old: &[f32]) -> Option<Area> {
        let mut out: Option<Area> = None;
        for (r, (a, b)) in self.z.chunks_exact(self.side).zip(old.chunks_exact(self.side)).enumerate() {
            let Some(first) = a.iter().zip(b).position(|(a, b)| a != b) else { continue };
            let last = a.iter().zip(b).rposition(|(a, b)| a != b).unwrap();
            let row = Area { from: [first, r], to: [last, r] };
            out = Some(out.map_or(row, |o| o.join(row)));
        }
        out
    }

    /// One touch of a brush. `keep` are the heights that may be changed (the CK's Color Masking). Returns the points it
    /// could change.
    pub fn dab(&mut self, d: &Dab, op: MapOp, keep: (f32, f32)) -> Option<Area> {
        let last = (self.side - 1) as f32;
        let low = d.center.map(|v| (v - d.radius).ceil().max(0.0));
        let high = d.center.map(|v| (v + d.radius).floor().min(last));
        if low[0] > high[0] || low[1] > high[1] {
            return None;
        }
        let area = Area { from: low.map(|v| v as usize), to: high.map(|v| v as usize) };
        let table = match op {
            MapOp::Noise(n, _) => Some(Perlin::new(n.seed)),
            _ => None,
        };
        // Smoothing looks at the points as they were.
        let old = if matches!(op, MapOp::Smooth(_)) { self.z[area.from[1].saturating_sub(1) * self.side..].to_vec() } else { Vec::new() };
        let skipped = area.from[1].saturating_sub(1);
        let mean = if matches!(op, MapOp::Smudge(_)) {
            let all = self.copy(area);
            all.iter().map(|z| f64::from(*z)).sum::<f64>() / all.len() as f64
        } else {
            0.0
        };
        for r in area.from[1]..=area.to[1] {
            for c in area.from[0]..=area.to[0] {
                let w = d.weight(c, r);
                let i = r * self.side + c;
                let z = self.z[i];
                if w <= 0.0 || z < keep.0 || z > keep.1 || !self.is_free(i) {
                    continue;
                }
                self.z[i] = match op {
                    MapOp::Raise(by) => z + by * w,
                    MapOp::Level(to, k) => z + (to - z) * k.clamp(0.0, 1.0) * w,
                    MapOp::Smooth(k) => {
                        let (mut sum, mut n) = (0.0, 0.0);
                        for (x, y) in [(c.wrapping_sub(1), r), (c + 1, r), (c, r.wrapping_sub(1)), (c, r + 1)] {
                            if x < self.side && y < self.side {
                                sum += old[(y - skipped) * self.side + x];
                                n += 1.0;
                            }
                        }
                        z + (sum / n - z) * k.clamp(0.0, 1.0) * w
                    }
                    MapOp::Smudge(k) => z + (mean as f32 - z) * k.clamp(0.0, 1.0) * w,
                    MapOp::Noise(n, k) => {
                        let [x, y] = self.noise_at(c, r);
                        z + n.sum(table.as_ref().unwrap(), x, y) * k * w
                    }
                };
            }
        }
        Some(area)
    }

    /// The place of a point in the noise: by the world and not by the map, so that two maps go on one another.
    fn noise_at(&self, c: usize, r: usize) -> [f32; 2] {
        let side = (MAP_CELLS * STEP) as f32;
        [(self.corner[0] * STEP as i32 + c as i32) as f32 / side, (self.corner[1] * STEP as i32 + r as i32) as f32 / side]
    }

    /// Fill an area with noise.
    pub fn generate(&mut self, a: Area, n: &Noise, keep: (f32, f32)) {
        let table = Perlin::new(n.seed);
        for r in a.from[1]..=a.to[1] {
            for c in a.from[0]..=a.to[0] {
                let z = self.z[r * self.side + c];
                if z < keep.0 || z > keep.1 || !self.is_free(r * self.side + c) {
                    continue;
                }
                let [x, y] = self.noise_at(c, r);
                let from = if n.mode == NoiseMode::Replace { n.base } else { z };
                self.z[r * self.side + c] = from + n.sum(&table, x, y);
            }
        }
    }

    /// The cells that a landscape is to be made in: a point strictly inside has moved.
    fn new_cells(&self) -> Vec<bool> {
        let mut out = vec![false; self.land.len()];
        for (n, new) in out.iter_mut().enumerate().filter(|(n, _)| !self.land[*n]) {
            let (cx, cy) = (n % self.cells, n / self.cells);
            *new = (1..STEP).any(|r| {
                let at = (cy * STEP + r) * self.side + cx * STEP;
                (at + 1..at + STEP).any(|i| (self.z[i] - self.saved[i]).abs() > NEW_CELL * MAP_UNIT)
            });
        }
        out
    }

    /// Round the heights to the step of the landscape and make no step between neighbours larger than VHGT can hold: a
    /// cliff becomes a slope, half of it above and half below. Returns how many points that has moved.
    pub fn settle(&mut self) -> usize {
        for (z, saved) in self.z.iter_mut().zip(&self.saved).filter(|(z, s)| z != s) {
            *z = step(*z);
            // Less than a step is no change.
            if (*z - saved).abs() < HEIGHT_STEP * 0.5 {
                *z = *saved;
            }
        }
        let most = MAX_DELTA as f32 * HEIGHT_STEP;
        let new = self.new_cells();
        let live = |x: usize, y: usize| x < self.cells && y < self.cells && (self.land[y * self.cells + x] || new[y * self.cells + x]);
        // VHGT keeps the differences along the rows, and along the first column of a cell.
        let mut across = Vec::new();
        let mut along = Vec::new();
        for r in 0..self.side {
            for x in 0..self.cells {
                if live(x, r / STEP) || (r % STEP == 0 && r > 0 && live(x, r / STEP - 1)) {
                    across.push((r * self.side + x * STEP, 1));
                }
            }
        }
        for x in 0..self.cells {
            for y in 0..self.cells {
                if live(x, y) {
                    along.push((y * STEP * self.side + x * STEP, self.side));
                }
            }
        }
        for y in (0..self.cells).filter(|y| self.east[*y]) {
            along.push((y * STEP * self.side + self.side - 1, self.side));
        }
        // Lower what is too far above a neighbour in `low`, raise what is too far below one in `high`.
        let spread = |low: &mut [f32], high: &mut [f32]| {
            loop {
                let mut moved = false;
                let mut link = |a: usize, b: usize| {
                    if low[b] > low[a] + most {
                        low[b] = low[a] + most;
                        moved = true;
                    }
                    if high[b] < high[a] - most {
                        high[b] = high[a] - most;
                        moved = true;
                    }
                };
                for run in [&across, &along] {
                    for &(at, by) in run {
                        (0..STEP).for_each(|k| link(at + k * by, at + (k + 1) * by));
                    }
                    for &(at, by) in run.iter().rev() {
                        (0..STEP).rev().for_each(|k| link(at + (k + 1) * by, at + k * by));
                    }
                }
                if !moved {
                    break;
                }
            }
        };
        let (mut low, mut high) = (self.z.clone(), self.z.clone());
        spread(&mut low, &mut high);
        // What is beyond the edge does not move: the heights are kept between the slopes that go up and down from it.
        let limits = (!self.beyond.is_empty()).then(|| {
            let (mut top, mut bottom) = (vec![f32::INFINITY; self.z.len()], vec![f32::NEG_INFINITY; self.z.len()]);
            for &(i, z) in &self.beyond {
                top[i] = top[i].min(z + most);
                bottom[i] = bottom[i].max(z - most);
            }
            spread(&mut top, &mut bottom);
            (bottom, top)
        });
        let mut count = 0;
        for (i, z) in self.z.iter_mut().enumerate() {
            let mut to = if low[i] != high[i] { step((low[i] + high[i]) * 0.5) } else { *z };
            if let Some((bottom, top)) = &limits {
                to = to.min(top[i]).max(bottom[i]);
            }
            count += usize::from(to != *z);
            *z = to;
        }
        count
    }

    /// What to write; [`HeightMap::settle`] goes first.
    pub fn changes(&self) -> Changes {
        let new = self.new_cells();
        let live = |x: usize, y: usize| x < self.cells && y < self.cells && (self.land[y * self.cells + x] || new[y * self.cells + x]);
        let mut out = Changes::default();
        for (n, _) in new.iter().enumerate().filter(|(_, new)| **new) {
            out.cells.push((self.corner[0] + (n % self.cells) as i32, self.corner[1] + (n / self.cells) as i32));
        }
        for r in 0..self.side {
            for c in 0..self.side {
                let (x, y) = (c / STEP, r / STEP);
                let west = c % STEP == 0 && x > 0;
                let south = r % STEP == 0 && y > 0;
                let i = r * self.side + c;
                let moved = self.z[i] != self.saved[i];
                // All the points of a new cell: its landscape may begin at another height.
                let fresh = |x: usize, y: usize| x < self.cells && y < self.cells && new[y * self.cells + x];
                let any = |f: &dyn Fn(usize, usize) -> bool| f(x, y) || (west && f(x - 1, y)) || (south && f(x, y - 1)) || (west && south && f(x - 1, y - 1));
                if (moved && any(&live)) || any(&fresh) {
                    out.points.push((self.corner[0] * STEP as i32 + c as i32, self.corner[1] * STEP as i32 + r as i32, self.z[i]));
                }
            }
        }
        out
    }

    /// The changes are in the plugin.
    pub fn mark_saved(&mut self) {
        let new = self.new_cells();
        self.land.iter_mut().zip(new).for_each(|(land, new)| *land |= new);
        self.saved.clone_from(&self.z);
    }

    /// Back to what is in the plugins.
    pub fn reload(&mut self) {
        self.z.clone_from(&self.saved);
    }

    /// A quarter as the CK's RAW: 1024 × 1024 of 16 bits, the northern row first. Quarters go as one reads: 1 is the
    /// north-western, 2 the north-eastern, 3 the south-western, 4 the south-eastern (by the CK's code).
    /// `None` if the map is not of 64 cells.
    pub fn to_raw(&self, quarter: usize, shift: i32) -> Option<Vec<u8>> {
        let [c0, r0] = self.quarter(quarter)?;
        let mut out = Vec::with_capacity(RAW_SIDE * RAW_SIDE * 2);
        for r in (r0..r0 + RAW_SIDE).rev() {
            for c in c0..c0 + RAW_SIDE {
                out.extend(((self.z(c, r) / MAP_UNIT).round() as i32 + shift).clamp(0, 0xFFFF).to_le_bytes()[..2].iter());
            }
        }
        Some(out)
    }

    /// Take a quarter from a RAW; `false` if the size is not right. The last edge of the map, which RAW does not have,
    /// goes on as the points before it.
    pub fn from_raw(&mut self, quarter: usize, raw: &[u8], shift: i32) -> bool {
        let Some([c0, r0]) = self.quarter(quarter).filter(|_| raw.len() == RAW_SIDE * RAW_SIDE * 2) else { return false };
        for (i, v) in raw.as_chunks::<2>().0.iter().enumerate() {
            let (r, c) = (r0 + RAW_SIDE - 1 - i / RAW_SIDE, c0 + i % RAW_SIDE);
            self.z[r * self.side + c] = (i32::from(u16::from_le_bytes(*v)) - shift) as f32 * MAP_UNIT;
        }
        let last = self.side - 1;
        for i in 0..last {
            self.z[i * self.side + last] = self.z[i * self.side + last - 1];
            self.z[last * self.side + i] = self.z[(last - 1) * self.side + i];
        }
        self.z[last * self.side + last] = self.z[(last - 1) * self.side + last - 1];
        true
    }

    fn quarter(&self, quarter: usize) -> Option<[usize; 2]> {
        if self.cells != MAP_CELLS {
            return None;
        }
        Some(match quarter {
            1 => [0, RAW_SIDE],
            2 => [RAW_SIDE, RAW_SIDE],
            3 => [0, 0],
            4 => [RAW_SIDE, 0],
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: (f32, f32) = (f32::NEG_INFINITY, f32::INFINITY);

    /// Two by two cells; three have a landscape at 80, the north-eastern one has none.
    fn map() -> HeightMap {
        let mut m = HeightMap::new([-1, -1], 2, -2048.0);
        for (x, y) in [(-1, -1), (0, -1), (-1, 0), (5, 5)] {
            m.put(x, y, &Heights::flat(80.0));
        }
        m
    }

    #[test]
    fn brushes_and_changes() {
        let mut m = map();
        assert_eq!((m.side(), m.z(0, 0), m.z(64, 64), m.z(32, 32)), (65, 80.0, -2048.0, 80.0));
        assert!(!m.is_changed() && m.changes() == Changes::default());
        let old = m.heights().to_vec();
        let d = Dab { center: [10.0, 10.0], radius: 3.0, falloff: 1.0 };
        assert_eq!(m.dab(&d, MapOp::Raise(160.0), ALL), Some(Area { from: [7, 7], to: [13, 13] }));
        assert_eq!(m.differs(&old), Some(Area { from: [8, 8], to: [12, 12] }));
        assert_eq!(m.settle(), 0);
        let c = m.changes();
        // Points of the world: the corner cell is (−1, −1).
        assert!(c.points.contains(&(-22, -22, 240.0)) && c.cells.is_empty());
        m.dab(&d, MapOp::Level(80.0, 1.0), ALL);
        m.paste(m.whole(), &old);
        assert!(!m.is_changed());
        // Masked heights stay.
        m.dab(&d, MapOp::Raise(8.0), (100.0, 200.0));
        assert!(!m.is_changed());
        // The mean of a spike.
        m.dab(&Dab { radius: 0.5, ..d }, MapOp::Raise(90.0), ALL);
        m.dab(&Dab { radius: 0.5, ..d }, MapOp::Smooth(1.0), ALL);
        assert!((m.z(10, 10) - 80.0).abs() < 1e-3);
        m.reload();
        assert!(!m.is_changed());
        assert_eq!(m.dab(&Dab { center: [500.0, 0.0], ..d }, MapOp::Raise(8.0), ALL), None);
    }

    /// The strength of a brush: whole in the middle, none at the edge, and the falloff takes it from between.
    #[test]
    fn strength() {
        let d = |falloff| Dab { center: [0.0; 2], radius: 10.0, falloff };
        for f in [0.0, 0.2, 0.5, 1.0] {
            assert_eq!((d(f).at(0.0), d(f).at(1.0)), (1.0, 0.0));
        }
        assert_eq!(d(0.0).at(0.9), 1.0);
        // 3·½² − 2·½³ and 6·½⁵ − 5·½⁶.
        assert!((d(0.5).at(0.5) - 0.5).abs() < 1e-6 && (d(1.0).at(0.5) - 0.109_375).abs() < 1e-6);
    }

    #[test]
    fn choice_copy_and_smudge() {
        let mut m = HeightMap::new([0, 0], 2, 0.0);
        m.choose(Some(&Shape::Rect([[20, 10], [10, 12]])), false);
        assert_eq!(m.chosen(), Area { from: [10, 10], to: [20, 12] });
        let d = Dab { center: [10.0, 11.0], radius: 4.0, falloff: 0.0 };
        m.dab(&d, MapOp::Raise(80.0), ALL);
        assert_eq!([(9, 11), (10, 11), (10, 9), (13, 11), (14, 11)].map(|(c, r)| m.z(c, r)), [0.0, 80.0, 0.0, 80.0, 0.0]);
        let p = m.take().unwrap();
        assert_eq!((p.size, p.z.len(), p.z[0], p.z[10]), ([11, 3], 33, Some(80.0), Some(0.0)));
        // The middle of a piece of 11 × 3 is its sixth column and its second row.
        assert_eq!(m.lay([46, 42], &p), Some(Area { from: [40, 40], to: [50, 42] }));
        assert_eq!((m.z(40, 40), m.z(43, 42), m.z(44, 41)), (80.0, 80.0, 0.0));
        assert_eq!(m.lay([1, 64], &p), Some(Area { from: [0, 62], to: [5, 64] }));
        m.reload();
        // A triangle: what is out of it is not taken; the inverted choice is the rest.
        let three = Shape::Lasso(vec![[10.0, 10.0], [20.5, 10.0], [10.0, 20.5]]);
        m.choose(Some(&three), false);
        m.paste_free(m.whole(), &vec![8.0; 65 * 65], ALL);
        assert_eq!([(10, 10), (20, 10), (15, 15), (16, 16), (9, 10)].map(|(c, r)| m.z(c, r)), [8.0, 8.0, 8.0, 0.0, 0.0]);
        let p = m.take().unwrap();
        assert_eq!((p.z[0], p.z.last().copied()), (Some(8.0), Some(None)));
        m.reload();
        m.choose(Some(&three), true);
        m.paste_free(m.whole(), &vec![8.0; 65 * 65], ALL);
        assert_eq!((m.z(15, 15), m.z(16, 16), m.chosen()), (0.0, 8.0, m.whole()));
        m.reload();
        m.choose(None, false);
        assert!(m.take().is_none());
        // A spike under a smudge goes down and its surroundings go up.
        m.dab(&Dab { center: [30.0, 30.0], radius: 0.5, falloff: 0.0 }, MapOp::Raise(490.0), ALL);
        m.dab(&Dab { center: [30.0, 30.0], radius: 3.0, falloff: 0.0 }, MapOp::Smudge(1.0), ALL);
        assert!((m.z(30, 30) - 10.0).abs() < 1e-3 && (m.z(31, 30) - 10.0).abs() < 1e-3);
    }

    /// The landscape beyond the edge stays, and the edge is never too far from it.
    #[test]
    fn cliffs_at_the_edge() {
        for (x, y, edge) in [(1, 0, [32, 16]), (-1, 0, [0, 16]), (0, 1, [0, 32]), (0, -1, [0, 0]), (1, 1, [32, 32]), (1, -1, [32, 0]), (-1, 1, [0, 32]), (-1, -1, [0, 0])] {
            let mut m = HeightMap::new([0, 0], 1, 0.0);
            m.put(0, 0, &Heights::flat(0.0));
            m.put(x, y, &Heights::flat(0.0));
            m.dab(&Dab { center: [16.0; 2], radius: 60.0, falloff: 0.0 }, MapOp::Raise(8000.0), ALL);
            assert!(m.settle() > 0);
            assert_eq!(m.z(edge[0], edge[1]), 1016.0, "{x} {y}");
            assert_eq!(m.z(16, 16), 8000.0);
        }
        let mut m = HeightMap::new([0, 0], 1, 0.0);
        m.put(0, 0, &Heights::flat(0.0));
        m.put(5, 5, &Heights::flat(0.0));
        assert!(m.beyond.is_empty());
    }

    #[test]
    fn new_cells_and_cliffs() {
        let mut m = map();
        // The edges of the empty cell are its neighbours': moving them does not make it.
        m.dab(&Dab { center: [32.0, 50.0], radius: 0.5, falloff: 0.0 }, MapOp::Raise(80.0), ALL);
        assert!(m.changes().cells.is_empty());
        m.reload();
        m.dab(&Dab { center: [50.0, 50.0], radius: 0.5, falloff: 0.0 }, MapOp::Raise(80.0), ALL);
        assert!(m.settle() > 0, "from 80 at the edge to −2048 is more than two steps");
        let c = m.changes();
        assert_eq!(c.cells, [(0, 0)]);
        assert!(c.points.len() >= 33 * 33);
        // Everything fits in VHGT now.
        for r in 0..65 {
            for x in 0..64 {
                assert!((m.z(x, r) - m.z(x + 1, r)).abs() <= 1016.0, "{x} {r}");
                assert_eq!(m.z(x, r) % 8.0, 0.0);
            }
        }
        for r in 0..64 {
            assert!([0, 32].iter().all(|&c| (m.z(c, r) - m.z(c, r + 1)).abs() <= 1016.0));
        }
        m.mark_saved();
        assert!(!m.is_changed() && m.has_land(1, 1) && m.changes() == Changes::default());
        // A spike that is too high: half of it.
        m.dab(&Dab { center: [10.0, 10.0], radius: 0.5, falloff: 0.0 }, MapOp::Raise(4000.0), ALL);
        m.settle();
        assert!(m.z(10, 10) < 2700.0 && m.z(10, 10) > 2000.0, "{}", m.z(10, 10));
    }

    #[test]
    fn noise() {
        let mut m = map();
        let n = Noise { frequency: 200.0, amplitude: 1000.0, base: 500.0, persistence: 0.5, octaves: 4, seed: 7, mode: NoiseMode::Replace };
        m.generate(m.whole(), &n, ALL);
        let z = m.heights();
        let (low, high) = z.iter().fold((f32::MAX, f32::MIN), |(l, h), z| (l.min(*z), h.max(*z)));
        assert!(low > -500.0 && low < 450.0 && high > 550.0 && high < 1500.0, "{low} {high}");
        let mut again = map();
        again.generate(again.whole(), &n, ALL);
        assert_eq!(again.heights(), z, "the same seed");
        let mut other = map();
        other.generate(other.whole(), &Noise { seed: 8, ..n }, ALL);
        assert_ne!(other.heights(), z);
        // Two maps go on one another.
        let mut east = HeightMap::new([0, -1], 2, 0.0);
        east.generate(east.whole(), &n, ALL);
        assert_eq!(east.z(0, 5), m.z(32, 5));
        let mut m = map();
        let south = m.of_cells([0, 0], [1, 0]);
        assert_eq!(south, Area { from: [0, 0], to: [64, 32] });
        m.generate(south, &Noise { mode: NoiseMode::Add, ..n }, ALL);
        assert!(m.copy(south).iter().all(|z| *z >= 80.0) && m.z(3, 40) == 80.0);
        m.reload();
        m.generate(south, &Noise { mode: NoiseMode::Subtract, ..n }, ALL);
        assert!(m.copy(south).iter().all(|z| *z <= 80.0));
    }

    #[test]
    fn erosion() {
        // A slope to the south with bumps.
        let mut m = HeightMap::new([0, 0], 2, 0.0);
        let n = Noise { frequency: 400.0, amplitude: 600.0, base: 0.0, persistence: 0.5, octaves: 3, seed: 1, mode: NoiseMode::Replace };
        m.generate(m.whole(), &n, ALL);
        let mut z: Vec<f32> = m.heights().iter().enumerate().map(|(i, z)| z + (i / 65) as f32 * 100.0).collect();
        let old = z.clone();
        let e = Erosion { iterations: 10, rate: 50.0, sediment: 50.0, smoothing: 0.0 };
        let done = AtomicU32::new(0);
        assert!(e.run([65, 65], &mut z, &AtomicBool::new(false), &done));
        assert_eq!(done.into_inner(), 10);
        assert!(z.iter().all(|z| z.is_finite()));
        assert_eq!(z[..65], old[..65], "the edge stays");
        let cut = old.iter().zip(&z).filter(|(a, b)| *b < &(**a - 1.0)).count();
        assert!(cut > 100, "{cut}");
        // At most the rate a step: 3e−4 of the range.
        assert!(old.iter().zip(&z).all(|(a, b)| a - b <= 10.0 * 3e-4 * 131_070.0 + 1.0));
        let mut z = old.clone();
        assert!(!e.run([65, 65], &mut z, &AtomicBool::new(true), &AtomicU32::new(0)));
        assert_eq!(z, old);
    }

    #[test]
    fn raw() {
        let mut m = HeightMap::new([-32, -32], 64, 0.0);
        m.dab(&Dab { center: [1030.0, 2047.0], radius: 0.5, falloff: 0.0 }, MapOp::Raise(640.0), ALL);
        let q = m.to_raw(2, MAP_SHIFT).unwrap();
        assert_eq!(q.len(), 2 * 1024 * 1024);
        assert_eq!(q[12..14], (0x1000u16 + 320).to_le_bytes(), "the first row is the north one");
        let mut other = HeightMap::new([-32, -32], 64, 0.0);
        assert!(other.from_raw(2, &q, MAP_SHIFT) && !other.from_raw(2, &q[2..], MAP_SHIFT));
        assert_eq!((other.z(1030, 2047), other.z(1030, 2048), other.z(6, 2047)), (640.0, 640.0, 0.0));
        assert!(map().to_raw(1, 0).is_none());
    }
}
