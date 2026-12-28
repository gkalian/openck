//! Where the grass of the landscape's textures grows (docs/formats/land.md#трава). The rule is the CK's: squares of two
//! points round every odd point of a quadrant, a grid of places in each, and a throw of the dice at every place.
//! The dice are ours, so single tufts stand elsewhere than in the game; how many and where they may stand is the same.

use super::format::QUAD_SIDE;

/// Points on a side of a cell, and the distance between them.
const SIDE: usize = 33;
const STEP: f32 = 128.0;
/// The square one throw of a grass covers.
const BLOCK: f32 = 2.0 * STEP;
/// iMinGrassSize and iMaxGrassTypesPerTexure of the game's defaults: the CK takes one type more than the number says.
const MIN_SIZE: f32 = 20.0;
pub const TYPES_PER_TEXTURE: usize = 3;
/// Types in one square.
const TYPES: usize = 16;
/// A layer thinner than this at all nine points gives no grass.
const FAINT: f32 = 25.0 / 255.0;

/// `DATA` of GRAS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grass {
    /// Percents.
    pub density: u8,
    /// Degrees.
    pub min_slope: u8,
    pub max_slope: u8,
    pub from_water: u16,
    pub water_rule: u32,
    /// Between the places of the grid.
    pub position_range: f32,
    pub height_range: f32,
    pub color_range: f32,
    pub wave_period: f32,
    /// 1 vertex lighting, 2 uniform scaling, 4 fit to slope.
    pub flags: u8,
}

impl Grass {
    pub fn decode(d: &[u8]) -> Option<Grass> {
        let f = |at: usize| Some(f32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?));
        Some(Grass {
            density: *d.first()?,
            min_slope: *d.get(1)?,
            max_slope: *d.get(2)?,
            from_water: u16::from_le_bytes(d.get(4..6)?.try_into().ok()?),
            water_rule: u32::from_le_bytes(d.get(8..12)?.try_into().ok()?),
            position_range: f(12)?,
            height_range: f(16)?,
            color_range: f(20)?,
            wave_period: f(24)?,
            flags: *d.get(28)?,
        })
    }

    /// Whether it grows at the height `z`; `None`: there is no water.
    pub fn suits_water(&self, z: f32, water: Option<f32>) -> bool {
        let units = f32::from(self.from_water);
        let Some(water) = water else { return !matches!(self.water_rule, 2 | 3 | 5) };
        let d = z - water;
        match self.water_rule {
            0 => d >= units,
            1 => (0.0..=units).contains(&d),
            2 => d <= -units,
            3 => (-units..=0.0).contains(&d),
            4 => d.abs() >= units,
            5 => d.abs() <= units,
            6 => d <= units,
            7 => d >= -units,
            _ => false,
        }
    }
}

/// One tuft, in the cell's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuft {
    pub pos: [f32; 3],
    /// The axes of the model with their scale.
    pub axes: [[f32; 3]; 3],
    pub shade: f32,
}

/// What grows on a texture layer of a quadrant.
pub struct Layer<'a, K> {
    /// At the 17 × 17 points; `None` for the base layer: what the layers above it leave.
    pub opacity: Option<&'a [f32]>,
    pub grasses: &'a [(K, Grass)],
}

/// The landscape of a cell as the grass sees it, 33 × 33 points.
pub struct Ground<'a> {
    pub heights: &'a [f32],
    pub colors: Option<&'a [[u8; 3]]>,
    pub water: Option<f32>,
}

/// Dice from 0 to 1.
struct Dice(u64);

impl Dice {
    fn one(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// From −1 to 1.
    fn both(&mut self) -> f32 {
        self.one() * 2.0 - 1.0
    }
}

impl Ground<'_> {
    /// The height and the normal at a place of the cell. A square is split along a diagonal that alternates like a chessboard.
    fn at(&self, x: f32, y: f32) -> (f32, [f32; 3]) {
        let split = |v: f32| {
            let v = (v / STEP).clamp(0.0, (SIDE - 1) as f32);
            let i = (v as usize).min(SIDE - 2);
            (i, v - i as f32)
        };
        let ((c, u), (r, v)) = (split(x), split(y));
        let h = |r: usize, c: usize| self.heights[r * SIDE + c];
        let (a, b, d, e) = (h(r, c), h(r, c + 1), h(r + 1, c), h(r + 1, c + 1));
        let (dx, dy, z) = if (r + c).is_multiple_of(2) {
            if u >= v { (b - a, e - b, a + (b - a) * u + (e - b) * v) } else { (e - d, d - a, a + (e - d) * u + (d - a) * v) }
        } else if u + v <= 1.0 {
            (b - a, d - a, a + (b - a) * u + (d - a) * v)
        } else {
            (e - d, e - b, e - (e - d) * (1.0 - u) - (e - b) * (1.0 - v))
        };
        let n = [-dx / STEP, -dy / STEP, 1.0];
        let l = (n[0] * n[0] + n[1] * n[1] + 1.0).sqrt();
        (z, n.map(|v| v / l))
    }

    /// Red, green and blue in the shares the CK takes them.
    fn shade(&self, x: f32, y: f32) -> f32 {
        let Some(colors) = self.colors else { return 1.0 };
        let near = |v: f32| ((v / STEP).round().max(0.0) as usize).min(SIDE - 1);
        let [r, g, b] = colors[near(y) * SIDE + near(x)].map(|c| f32::from(c) / 255.0);
        r * 0.31 + g * 0.37 + b * 0.32
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The axes of a tuft turned by `sin` round its own up.
fn axes(sin: f32, up: [f32; 3], scale: [f32; 2]) -> [[f32; 3]; 3] {
    let cos = (1.0 - sin * sin).max(0.0).sqrt();
    // Any axis across the normal: the turn is by chance anyway.
    let side = if up[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let y = cross(up, side);
    let l = (y[0] * y[0] + y[1] * y[1] + y[2] * y[2]).sqrt();
    let y = y.map(|v| v / l);
    let x = cross(y, up);
    let turn = |a: f32, b: f32| std::array::from_fn(|i| (x[i] * a + y[i] * b) * scale[0]);
    [turn(cos, sin), turn(-sin, cos), up.map(|v| v * scale[1])]
}

/// The grass of a cell: the tufts of every kind. The base layer comes first in a quadrant.
pub fn grow<K: Copy + Ord>(ground: &Ground<'_>, quadrants: &[Vec<Layer<'_, K>>; 4], seed: u64) -> std::collections::BTreeMap<K, Vec<Tuft>> {
    let mut out: std::collections::BTreeMap<K, Vec<Tuft>> = Default::default();
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    if ground.heights.len() != SIDE * SIDE || ground.colors.is_some_and(|c| c.len() != SIDE * SIDE) {
        return out;
    }
    for (q, layers) in quadrants.iter().enumerate() {
        let corner = [(q & 1) as f32, (q >> 1) as f32].map(|v| v * (QUAD_SIDE - 1) as f32 * STEP);
        let over = |p: usize| layers.iter().filter_map(|l| l.opacity?.get(p)).sum::<f32>();
        for r in (1..QUAD_SIDE - 1).step_by(2) {
            for c in (1..QUAD_SIDE - 1).step_by(2) {
                let points: [usize; 9] = std::array::from_fn(|i| (r + i / 3 - 1) * QUAD_SIDE + c + i % 3 - 1);
                let mut left = TYPES;
                for l in layers {
                    let there = points.map(|p| l.opacity.map_or_else(|| 1.0 - over(p), |o| o.get(p).copied().unwrap_or(0.0)));
                    if l.opacity.is_some() && there.iter().all(|o| *o <= FAINT) {
                        continue;
                    }
                    for (kind, g) in l.grasses.iter().take(TYPES_PER_TEXTURE.min(left)) {
                        left -= 1;
                        let weights = there.map(|o| if o > 1e-3 { f32::from(g.density) / 100.0 } else { 0.0 });
                        let at = [corner[0] + (c - 1) as f32 * STEP, corner[1] + (r - 1) as f32 * STEP];
                        block(ground, g, at, &weights, &mut dice, out.entry(*kind).or_default());
                    }
                }
            }
        }
    }
    out.retain(|_, v| !v.is_empty());
    out
}

fn block(ground: &Ground<'_>, g: &Grass, at: [f32; 2], weights: &[f32; 9], dice: &mut Dice, out: &mut Vec<Tuft>) {
    let n = (BLOCK / g.position_range.max(MIN_SIZE)) as usize;
    if n == 0 || weights.iter().all(|w| *w <= 0.0) {
        return;
    }
    let step = BLOCK / n as f32;
    let (steep, gentle) = (f32::from(g.max_slope).to_radians().cos(), f32::from(g.min_slope).to_radians().cos());
    for i in 0..n * n {
        let [u, v] = [i / n, i % n].map(|k| (k as f32 + 0.5) * 2.0 / n as f32);
        let (c, r) = ((u as usize).min(1), (v as usize).min(1));
        let (fu, fv) = (u - c as f32, v - r as f32);
        let w = |r: usize, c: usize| weights[r * 3 + c];
        let odds = (w(r, c) * (1.0 - fu) + w(r, c + 1) * fu) * (1.0 - fv) + (w(r + 1, c) * (1.0 - fu) + w(r + 1, c + 1) * fu) * fv;
        if dice.one() >= odds {
            continue;
        }
        let x = at[0] + u * STEP + dice.both() * step;
        let y = at[1] + v * STEP + dice.both() * step;
        let (z, normal) = ground.at(x, y);
        // A little more than a right angle's part: 0 degrees must take a flat place.
        if !g.suits_water(z, ground.water) || normal[2] < steep || normal[2] > gentle + 1e-6 {
            continue;
        }
        let shade = ground.shade(x, y) * (1.0 - g.color_range + dice.both() * 0.25 * g.color_range);
        let sin = dice.both();
        let tall = (1.0 + dice.both() * g.height_range).max(0.0);
        let scale = [if g.flags & 2 != 0 { tall } else { 1.0 }, tall];
        let up = if g.flags & 4 != 0 { normal } else { [0.0, 0.0, 1.0] };
        out.push(Tuft { pos: [x, y, z], axes: axes(sin, up, scale), shade: shade.clamp(0.0, 0.99) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grass(density: u8) -> Grass {
        Grass {
            density,
            min_slope: 0,
            max_slope: 45,
            from_water: 0,
            water_rule: 7,
            position_range: 32.0,
            height_range: 0.2,
            color_range: 0.5,
            wave_period: 10.0,
            flags: 4,
        }
    }

    fn cell(h: &[f32], water: Option<f32>, g: &[(u8, Grass)]) -> std::collections::BTreeMap<u8, Vec<Tuft>> {
        let quadrants = std::array::from_fn(|q| if q == 0 { vec![Layer { opacity: None, grasses: g }] } else { Vec::new() });
        grow(&Ground { heights: h, colors: None, water }, &quadrants, 7)
    }

    #[test]
    fn as_dense_as_asked() {
        let flat = vec![10.0; SIDE * SIDE];
        // 64 squares of 8 × 8 places.
        let all = &cell(&flat, None, &[(1, grass(100))])[&1];
        assert_eq!(all.len(), 4096);
        assert!(all.iter().all(|t| t.pos[2] == 10.0 && (-32.0..2080.0).contains(&t.pos[0]) && t.axes[2][2] > 0.79));
        let half = cell(&flat, None, &[(1, grass(50))])[&1].len();
        assert!((1900..2200).contains(&half), "{half}");
        // The fourth grass of a texture does not grow.
        let four: Vec<(u8, Grass)> = (0..4).map(|k| (k, grass(100))).collect();
        assert_eq!(cell(&flat, None, &four).len(), TYPES_PER_TEXTURE);
    }

    #[test]
    fn slopes_and_water() {
        let steep: Vec<f32> = (0..SIDE * SIDE).map(|i| (i % SIDE) as f32 * 200.0).collect();
        assert!(cell(&steep, None, &[(1, grass(100))]).is_empty());
        let gentle: Vec<f32> = (0..SIDE * SIDE).map(|i| (i % SIDE) as f32 * 64.0).collect();
        // «Either - at most below»: not under the water.
        let dry = &cell(&gentle, Some(256.0), &[(1, grass(100))])[&1];
        assert!(!dry.is_empty() && dry.iter().all(|t| t.pos[2] >= 256.0));
        // It leans with the slope, and its axes stay square.
        let t = dry[0];
        assert!(t.axes[2][0] < -0.2);
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        assert!(dot(t.axes[0], t.axes[1]).abs() < 1e-5 && dot(t.axes[0], t.axes[2]).abs() < 1e-5);
        assert!((dot(cross(t.axes[0], t.axes[1]), t.axes[2])) > 0.0, "not a mirror");
    }

    #[test]
    fn rules_of_the_water() {
        let mut g = grass(1);
        g.from_water = 10;
        let suits = |rule: u32, z: f32| Grass { water_rule: rule, ..g }.suits_water(z, Some(0.0));
        let at = [-20.0, -5.0, 5.0, 20.0];
        let want: [[bool; 4]; 8] = [
            [false, false, false, true],
            [false, false, true, false],
            [true, false, false, false],
            [false, true, false, false],
            [true, false, false, true],
            [false, true, true, false],
            [true, true, true, false],
            [false, true, true, true],
        ];
        for (rule, want) in want.iter().enumerate() {
            assert_eq!(at.map(|z| suits(rule as u32, z)), *want, "{rule}");
        }
    }
}
