//! Region objects (RDOT) and placement by them, docs/formats/regions.md#объекты-rdot.
//!
//! There are no non-empty RDOT in the game or in mods: the layout is per xEdit and checked in the CK, the rules are per the
//! code of the CK and its own "Generate Now". A row may be a landscape texture: those are for [`crate::region::cover`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use openck_esp::{Field, FormId, Plugin, Record, RecordHeader, RefGroup, Sig};
use openck_history::History;
use crate::land::Land;
use openck_lang::pick;
use openck_plugins::{GlobalId, PluginSet};
use crate::edit::{CellCopies, StringLookup, apply_cell, plan_cell, visible_version};
use crate::transform::Transform;
use crate::{CELL_SIZE, CellKind, World};

use crate::region::rock::{Shape, top};
use crate::region::{Data, Error, Region, Result};

const RDOT: Sig = Sig(*b"RDOT");
/// An RDOT row, in bytes.
pub const ROW: usize = 52;
/// No parent.
pub const NO_PARENT: u16 = 0xFFFF;

pub mod flag {
    /// Conform to the ground.
    pub const CONFORM: u8 = 1;
    pub const PAINT: u8 = 2;
    /// Variation both ways: of size and angles.
    pub const SIZE_BOTH: u8 = 4;
    pub const X_BOTH: u8 = 8;
    pub const Y_BOTH: u8 = 16;
    pub const Z_BOTH: u8 = 32;
    pub const TREE: u8 = 64;
    pub const HUGE: u8 = 128;
}

/// An RDOT row. FormIDs are in the numbering of the record's plugin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    pub object: u32,
    /// Index of the parent row: the object stands near it.
    pub parent: u16,
    pub unknown: [u8; 2],
    /// Density, in percent: the CK divides by 100.
    pub density: f32,
    pub clustering: u8,
    /// Ground slope, in degrees.
    pub slope: [u8; 2],
    pub flags: u8,
    /// The largest distance from the parent and the smallest to other objects.
    pub parent_radius: u16,
    pub radius: u16,
    /// Ground height.
    pub height: [f32; 2],
    /// Sink into the ground, and its variation.
    pub sink: [f32; 2],
    /// Size variation, as a fraction.
    pub size: f32,
    /// Angle variation, in degrees.
    pub angle: [u16; 3],
    /// Two unknown bytes, the vertex colour, and how far round the object it goes, in percent of its size.
    pub tail: [u8; 6],
}

/// The owner in the version control of the CK that means "the Region system", as the current user (the high byte): so the CK
/// itself writes it.
pub const REGION_SYSTEM: u16 = 0xFF00;

/// Whether a reference was placed by a region: the CK's rule.
pub fn is_generated(h: &RecordHeader) -> bool {
    matches!(h.vc_info.to_le_bytes(), [_, 0xFF] | [0xFF, 0])
}

/// Which rows are landscape textures; FormIDs in the numbering of plugin `p`.
pub fn lands(set: &PluginSet, p: usize, rows: &[Object]) -> Vec<bool> {
    rows.iter().map(|o| set.winner(set.to_global(p, FormId(o.object))).is_some_and(|(_, r)| r.sig().0 == *b"LTEX")).collect()
}

impl Object {
    pub fn decode(d: &[u8]) -> Option<Object> {
        let d: &[u8; ROW] = d.try_into().ok()?;
        let u16_at = |k: usize| u16::from_le_bytes([d[k], d[k + 1]]);
        let f = |k: usize| f32::from_le_bytes([d[k], d[k + 1], d[k + 2], d[k + 3]]);
        Some(Object {
            object: crate::region::u32_at(d, 0),
            parent: u16_at(4),
            unknown: [d[6], d[7]],
            density: f(8),
            clustering: d[12],
            slope: [d[13], d[14]],
            flags: d[15],
            parent_radius: u16_at(16),
            radius: u16_at(18),
            height: [f(20), f(24)],
            sink: [f(28), f(32)],
            size: f(36),
            angle: [u16_at(40), u16_at(42), u16_at(44)],
            tail: std::array::from_fn(|i| d[46 + i]),
        })
    }

    pub fn encode(&self) -> [u8; ROW] {
        let mut b = Vec::with_capacity(ROW);
        b.extend(self.object.to_le_bytes());
        b.extend(self.parent.to_le_bytes());
        b.extend(self.unknown);
        b.extend(self.density.to_le_bytes());
        b.extend([self.clustering, self.slope[0], self.slope[1], self.flags]);
        b.extend(self.parent_radius.to_le_bytes());
        b.extend(self.radius.to_le_bytes());
        [self.height[0], self.height[1], self.sink[0], self.sink[1], self.size].iter().for_each(|v| b.extend(v.to_le_bytes()));
        self.angle.iter().for_each(|v| b.extend(v.to_le_bytes()));
        b.extend(self.tail);
        b.try_into().unwrap_or([0; ROW])
    }

    /// The vertex colour, and the size of its spot in percent of the object's.
    pub fn color(&self) -> [u8; 3] {
        [self.tail[2], self.tail[3], self.tail[4]]
    }

    pub fn set_color(&mut self, c: [u8; 3]) {
        self.tail[2..5].copy_from_slice(&c);
    }

    pub fn spread(&self) -> u8 {
        self.tail[5]
    }

    pub fn set_spread(&mut self, v: u8) {
        self.tail[5] = v;
    }

    /// Whether ground of this height and normal suits it.
    pub(super) fn stands(&self, z: f32, n: [f32; 3]) -> bool {
        let slope = n[2].clamp(-1.0, 1.0).acos();
        z >= self.height[0] && z <= self.height[1] && slope <= f32::from(self.slope[1]).to_radians() && slope >= f32::from(self.slope[0]).to_radians()
    }

    /// The space the object takes.
    fn check(&self, i: usize) -> Result<()> {
        let numbers = [self.density, self.height[0], self.height[1], self.sink[0], self.sink[1], self.size];
        let bad = if numbers.iter().any(|v| !v.is_finite()) {
            pick("not a number", "не число")
        } else if !(0.0..=100.0).contains(&self.density) {
            pick("the density is not 0…100 %", "плотность не 0…100 %")
        } else if self.slope[0] > self.slope[1] || self.height[0] > self.height[1] {
            pick("the smallest is larger than the largest", "наименьшее больше наибольшего")
        } else if !(0.0..1.0).contains(&self.size) {
            pick("the variation of the size is not 0…1", "разброс размера не 0…1")
        } else if self.parent != NO_PARENT && usize::from(self.parent) >= i {
            pick("a parent must stand before its children", "родитель должен стоять раньше")
        } else {
            return Ok(());
        };
        Err(Error::Object(i, bad))
    }
}

impl Data {
    /// Objects; `None` means no subrecord or a size not divisible by the row size.
    pub fn objects(&self) -> Option<Vec<Object>> {
        let d = &self.fields.iter().find(|f| f.sig == RDOT)?.data;
        let (rows, tail) = d.as_chunks::<ROW>();
        tail.is_empty().then(|| rows.iter().filter_map(|r| Object::decode(r)).collect())
    }

    pub fn set_objects(&mut self, v: &[Object]) {
        self.set(RDOT, v.iter().flat_map(Object::encode).collect());
    }
}

/// A placed object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// An RDOT row.
    pub row: usize,
    pub cell: GlobalId,
    pub transform: Transform,
    /// Index of the parent among the placed ones.
    pub parent: Option<usize>,
}

/// The CK treats a zero radius as 32: "a zero GenerateNear or Parent radius … a size of 32 units will be used".
const DEFAULT_RADIUS: f32 = 32.0;
/// No more places than this are tried: a small radius over a large area.
const SPOTS: i64 = 40_000_000;
/// No more than this are placed in one edit.
pub const LIMIT: usize = 50_000;

/// The world's ground: heights by cell.
pub struct Ground<'a> {
    set: &'a PluginSet,
    world: &'a World,
    space: GlobalId,
    cells: HashMap<(i32, i32), Option<Vec<f32>>>,
}

impl<'a> Ground<'a> {
    pub fn new(set: &'a PluginSet, world: &'a World, space: GlobalId) -> Ground<'a> {
        Ground { set, world, space, cells: HashMap::new() }
    }

    fn corner(&mut self, gx: i32, gy: i32) -> Option<f32> {
        // An edge point belongs to two cells: one of them may have no ground.
        for (x, y) in [(gx.div_euclid(32), gy.div_euclid(32)), ((gx - 1).div_euclid(32), gy.div_euclid(32)), (gx.div_euclid(32), (gy - 1).div_euclid(32))] {
            let (set, world, space) = (self.set, self.world, self.space);
            let z = self.cells.entry((x, y)).or_insert_with(|| {
                let land = world.land_of(world.cell_at(space, x, y)?)?;
                let (_, r) = set.winner(land)?;
                Land::decode(&r.fields().ok()?).heights.map(|h| h.zs())
            });
            if let Some(z) = z {
                return z.get(((gy - 32 * y) * 33 + gx - 32 * x) as usize).copied();
            }
        }
        None
    }

    /// Height and normal (unit, pointing up). Squares are split along the diagonal in a checkerboard pattern, as in the
    /// game.
    pub fn at(&mut self, p: [f32; 2]) -> Option<(f32, [f32; 3])> {
        let (gx, gy) = ((p[0] / 128.0).floor(), (p[1] / 128.0).floor());
        let (u, v) = (p[0] / 128.0 - gx, p[1] / 128.0 - gy);
        let (x, y) = (gx as i32, gy as i32);
        let (a, b, c, d) = (self.corner(x, y)?, self.corner(x + 1, y)?, self.corner(x, y + 1)?, self.corner(x + 1, y + 1)?);
        // Slopes along X and Y within its triangle.
        let (sx, sy, z) = if (x + y).rem_euclid(2) == 0 {
            if u >= v { (b - a, d - b, a) } else { (d - c, c - a, a) }
        } else if u + v <= 1.0 {
            (b - a, c - a, a)
        } else {
            (d - c, d - b, b + c - d)
        };
        let n = [-sx / 128.0, -sy / 128.0, 1.0];
        let l = n.iter().map(|x| x * x).sum::<f32>().sqrt();
        Some((z + sx * u + sy * v, n.map(|x| x / l)))
    }
}

/// What to avoid besides what the CK does. Its dialog has no such settings: by default nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Avoid {
    /// No closer than this to preferred navmesh triangles: they mark roads.
    pub roads: Option<f32>,
    /// Not below the water level.
    pub water: bool,
    /// Further from the references that stand there than the CK keeps: a circle from their Object Bounds with the scale.
    pub refs: bool,
}

/// The world's obstacles, by cell, as needed.
struct Obstacles<'a> {
    set: &'a PluginSet,
    world: &'a World,
    space: GlobalId,
    avoid: Avoid,
    roads: HashMap<(i32, i32), Vec<[[f32; 2]; 3]>>,
    refs: HashMap<(i32, i32), Vec<Taken>>,
    water: HashMap<GlobalId, Option<f32>>,
    boxes: HashMap<GlobalId, Vec<[f32; 4]>>,
}

impl Obstacles<'_> {
    fn cells(&self, p: [f32; 2], far: f32) -> Vec<(i32, i32)> {
        let k = |v: f32| (v / CELL_SIZE).floor() as i32;
        let (x, y) = ([k(p[0] - far), k(p[0] + far)], [k(p[1] - far), k(p[1] + far)]);
        (x[0]..=x[1]).flat_map(|a| (y[0]..=y[1]).map(move |b| (a, b))).collect()
    }

    /// "Due to Bounds": whether a rectangle of these half sides crosses the bounds of a reference of the cell. The rule of the
    /// CK, checked against its map of free places: the bounds are the base's, neither turned nor scaled, and the references
    /// of the neighbouring cells do not count.
    fn crossed(&mut self, cell: GlobalId, p: [f32; 2], half: [f32; 2]) -> bool {
        let (world, set) = (self.world, self.set);
        let boxes = self.boxes.entry(cell).or_insert_with(|| {
            let one = |r: GlobalId| {
                let i = world.refs.get(&r).filter(|i| !i.deleted)?;
                let b = bounds(set, i.base?).filter(|b| b[..3] != b[3..])?;
                let [x, y, _] = i.transform.pos;
                Some([x + b[0], y + b[1], x + b[3], y + b[4]])
            };
            world.refs_in(cell).into_iter().filter_map(one).collect()
        });
        boxes.iter().any(|b| (0..2).all(|k| b[k] < p[k] + half[k] && p[k] - half[k] < b[k + 2]))
    }

    fn blocked(&mut self, cell: GlobalId, p: [f32; 2], z: f32, mine: f32) -> bool {
        if self.avoid.water {
            let (world, set) = (self.world, self.set);
            let level = *self.water.entry(cell).or_insert_with(|| crate::water::level(world, set, cell));
            if level.is_some_and(|w| z < w) {
                return true;
            }
        }
        if let Some(far) = self.avoid.roads {
            for c in self.cells(p, far.min(CELL_SIZE)) {
                if !self.roads.contains_key(&c) {
                    let v = self.load_roads(c);
                    self.roads.insert(c, v);
                }
                if self.roads[&c].iter().any(|t| distance(t, p) < far) {
                    return true;
                }
            }
        }
        if self.avoid.refs {
            for c in self.cells(p, CELL_SIZE / 2.0) {
                if !self.refs.contains_key(&c) {
                    let v = self.load_refs(c);
                    self.refs.insert(c, v);
                }
                if self.refs[&c].iter().any(|(q, r)| (q[0] - p[0]).hypot(q[1] - p[1]) < r + mine) {
                    return true;
                }
            }
        }
        false
    }

    fn load_roads(&self, (x, y): (i32, i32)) -> Vec<[[f32; 2]; 3]> {
        let mut out = Vec::new();
        for n in self.world.cell_at(self.space, x, y).into_iter().flat_map(|c| self.world.navmeshes_in(c)) {
            let Some(Ok(Some(g))) = self.set.winner(*n).map(|(_, r)| crate::navmesh::geometry_of(r)) else { continue };
            for t in g.triangles.iter().filter(|t| t.flags & crate::navmesh::nvnm::tri_flags::PREFERRED != 0) {
                let v = t.vertices.map(|v| g.vertices.get(usize::from(v)).map(|p| [p[0], p[1]]));
                if let [Some(a), Some(b), Some(c)] = v {
                    out.push([a, b, c]);
                }
            }
        }
        out
    }

    fn load_refs(&self, (x, y): (i32, i32)) -> Vec<Taken> {
        let mut out = Vec::new();
        for r in self.world.cell_at(self.space, x, y).into_iter().flat_map(|c| self.world.refs_in(c)) {
            let Some(i) = self.world.refs.get(&r).filter(|i| !i.deleted && i.sig.0 == *b"REFR") else { continue };
            let Some(b) = i.base.and_then(|b| bounds(self.set, b)) else { continue };
            let far = [0, 1, 3, 4].map(|k| b[k].abs());
            let radius = far[0].max(far[2]).hypot(far[1].max(far[3])) * i.transform.scale;
            if radius > 0.0 {
                out.push(([i.transform.pos[0], i.transform.pos[1]], radius.min(CELL_SIZE / 2.0)));
            }
        }
        out
    }
}

/// Object Bounds of a base form: the smallest corner, then the largest.
pub fn bounds(set: &PluginSet, base: GlobalId) -> Option<[f32; 6]> {
    let f = set.winner(base)?.1.fields().ok()?;
    let d = &f.iter().find(|f| f.sig.0 == *b"OBND")?.data;
    (d.len() >= 12).then(|| std::array::from_fn(|k| f32::from(i16::from_le_bytes([d[2 * k], d[2 * k + 1]]))))
}

/// Distance from a point to a triangle in plan.
fn distance(t: &[[f32; 2]; 3], p: [f32; 2]) -> f32 {
    let side = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    if s.iter().all(|x| *x >= 0.0) || s.iter().all(|x| *x <= 0.0) {
        return 0.0;
    }
    (0..3).map(|i| to_edge(t[i], t[(i + 1) % 3], p)).fold(f32::MAX, f32::min)
}

fn to_edge(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = d[0] * d[0] + d[1] * d[1];
    let k = if l > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
    (a[0] + d[0] * k - p[0]).hypot(a[1] + d[1] * k - p[1])
}

/// The occupied place and its radius.
type Taken = ([f32; 2], f32);

/// Edge Fall-off: outside the area 0, inside the distance to the boundary divided by `falloff`, at most 1; a `falloff`
/// below 1 gives 1 right away. With several areas, the largest.
///
/// "Generate Now" of the CK works this out and then forgets to use it, so there the objects fill whole cells; its generation
/// by cells does use it. Here it always counts.
pub(super) fn edge(region: &Region, p: [f32; 2]) -> f32 {
    let one = |a: &crate::region::Area| {
        if !a.contains(p) {
            return 0.0;
        }
        if (a.falloff as f32) < 1.0 {
            return 1.0;
        }
        let v = a.points();
        let d = (0..v.len()).map(|i| to_edge(v[i], v[(i + 1) % v.len()], p)).fold(f32::MAX, f32::min);
        (d / a.falloff as f32).min(1.0)
    };
    region.areas.iter().map(one).fold(0.0, f32::max)
}

/// The CK's random number generator: Mersenne Twister MT19937, one for the whole program, seeded with the time of the
/// first
/// use. So the CK itself never repeats the same placement; OpenCK repeats it with the same seed and the same order of
/// use.
pub struct Random {
    state: [u32; 624],
    at: usize,
}

impl Random {
    pub fn new(seed: u32) -> Random {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            state[i] = 1_812_433_253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Random { state, at: 624 }
    }

    pub fn draw(&mut self) -> u32 {
        if self.at >= 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7FFF_FFFF);
                self.state[i] = self.state[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_B0DF } else { 0 };
            }
            self.at = 0;
        }
        let mut y = self.state[self.at];
        self.at += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9D2C_5680;
        y ^= (y << 15) & 0xEFC6_0000;
        y ^ (y >> 18)
    }

    /// 0…1, as in the CK: an f32 number multiplied by 2⁻³².
    pub fn float(&mut self) -> f32 {
        self.draw() as f32 * 2.328_306_4e-10
    }
}

/// Generation settings from the CK ini (`[General]`); here, their default values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// fRegionObjectDensityPower: the share is raised to this power.
    pub density_power: f32,
    /// iRegionGenClusterPasses and iRegionGenClusterAttempts.
    pub cluster_passes: u32,
    pub cluster_attempts: u32,
    /// fTreeTrunkToFoliageMultiplier: the gap between trees.
    pub trunk_to_foliage: f32,
    /// fRegionGenTreeSinkPower: a tree on a slope is sunk deeper.
    pub tree_sink_power: f32,
}

impl Default for Tuning {
    fn default() -> Tuning {
        Tuning { density_power: 1.0, cluster_passes: 2, cluster_attempts: 10, trunk_to_foliage: 10.0, tree_sink_power: 3.0 }
    }
}

/// A placed object, with what the checks need.
struct Live {
    placed: Placed,
    radius: f32,
    scale: f32,
    /// How deep it is in the ground or in the rock.
    sink: f32,
}

struct Generator<'a> {
    set: &'a PluginSet,
    world: &'a World,
    space: GlobalId,
    region: &'a Region,
    rows: &'a [Object],
    tuning: Tuning,
    random: Random,
    ground: Ground<'a>,
    obstacles: Obstacles<'a>,
    within: Within<'a>,
    lands: Vec<bool>,
    /// Width and depth of each row's object.
    sizes: Vec<[f32; 2]>,
    /// The object of each row.
    bases: Vec<GlobalId>,
    shapes: HashMap<GlobalId, Option<Rc<Shape>>>,
    out: Vec<Live>,
}

/// A huge rock: other objects stand on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rock {
    pub base: GlobalId,
    pub transform: Transform,
}

/// Where an object may be put.
struct Spot {
    chance: f32,
    z: f32,
    normal: [f32; 3],
    cell: GlobalId,
    /// The rock it stands on, with its radius.
    rock: Option<(Rock, f32)>,
}

/// An object that stands there already.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stood {
    pub at: [f32; 2],
    /// With the scale.
    pub radius: f32,
    pub tree: bool,
    pub rock: Option<Rock>,
}

/// What other regions leave to this one.
#[derive(Clone, Copy, Default)]
pub struct Within<'a> {
    /// Only these cells.
    pub cells: Option<&'a BTreeSet<(i32, i32)>>,
    pub taken: &'a [Stood],
    /// The models of rocks; without them nothing stands on huge rocks.
    pub shapes: Option<&'a dyn Fn(GlobalId) -> Option<Shape>>,
}

/// The places taken by the objects of a region.
pub fn stood(set: &PluginSet, p: usize, rows: &[Object], placed: &[Placed]) -> Vec<Stood> {
    let one = |x: &Placed| {
        let o = &rows[x.row];
        let rock = (o.flags & flag::HUGE != 0).then(|| Rock { base: set.to_global(p, FormId(o.object)), transform: x.transform });
        Stood { at: [x.transform.pos[0], x.transform.pos[1]], radius: f32::from(o.radius) * x.transform.scale, tree: o.flags & flag::TREE != 0, rock }
    };
    placed.iter().map(one).collect()
}

impl Generator<'_> {
    /// The chance of appearing at a point (0 means not allowed). `size` is this object's size variation; the distance to
    /// `parent` is not looked at. With `climb` a huge rock the object is well within does not take its place.
    fn chance(&mut self, row: usize, p: [f32; 2], size: f32, parent: Option<usize>, climb: bool) -> Option<Spot> {
        let o = &self.rows[row];
        let cell = self.world.cell_at(self.space, (p[0] / CELL_SIZE).floor() as i32, (p[1] / CELL_SIZE).floor() as i32)?;
        let (z, n) = self.ground.at(p)?;
        if !o.stands(z, n) {
            return None;
        }
        let mut chance = o.density / 100.0 * edge(self.region, p);
        if chance <= 0.0 {
            return None;
        }
        let mine = f32::from(o.radius) * (1.0 + size);
        let tree = o.flags & flag::TREE != 0;
        let k = if self.tuning.trunk_to_foliage < 1.0 { 10.0 } else { self.tuning.trunk_to_foliage };
        let climb = climb && o.flags & flag::HUGE == 0 && self.within.shapes.is_some();
        let mut rock = None;
        let mut near = |at: [f32; 2], radius: f32, other: bool, huge: Option<Rock>| {
            let away = (at[0] - p[0]).hypot(at[1] - p[1]);
            if let Some(r) = huge.filter(|_| climb && !(tree && other) && mine < radius && away + 2.0 * mine < radius) {
                rock = Some((r, radius));
                return false;
            }
            away < if tree && other { mine * k + radius * k } else { radius } + mine
        };
        let taken = self.within.taken.iter().any(|e| near(e.at, e.radius, e.tree, e.rock));
        if taken || self.out.iter().enumerate().any(|(i, e)| {
            let (t, flags) = (&e.placed.transform, self.rows[e.placed.row].flags);
            let huge = (flags & flag::HUGE != 0).then(|| Rock { base: self.bases[e.placed.row], transform: *t });
            parent != Some(i) && near([t.pos[0], t.pos[1]], e.radius * e.scale, flags & flag::TREE != 0, huge)
        }) {
            return None;
        }
        let half = self.sizes[row].map(|v| v * (1.0 + size) / 2.0);
        if self.obstacles.crossed(cell, p, half) || self.obstacles.blocked(cell, p, z, mine) {
            return None;
        }
        if self.tuning.density_power > 0.0 && self.tuning.density_power <= 100.0 {
            chance = chance.powf(self.tuning.density_power);
        }
        Some(Spot { chance: chance.clamp(0.0, 1.0), z, normal: n, cell, rock })
    }

    fn shape(&mut self, g: GlobalId) -> Option<Rc<Shape>> {
        let read = self.within.shapes?;
        self.shapes.entry(g).or_insert_with(|| read(g).map(Rc::new)).clone()
    }

    /// Sinking: variation downwards; with it a tree on a slope sinks deeper.
    fn sink(&mut self, o: &Object, n: [f32; 3]) -> f32 {
        let mut sink = o.sink[0];
        if o.sink[1].abs() > 0.01 {
            sink -= o.sink[1] * self.random.float();
            let slope = n[2].clamp(-1.0, 1.0).acos();
            if o.flags & flag::TREE != 0 && slope > 0.01 {
                sink *= (1.0 + slope).powf(self.tuning.tree_sink_power);
            }
        }
        sink
    }

    /// The ground's normal for "Conform to slope": under an object of 256 units and more, the average over its square.
    fn normal(&mut self, row: usize, p: [f32; 2], n: [f32; 3]) -> [f32; 3] {
        let k = (self.sizes[row][0].max(self.sizes[row][1]) / 128.0) as i32 / 2;
        if k == 0 {
            return n;
        }
        let cell = |p: [f32; 2]| p.map(|v| (v / CELL_SIZE).floor());
        let mut sum = [0.0f32; 3];
        for (y, x) in (-k..k).flat_map(|y| (-k..k).map(move |x| (y, x))) {
            let q = [p[0] + x as f32 * 128.0, p[1] + y as f32 * 128.0];
            // Only the land of its cell.
            if cell(q) == cell(p)
                && let Some((_, m)) = self.ground.at(q)
            {
                sum = std::array::from_fn(|i| sum[i] + m[i]);
            }
        }
        sum
    }

    /// An attempt at a point: random numbers in the same order as in the CK.
    fn spot(&mut self, row: usize, p: [f32; 2], parent: Option<usize>) -> Result<Option<usize>> {
        let o = self.rows[row];
        let mut size = o.size * self.random.float();
        if o.flags & flag::SIZE_BOTH != 0 && !self.random.draw().is_multiple_of(2) {
            size = -size;
        }
        self.place(row, p, size, parent)
    }

    fn place(&mut self, row: usize, p: [f32; 2], size: f32, parent: Option<usize>) -> Result<Option<usize>> {
        let o = self.rows[row];
        let Some(Spot { chance, z, normal: n, cell, rock }) = self.chance(row, p, size, parent, parent.is_none()) else { return Ok(None) };
        if self.random.float() >= chance {
            return Ok(None);
        }
        let mut sink = self.sink(&o, n);
        // Angles: the sign before the numbers, the numbers along the X, Y, Z axes.
        let mut angle = o.angle.map(|a| a as i16);
        for (k, f) in [flag::X_BOTH, flag::Y_BOTH, flag::Z_BOTH].into_iter().enumerate() {
            if o.flags & f != 0 {
                angle[k] = if !self.random.draw().is_multiple_of(2) { -angle[k].saturating_abs() } else { angle[k].saturating_abs() };
            }
        }
        let mut rot = [0.0f32; 3];
        for (k, r) in rot.iter_mut().enumerate() {
            *r = f32::from(angle[k]).to_radians() * self.random.float();
        }
        if o.flags & flag::CONFORM != 0 {
            let n = self.normal(row, p, n);
            if n[2] > 0.0 {
                rot[0] += (n[1] / n[2]).atan();
                rot[1] -= (n[0] / n[2]).atan();
            }
        }
        if self.out.len() >= LIMIT {
            return Err(Error::TooMany(LIMIT));
        }
        let turn = std::f32::consts::TAU;
        // The CK keeps the scale of a reference in hundredths.
        let scale = ((1.0 + size) * 100.0 + 0.5).floor().clamp(1.0, 1000.0) / 100.0;
        let mut transform = Transform { pos: [p[0], p[1], z - sink], rot: rot.map(|r| r.rem_euclid(turn)), scale };
        if let Some((r, radius)) = rock
            && let Some(stone) = self.shape(r.base)
            && let Some(z) = top(&stone, &r.transform, radius, transform.pos)
        {
            // It sinks into the rock anew.
            sink = self.sink(&o, n);
            transform.pos[2] = z - sink;
        }
        self.out.push(Live { placed: Placed { row, cell, transform, parent }, radius: f32::from(o.radius), scale, sink });
        let me = self.out.len() - 1;
        for child in (0..self.rows.len()).filter(|c| usize::from(self.rows[*c].parent) == row && !self.lands[*c]).collect::<Vec<_>>() {
            self.children(child, me)?;
        }
        Ok(Some(me))
    }

    /// Grid step: the diameter, 32 if zero.
    fn step(o: &Object) -> f32 {
        if o.radius == 0 { DEFAULT_RADIUS } else { f32::from(o.radius) * 2.0 }
    }

    /// Children around the parent, within "the parent's radius + Radius wrt Parent" and no closer than the two radii. A step
    /// of at least half the square means one attempt anywhere in the square, otherwise a grid in the circle.
    fn children(&mut self, row: usize, parent: usize) -> Result<()> {
        let o = self.rows[row];
        let half = self.out[parent].radius + f32::from(o.parent_radius);
        let at = self.out[parent].placed.transform.pos;
        let inner = self.out[parent].radius * self.out[parent].scale + f32::from(o.radius);
        if o.density == 0.0 || inner > half {
            return Ok(());
        }
        let (lo, hi) = ([at[0] - half, at[1] - half], [at[0] + half, at[1] + half]);
        let size = o.size * self.random.float();
        let mut step = Self::step(&o) * (1.0 + size);
        let away = |p: [f32; 2]| (p[0] - at[0]).hypot(p[1] - at[1]);
        if step >= (hi[0] - lo[0]) * 0.5 || step >= (hi[1] - lo[1]) * 0.5 {
            let p = [lo[0] + self.random.float() * (hi[0] - lo[0]), lo[1] + self.random.float() * (hi[1] - lo[1])];
            if away(p) >= inner {
                self.place(row, p, size, Some(parent))?;
            }
            return Ok(());
        }
        let mut y = lo[1];
        while y <= hi[1] {
            let mut x = lo[0];
            while x <= hi[0] {
                if (inner..=half).contains(&away([x, y])) && self.spot(row, [x, y], Some(parent))?.is_some() {
                    // Each placed one changes the step.
                    step = Self::step(&o) * (1.0 + o.size * self.random.float());
                }
                x += step;
            }
            y += step;
        }
        Ok(())
    }

    /// Clustering: each object is drawn towards others of the same row, the more so the larger clustering is; the first
    /// suitable share of the shift is taken.
    fn cluster(&mut self) {
        for _ in 0..self.tuning.cluster_passes {
            for i in 0..self.out.len() {
                let row = self.out[i].placed.row;
                let o = self.rows[row];
                if o.clustering == 0 {
                    continue;
                }
                let p = self.out[i].placed.transform.pos;
                let others: Vec<[f32; 2]> = self.out.iter().enumerate().filter(|(k, e)| *k != i && e.placed.row == row).map(|(_, e)| [e.placed.transform.pos[0] - p[0], e.placed.transform.pos[1] - p[1]]).collect();
                let near = others.iter().map(|d| d[0].hypot(d[1])).filter(|d| *d > 0.0).fold(f32::MAX, f32::min);
                if others.is_empty() || near == f32::MAX {
                    continue;
                }
                let mut pull = [0.0f32; 2];
                for d in &others {
                    let l = d[0].hypot(d[1]);
                    if l > 0.0 {
                        let k = near / l / others.len() as f32;
                        pull = [pull[0] + d[0] * k, pull[1] + d[1] * k];
                    }
                }
                let f = (f32::from(o.clustering) / 100.0 * 0.9 + 0.1).clamp(0.0, 1.0);
                pull = pull.map(|x| x * f);
                let me = self.out.remove(i);
                let attempts = self.tuning.cluster_attempts.max(1) as f32;
                let mut moved = None;
                for k in 0..self.tuning.cluster_attempts {
                    let t = 1.0 - k as f32 / attempts;
                    let q = [p[0] + pull[0] * t, p[1] + pull[1] * t];
                    if let Some(Spot { z, cell, .. }) = self.chance(row, q, me.scale - 1.0, None, false) {
                        moved = Some((q, z, cell));
                        break;
                    }
                }
                let mut me = me;
                if let Some((q, z, cell)) = moved {
                    me.placed.transform.pos = [q[0], q[1], z - me.sink];
                    me.placed.cell = cell;
                }
                self.out.insert(i, me);
            }
        }
    }
}

/// Place region objects as the CK does (docs/formats/regions.md#объекты-rdot): over the region's cells, in each the
/// rows in
/// order, a grid with a step of one diameter. `seed` is the random number generator's seed.
pub fn scatter(set: &PluginSet, world: &World, p: usize, region: &Region, rows: &[Object], seed: u64, avoid: Avoid) -> Result<Vec<Placed>> {
    scatter_with(set, world, p, region, rows, seed as u32, avoid, Tuning::default())
}

#[allow(clippy::too_many_arguments)]
pub fn scatter_with(set: &PluginSet, world: &World, p: usize, region: &Region, rows: &[Object], seed: u32, avoid: Avoid, tuning: Tuning) -> Result<Vec<Placed>> {
    scatter_within(set, world, p, region, rows, seed, avoid, tuning, Within::default())
}

#[allow(clippy::too_many_arguments)]
pub fn scatter_within(set: &PluginSet, world: &World, p: usize, region: &Region, rows: &[Object], seed: u32, avoid: Avoid, tuning: Tuning, within: Within) -> Result<Vec<Placed>> {
    rows.iter().enumerate().try_for_each(|(i, o)| o.check(i))?;
    let Some(space) = region.world.filter(|w| *w != 0).map(|w| set.to_global(p, FormId(w))) else { return Err(Error::NoWorld) };
    if avoid.roads.is_some_and(|r| !(0.0..=CELL_SIZE).contains(&r)) {
        return Err(Error::Object(0, pick("the distance to roads is not 0…4096", "расстояние до дорог не 0…4096")));
    }
    let mut cells: Vec<(i32, i32)> = world
        .cells
        .values()
        .filter_map(|c| match c.kind {
            CellKind::Exterior { world: w, x, y } if w == space && region.covers(x, y) && within.cells.is_none_or(|v| v.contains(&(x, y))) => Some((x, y)),
            _ => None,
        })
        .collect();
    cells.sort_by_key(|c| (c.1, c.0));
    let lands = lands(set, p, rows);
    let tops: Vec<usize> = (0..rows.len()).filter(|r| rows[*r].parent == NO_PARENT && !lands[*r]).collect();
    let spots: usize = cells.len() * tops.iter().map(|r| &rows[*r]).map(|o| (CELL_SIZE / Generator::step(o) + 1.0).powi(2) as usize).sum::<usize>();
    if spots > SPOTS as usize {
        return Err(Error::TooMany(LIMIT));
    }
    let mut g = Generator {
        set,
        world,
        space,
        region,
        rows,
        tuning,
        random: Random::new(seed),
        ground: Ground::new(set, world, space),
        obstacles: Obstacles { set, world, space, avoid, roads: HashMap::new(), refs: HashMap::new(), water: HashMap::new(), boxes: HashMap::new() },
        within,
        lands,
        sizes: rows.iter().map(|o| bounds(set, set.to_global(p, FormId(o.object))).map_or([0.0; 2], |b| [b[3] - b[0], b[4] - b[1]])).collect(),
        bases: rows.iter().map(|o| set.to_global(p, FormId(o.object))).collect(),
        shapes: HashMap::new(),
        out: Vec::new(),
    };
    let _ = g.set;
    for (cx, cy) in cells {
        let o = [cx as f32 * CELL_SIZE, cy as f32 * CELL_SIZE];
        for &row in &tops {
            let step = Generator::step(&rows[row]);
            // Cell edges are included: the distance check filters out neighbouring points.
            let mut y = o[1];
            while y <= o[1] + CELL_SIZE {
                let mut x = o[0];
                while x <= o[0] + CELL_SIZE {
                    if region.areas.iter().any(|a| a.contains([x, y])) {
                        g.spot(row, [x, y], None)?;
                    }
                    x += step;
                }
                y += step;
            }
        }
    }
    g.cluster();
    Ok(g.out.into_iter().map(|l| l.placed).collect())
}

/// An edit: references and cell copies.
#[derive(Clone, Debug)]
pub struct Edit {
    copies: Vec<CellCopies>,
    refs: Vec<(FormId, Record)>,
}

impl Edit {
    pub fn refs(&self) -> impl Iterator<Item = FormId> + '_ {
        self.refs.iter().map(|r| r.1.form_id())
    }
}

/// References of the placed objects in plugin `p`, with the mark of the Region system.
pub fn plan(set: &PluginSet, world: &World, p: usize, rows: &[Object], placed: &[Placed], strings: Option<StringLookup>) -> Result<Edit> {
    let plugin = &set.plugins[p];
    let mut ids = plugin.plugin.object_ids();
    let mut copies: BTreeMap<GlobalId, CellCopies> = BTreeMap::new();
    let mut refs = Vec::with_capacity(placed.len());
    for x in placed {
        let local = |g: GlobalId| set.to_local(p, g).ok_or_else(|| Error::Unreachable { plugin: plugin.entry.name.clone(), form: g });
        let cell = local(x.cell)?;
        if !matches!(world.cells.get(&x.cell).map(|c| c.kind), Some(CellKind::Exterior { .. })) || visible_version(set, p, x.cell).is_none() {
            return Err(Error::Unreachable { plugin: plugin.entry.name.clone(), form: x.cell });
        }
        if set.record(p, x.cell).is_none() && !copies.contains_key(&x.cell) {
            copies.insert(x.cell, plan_cell(world, set, p, x.cell, strings)?);
        }
        let id = ids.alloc().ok_or_else(|| Error::NoObjectIds(plugin.entry.name.clone()))?;
        let t = &x.transform;
        let mut f = vec![Field::new(Sig(*b"NAME"), rows[x.row].object.to_le_bytes().to_vec())];
        if (t.scale - 1.0).abs() > 1e-4 {
            f.push(Field::new(Sig(*b"XSCL"), t.scale.to_le_bytes().to_vec()));
        }
        f.push(Field::new(Sig(*b"DATA"), t.pos.iter().chain(&t.rot).flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()));
        let mut header = RecordHeader::new(Sig(*b"REFR"), id);
        header.vc_info = REGION_SYSTEM;
        refs.push((cell, Record::new(header, f)));
    }
    Ok(Edit { copies: copies.into_values().collect(), refs })
}

/// Put it in one history step: undo removes everything placed at once.
pub fn apply(history: &mut History, plugin: &mut Plugin, edit: Edit) -> Result<()> {
    let own = !history.is_open();
    history.begin(pick("Place Region Objects", "Расстановка объектов региона"));
    let go = |history: &mut History, plugin: &mut Plugin| -> Result<()> {
        for c in edit.copies {
            apply_cell(history, plugin, c)?;
        }
        for (cell, r) in edit.refs {
            let id = r.form_id();
            history.insert_ref(plugin, cell, RefGroup::Temporary, r)?;
            history.reserve_id(plugin, id);
        }
        Ok(())
    };
    if let Err(e) = go(history, plugin) {
        if own {
            history.rollback(plugin);
        }
        return Err(e);
    }
    if own {
        history.commit();
    }
    Ok(())
}
