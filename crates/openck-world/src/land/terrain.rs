//! World landscape across cells, and brushes.
//!
//! World points are numbered globally: `gx = x * 32 + col`, `gy = y * 32 + row` (x, y is the cell). A point
//! on a cell edge is in two LAND (on a corner, in four). A brush computes the new value once per
//! world point and writes it to every LAND that has the point, so the edges of neighbouring cells stay equal.
//! Vanilla heights are always multiples of 8 (the VHGT offset is an integer), so rounding to a step of 8 gives the same
//! value in all cells.
//!
//! [`Terrain`] takes LAND in the version the plugin sees: its own record or the master's. Textures of the layers are
//! global FormIDs in memory. Edits accumulate; [`Terrain::edits`] returns the new records in the plugin's numbering, and
//! [`apply_edits`] puts them into the plugin in one history step, together with copies of the cells and world if the
//! plugin does not have them, as the CK does.
//!
//! An editor that draws a stroke while the button is held keeps the loaded cells in a [`State`] between frames.

use std::collections::{BTreeSet, HashMap};

use openck_esp::{FormId, ObjectIds, Plugin, Record, RecordFlags, RecordHeader, RefGroup, Sig};
use openck_history::History;
use openck_lang::pick;
use openck_plugins::{GlobalId, PluginSet};
use crate::edit::{
    CellCopies, StringLookup, apply_cell, container_cell, copy_as_override, plan_cell,
    visible_version,
};
use crate::{CellKind, World};

use crate::land::format::{
    AlphaPoint, HEIGHT_STEP, Heights, Land, Layer, LayerHeader, POINTS, QUAD_SIDE, SIDE, SPACING,
    ck_step, flags,
};
use crate::land::normals::{self, Kernel};
use crate::land::{Error, Result};

/// Points per cell side without the shared one: the step of the global numbering.
const STEP: i32 = (SIDE - 1) as i32;
/// At most this many alpha layers (ATXT) per quadrant: that is the maximum in the set's data (54 thousand LAND); the
/// CK's
/// own limit is not verified ⚠.
pub const MAX_ALPHA_LAYERS: usize = 6;

/// The largest difference between neighbouring points that fits in VHGT (in steps of 8).
pub(super) const MAX_DELTA: i32 = 127;

/// What to fill a new LAND with. Points on the edges of neighbouring LAND always take their height.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fill {
    /// The world's default land height (WRLD DNAM), as the CK does: down to a step of 8. From the edges to it, the
    /// steepest slope that fits in VHGT.
    Default,
    /// The same with a given height.
    Flat(f32),
    /// Smoothly between the neighbours' edges (without neighbours, the default height).
    Blend,
}

/// What a brush does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    /// Raise (or lower, if negative) by this many units at the centre.
    Raise(f32),
    /// Smooth: the fraction of the way to the 3 × 3 neighbour average (0..1).
    Smooth(f32),
    /// Flatten to height `z` with strength 0..1.
    Flatten { z: f32, strength: f32 },
    /// Paint vertex colors (VCLR) with strength 0..1.
    Color { rgb: [u8; 3], strength: f32 },
    /// Paint with an LTEX texture (`GlobalId(0)` is the default texture) with strength 0..1.
    Paint { texture: GlobalId, strength: f32 },
}

/// A brush stroke.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stroke {
    /// Centre in world coordinates.
    pub center: [f32; 2],
    pub radius: f32,
    /// The fraction of the radius at full strength; beyond it, a linear falloff to zero at the edge.
    pub hardness: f32,
    pub op: Op,
}

impl Stroke {
    /// Weight of a point at distance `d` from the centre.
    pub fn weight(&self, d: f32) -> f32 {
        if d >= self.radius {
            return 0.0;
        }
        let inner = self.radius * self.hardness.clamp(0.0, 1.0);
        if d <= inner {
            1.0
        } else {
            1.0 - (d - inner) / (self.radius - inner)
        }
    }
}

/// A new version of a LAND for the plugin.
#[derive(Clone, Debug)]
pub struct LandEdit {
    /// The cell (global).
    pub cell: GlobalId,
    /// LAND in the plugin's numbering.
    pub land: FormId,
    pub record: Record,
    /// The cell in the plugin's numbering.
    pub cell_local: FormId,
    /// `true` means the record already exists in the plugin and is replaced; `false` means it is added to the cell.
    pub replace: bool,
    /// Copies of the cell and world that the plugin does not have.
    pub copies: CellCopies,
    /// The LAND was created: its FormID must be marked as used in HEDR.
    pub created: bool,
}

#[derive(Clone)]
struct Loaded {
    cell: GlobalId,
    land_id: GlobalId,
    /// As it is in `source`, or a new header.
    record: Record,
    /// Textures of the layers are global.
    land: Land,
    /// The plugin of the version; `None` if the LAND was created here.
    source: Option<usize>,
    dirty: bool,
}

/// The cells a [`Terrain`] has loaded, with their edits: it outlives the borrowed set.
#[derive(Clone, Default)]
pub struct State {
    cells: HashMap<(i32, i32), Option<Loaded>>,
    ids: Option<ObjectIds>,
}

/// The landscape of one world as plugin `p` sees it.
pub struct Terrain<'a> {
    world: &'a World,
    set: &'a PluginSet,
    p: usize,
    space: GlobalId,
    strings: Option<StringLookup<'a>>,
    pub kernel: Kernel,
    /// See everything loaded before the plugin, not only its masters.
    ahead: bool,
    state: State,
}

/// A global point → cells and its place in them (up to four).
fn places(gx: i32, gy: i32) -> Vec<((i32, i32), usize, usize)> {
    let mut xs = vec![(gx.div_euclid(STEP), gx.rem_euclid(STEP) as usize)];
    if xs[0].1 == 0 {
        xs.push((xs[0].0 - 1, STEP as usize));
    }
    let mut ys = vec![(gy.div_euclid(STEP), gy.rem_euclid(STEP) as usize)];
    if ys[0].1 == 0 {
        ys.push((ys[0].0 - 1, STEP as usize));
    }
    let mut out = Vec::new();
    for &(x, c) in &xs {
        for &(y, r) in &ys {
            out.push(((x, y), r, c));
        }
    }
    out
}

/// Quadrants and positions in them for a cell point.
fn quads(r: usize, c: usize) -> Vec<(u8, u16)> {
    let half = QUAD_SIDE - 1;
    let mut out = Vec::new();
    for (top, qr) in [(false, r), (true, r.wrapping_sub(half))] {
        if qr > half {
            continue;
        }
        for (right, qc) in [(false, c), (true, c.wrapping_sub(half))] {
            if qc > half {
                continue;
            }
            let q = top as u8 * 2 + right as u8;
            out.push((q, (qr * QUAD_SIDE + qc) as u16));
        }
    }
    out
}

impl<'a> Terrain<'a> {
    pub fn new(
        world: &'a World,
        set: &'a PluginSet,
        p: usize,
        space: GlobalId,
        strings: Option<StringLookup<'a>>,
    ) -> Terrain<'a> {
        Terrain {
            world,
            set,
            p,
            space,
            strings,
            kernel: normals::DEFAULT,
            ahead: false,
            state: State::default(),
        }
    }

    /// Go on with the cells loaded before. The plugin is taken to see everything loaded before it: the caller makes
    /// masters of the sources ([`Terrain::sources`]) before it asks for [`Terrain::edits`].
    pub fn resume(self, state: State) -> Terrain<'a> {
        Terrain { ahead: true, state, ..self }
    }

    pub fn into_state(self) -> State {
        self.state
    }

    /// The version of a form that is edited.
    fn version(&self, g: GlobalId) -> Option<usize> {
        if self.ahead {
            return self.set.chain(g).into_iter().rev().find(|q| *q <= self.p);
        }
        visible_version(self.set, self.p, g)
    }

    /// The forms the new records point at: the changed LAND, their cells, the world, the textures of their layers.
    pub fn sources(&self) -> BTreeSet<GlobalId> {
        let mut out = BTreeSet::new();
        for (x, y) in self.dirty() {
            let l = self.get(x, y).unwrap();
            out.extend([self.space, l.cell]);
            out.extend(l.source.map(|_| l.land_id));
            out.extend(l.land.layers.iter().map(|x| GlobalId(x.header().texture)).filter(|g| g.0 != 0));
        }
        out
    }

    fn local(&self, g: GlobalId) -> Result<FormId> {
        let unreachable = || crate::Error::Unreachable { plugin: self.set.plugins[self.p].entry.name.clone(), form: g };
        Ok(self.set.to_local(self.p, g).ok_or_else(unreachable)?)
    }

    fn load(&mut self, x: i32, y: i32) -> Result<()> {
        if self.state.cells.contains_key(&(x, y)) {
            return Ok(());
        }
        let loaded = (|| -> Result<Option<Loaded>> {
            let Some(cell) = self.world.cell_at(self.space, x, y) else {
                return Ok(None);
            };
            let Some(land_id) = self.world.land_of(cell) else {
                return Ok(None);
            };
            let Some(q) = self.version(land_id) else {
                return Ok(None);
            };
            let record = self.set.record(q, land_id).unwrap().clone();
            let mut land = Land::decode(&record.fields()?);
            for l in &mut land.layers {
                let h = l.header_mut();
                if h.texture != 0 {
                    h.texture = self.set.to_global(q, FormId(h.texture)).0;
                }
            }
            Ok(Some(Loaded {
                cell,
                land_id,
                record,
                land,
                source: Some(q),
                dirty: false,
            }))
        })()?;
        self.state.cells.insert((x, y), loaded);
        Ok(())
    }

    /// Load the cells the circle touches.
    fn load_around(&mut self, center: [f32; 2], radius: f32) -> Result<()> {
        let size = STEP as f32 * SPACING;
        let x0 = ((center[0] - radius) / size).floor() as i32 - 1;
        let x1 = ((center[0] + radius) / size).floor() as i32 + 1;
        let y0 = ((center[1] - radius) / size).floor() as i32 - 1;
        let y1 = ((center[1] + radius) / size).floor() as i32 + 1;
        for x in x0..=x1 {
            for y in y0..=y1 {
                self.load(x, y)?;
            }
        }
        Ok(())
    }

    fn get(&self, x: i32, y: i32) -> Option<&Loaded> {
        self.state.cells.get(&(x, y)).and_then(|c| c.as_ref())
    }

    /// Height of a world point (from loaded cells).
    pub fn height(&self, gx: i32, gy: i32) -> Option<f32> {
        places(gx, gy).into_iter().find_map(|((x, y), r, c)| {
            self.get(x, y)
                .and_then(|l| l.land.heights.as_ref())
                .map(|h| h.z(r, c))
        })
    }

    /// Height of a world point, loading the cell.
    pub fn height_load(&mut self, gx: i32, gy: i32) -> Result<Option<f32>> {
        for ((x, y), _, _) in places(gx, gy) {
            self.load(x, y)?;
        }
        Ok(self.height(gx, gy))
    }

    /// A cell's LAND as the plugin sees it (with edits).
    pub fn land(&mut self, x: i32, y: i32) -> Result<Option<&Land>> {
        self.load(x, y)?;
        Ok(self.get(x, y).map(|l| &l.land))
    }

    /// A loaded cell's LAND with its FormID.
    pub fn shown(&self, x: i32, y: i32) -> Option<(GlobalId, &Land)> {
        self.get(x, y).map(|l| (l.land_id, &l.land))
    }

    /// Exterior cells under the circle that have no LAND: the brush skips them until one is created.
    pub fn without_land(&mut self, center: [f32; 2], radius: f32) -> Result<Vec<(i32, i32)>> {
        self.load_around(center, radius)?;
        let size = STEP as f32 * SPACING;
        let near = |c: f32, i: i32| c.clamp(i as f32 * size, (i + 1) as f32 * size) - c;
        let mut out: Vec<(i32, i32)> = self
            .state
            .cells
            .iter()
            .filter(|((x, y), l)| {
                let (dx, dy) = (near(center[0], *x), near(center[1], *y));
                l.is_none()
                    && dx * dx + dy * dy < radius * radius
                    && self.world.cell_at(self.space, *x, *y).is_some()
            })
            .map(|(k, _)| *k)
            .collect();
        out.sort();
        Ok(out)
    }

    /// The world's default land height (WRLD DNAM), down to a step of 8, as the CK writes it.
    pub fn default_height(&self) -> Result<f32> {
        let Some(q) = self.version(self.space) else {
            return Ok(0.0);
        };
        let fields = self.set.record(q, self.space).unwrap().fields()?;
        let get = |s: &[u8; 4]| fields.iter().find(|f| f.sig.0 == *s).map(|f| &f.data[..]);
        // PNAM bit 0 is the parent's Use Land Data: such a world never has its own LAND.
        let parent = get(b"WNAM").is_some_and(|d| d.iter().any(|b| *b != 0));
        if parent && get(b"PNAM").is_some_and(|d| d.first().is_some_and(|b| b & 1 != 0)) {
            return Err(Error::ParentLand(self.space));
        }
        let z = get(b"DNAM")
            .and_then(|d| d.get(..4))
            .map_or(0.0, |d| f32::from_le_bytes(d.try_into().unwrap()));
        Ok(ck_step(z) as f32 * HEIGHT_STEP)
    }

    /// Create a LAND in a cell that has none. Contents as in an untouched CK LAND: DATA 0x19, VNML, VHGT.
    ///
    /// Points on shared edges take the height and normal of the neighbouring LAND; the neighbours themselves do not
    /// change.
    /// The FormID is handed out by the plugin; [`apply_edits`] marks it in HEDR.
    pub fn create(&mut self, x: i32, y: i32, fill: Fill) -> Result<GlobalId> {
        for dx in -1..=1 {
            for dy in -1..=1 {
                self.load(x + dx, y + dy)?;
            }
        }
        let cell = self.world.cell_at(self.space, x, y).ok_or(Error::NoCell {
            world: self.space,
            x,
            y,
        })?;
        if let Some(l) = self.get(x, y) {
            let land = l.land_id;
            return Err(Error::HasLand { x, y, land });
        }
        if let Some(land) = self.world.land_of(cell) {
            // A LAND exists, but in a plugin ours does not see: a second LAND in the cell is an error.
            return Err(Error::HasLand { x, y, land });
        }
        let plugin = &self.set.plugins[self.p];
        if self.version(cell).is_none() {
            return Err(Error::HiddenCell {
                plugin: plugin.entry.name.clone(),
                x,
                y,
            });
        }
        let default = self.default_height()?;
        let base = match fill {
            Fill::Flat(z) => ck_step(z) as f32 * HEIGHT_STEP,
            _ => default,
        };
        // Neighbour points: (row, column, height in steps).
        let mut edge: Vec<(i32, i32, i32)> = Vec::new();
        for r in 0..=STEP {
            for c in 0..=STEP {
                if (r % STEP == 0 || c % STEP == 0)
                    && let Some(z) = self.height(x * STEP + c, y * STEP + r)
                {
                    edge.push((r, c, (z / HEIGHT_STEP).round() as i32));
                }
            }
        }
        let mut heights = Heights::flat(base);
        let start = heights.offset as i32;
        for r in 0..=STEP {
            for c in 0..=STEP {
                let mut v = match fill {
                    Fill::Blend if !edge.is_empty() => {
                        // Average of the edges weighted by 1 / d²: at an edge, its height.
                        let (mut s, mut w) = (0.0f64, 0.0f64);
                        for &(er, ec, ez) in &edge {
                            let d2 = ((r - er).pow(2) + (c - ec).pow(2)).max(1) as f64;
                            s += ez as f64 / d2;
                            w += 1.0 / d2;
                        }
                        (s / w).round() as i32
                    }
                    _ => start,
                };
                // No steeper than the limit from any edge point.
                let (mut lo, mut hi) = (i32::MIN, i32::MAX);
                for &(er, ec, ez) in &edge {
                    let d = ((r - er).abs() + (c - ec).abs()) * MAX_DELTA;
                    lo = lo.max(ez - d);
                    hi = hi.min(ez + d);
                }
                if lo <= hi {
                    v = v.clamp(lo, hi);
                }
                if let Some(e) = edge.iter().find(|e| (e.0, e.1) == (r, c)) {
                    v = e.2;
                }
                heights.values[r as usize * SIDE + c as usize] = v - start;
            }
        }
        heights.normalize();
        // Check right away: the neighbours' edges may not fit in VHGT by themselves.
        heights.encode()?;
        // Neighbours' normals on shared edges.
        let mut vnml = vec![[0u8; 3]; POINTS];
        let mut known = vec![false; POINTS];
        for &(r, c, _) in &edge {
            for ((nx, ny), nr, nc) in places(x * STEP + c, y * STEP + r) {
                if let Some(n) = self.get(nx, ny).and_then(|l| l.land.normals.as_ref()) {
                    let i = r as usize * SIDE + c as usize;
                    vnml[i] = n[nr * SIDE + nc];
                    known[i] = true;
                    break;
                }
            }
        }
        let ids = self.state.ids.get_or_insert_with(|| plugin.plugin.object_ids());
        let id = ids
            .alloc()
            .ok_or_else(|| Error::NoObjectIds(plugin.entry.name.clone()))?;
        let land_id = self.set.to_global(self.p, id);
        let mut header = RecordHeader::new(Sig(*b"LAND"), id);
        header.flags.set(RecordFlags::COMPRESSED, true);
        let land = Land {
            // 0x8 is set in every LAND of the set, 0x10 is "normals computed" (NORMALS_DONE).
            flags: Some(0x19),
            heights: Some(heights),
            ..Land::default()
        };
        self.state.cells.insert(
            (x, y),
            Some(Loaded {
                cell,
                land_id,
                record: Record::new(header, Vec::new()),
                land,
                source: None,
                dirty: true,
            }),
        );
        let kernel = self.kernel;
        for r in 0..=STEP {
            for c in 0..=STEP {
                let i = r as usize * SIDE + c as usize;
                if !known[i] {
                    let n = normals::normal_for(kernel, x * STEP + c, y * STEP + r, |dr, dc| {
                        self.height(x * STEP + c + dc, y * STEP + r + dr)
                    });
                    vnml[i] = n.map(|v| v as u8);
                }
            }
        }
        if let Some(Some(l)) = self.state.cells.get_mut(&(x, y)) {
            l.land.normals = Some(vnml);
        }
        Ok(land_id)
    }

    /// World points in the circle: (gx, gy, weight).
    pub fn points(s: &Stroke) -> Vec<(i32, i32, f32)> {
        let r = s.radius;
        let gx0 = ((s.center[0] - r) / SPACING).floor() as i32;
        let gx1 = ((s.center[0] + r) / SPACING).ceil() as i32;
        let gy0 = ((s.center[1] - r) / SPACING).floor() as i32;
        let gy1 = ((s.center[1] + r) / SPACING).ceil() as i32;
        let mut out = Vec::new();
        for gx in gx0..=gx1 {
            for gy in gy0..=gy1 {
                let dx = gx as f32 * SPACING - s.center[0];
                let dy = gy as f32 * SPACING - s.center[1];
                let d = (dx * dx + dy * dy).sqrt();
                if d < r {
                    out.push((gx, gy, s.weight(d)));
                }
            }
        }
        out
    }

    /// Apply to a world point in all cells that have it.
    fn each_place(
        &mut self,
        gx: i32,
        gy: i32,
        mut f: impl FnMut(&mut Land, usize, usize) -> Result<bool>,
    ) -> Result<()> {
        for ((x, y), r, c) in places(gx, gy) {
            if let Some(Some(l)) = self.state.cells.get_mut(&(x, y))
                && f(&mut l.land, r, c)?
            {
                l.dirty = true;
            }
        }
        Ok(())
    }

    /// A brush stroke.
    pub fn stroke(&mut self, s: &Stroke) -> Result<()> {
        // Neighbouring cells, for smoothing and normals at the edges.
        self.load_around(s.center, s.radius + 2.0 * SPACING)?;
        self.apply(&Self::points(s), s.op)
    }

    /// The same on given world points: (gx, gy, weight), each once.
    pub fn apply(&mut self, pts: &[(i32, i32, f32)], op: Op) -> Result<()> {
        let near: BTreeSet<(i32, i32)> = pts
            .iter()
            .flat_map(|(gx, gy, _)| [(gx - 2, gy - 2), (gx + 2, gy - 2), (gx - 2, gy + 2), (gx + 2, gy + 2)])
            .map(|(gx, gy)| (gx.div_euclid(STEP), gy.div_euclid(STEP)))
            .collect();
        for (x, y) in near {
            self.load(x, y)?;
        }
        match op {
            Op::Raise(_) | Op::Smooth(_) | Op::Flatten { .. } => {
                let mut new = Vec::with_capacity(pts.len());
                for &(gx, gy, w) in pts {
                    let Some(z) = self.height(gx, gy) else {
                        continue;
                    };
                    let target = match op {
                        Op::Raise(a) => z + a * w,
                        Op::Smooth(k) => {
                            let mut sum = 0.0;
                            let mut n = 0.0;
                            for dx in -1..=1 {
                                for dy in -1..=1 {
                                    if let Some(v) = self.height(gx + dx, gy + dy) {
                                        sum += v;
                                        n += 1.0;
                                    }
                                }
                            }
                            z + (sum / n - z) * k.clamp(0.0, 1.0) * w
                        }
                        Op::Flatten { z: t, strength } => {
                            z + (t - z) * strength.clamp(0.0, 1.0) * w
                        }
                        _ => unreachable!(),
                    };
                    let q = (target / HEIGHT_STEP).round() * HEIGHT_STEP;
                    if q != z {
                        new.push((gx, gy, q));
                    }
                }
                self.put_heights(&new)?;
            }
            Op::Color { rgb, strength } => {
                for &(gx, gy, w) in pts {
                    let k = strength.clamp(0.0, 1.0) * w;
                    if k <= 0.0 {
                        continue;
                    }
                    self.each_place(gx, gy, |l, r, c| {
                        let colors = l.colors.get_or_insert_with(|| vec![[255; 3]; POINTS]);
                        let old = colors[r * SIDE + c];
                        let mut out = old;
                        for i in 0..3 {
                            out[i] =
                                (old[i] as f32 + (rgb[i] as f32 - old[i] as f32) * k).round() as u8;
                        }
                        colors[r * SIDE + c] = out;
                        let f = l.flags.get_or_insert(0);
                        *f |= flags::COLORS;
                        Ok(out != old)
                    })?;
                }
            }
            Op::Paint { texture, strength } => {
                if texture.0 != 0 && !self.ahead {
                    self.local(texture)?;
                }
                for &(gx, gy, w) in pts {
                    let k = strength.clamp(0.0, 1.0) * w;
                    if k <= 0.0 {
                        continue;
                    }
                    self.each_place(gx, gy, |l, r, c| {
                        let mut changed = false;
                        for (q, pos) in quads(r, c) {
                            changed |= paint(l, q, pos, texture.0, k)?;
                        }
                        if changed {
                            let f = l.flags.get_or_insert(0);
                            *f |= flags::LAYERS;
                        }
                        Ok(changed)
                    })?;
                }
            }
        }
        Ok(())
    }

    /// Put the look of the landscape `from` into the cell (x, y), `up` higher. A cell without a landscape gets one; the
    /// common points of the neighbours follow.
    pub fn paste(&mut self, x: i32, y: i32, from: &Land, up: f32) -> Result<()> {
        if self.land(x, y)?.is_none() {
            self.create(x, y, Fill::Default)?;
        }
        if let Some(l) = self.state.cells.get_mut(&(x, y)).and_then(Option::as_mut) {
            l.land.colors = from.colors.clone();
            l.land.layers = from.layers.clone();
            l.dirty = true;
        }
        let Some(h) = &from.heights else { return Ok(()) };
        let points: Vec<_> = (0..SIDE).flat_map(|r| (0..SIDE).map(move |c| (r, c))).map(|(r, c)| (x * STEP + c as i32, y * STEP + r as i32, h.z(r, c) + up)).collect();
        self.set_heights(&points)
    }

    /// The texture layers of a cell, the FormIDs global; a cell without a landscape stays so.
    pub fn set_layers(&mut self, x: i32, y: i32, layers: Vec<Layer>) {
        if let Some(l) = self.state.cells.get_mut(&(x, y)).and_then(Option::as_mut)
            && l.land.layers != layers
        {
            if !layers.is_empty() {
                *l.land.flags.get_or_insert(0) |= flags::LAYERS;
            }
            l.land.layers = layers;
            l.dirty = true;
        }
    }

    /// Set the heights of world points; a point without a landscape is left out.
    pub fn set_heights(&mut self, pts: &[(i32, i32, f32)]) -> Result<()> {
        // The normals of the points look one point further.
        let mut near: Vec<(i32, i32)> = pts
            .iter()
            .flat_map(|(gx, gy, _)| [(gx - 2, gy - 2), (gx + 2, gy - 2), (gx - 2, gy + 2), (gx + 2, gy + 2)])
            .map(|(gx, gy)| (gx.div_euclid(STEP), gy.div_euclid(STEP)))
            .collect();
        near.sort_unstable();
        near.dedup();
        for (x, y) in near {
            self.load(x, y)?;
        }
        let new: Vec<_> = pts
            .iter()
            .filter(|(gx, gy, z)| places(*gx, *gy).iter().any(|&((x, y), r, c)| {
                self.get(x, y).and_then(|l| l.land.heights.as_ref()).is_some_and(|h| h.z(r, c) != *z)
            }))
            .copied()
            .collect();
        self.put_heights(&new)
    }

    fn put_heights(&mut self, new: &[(i32, i32, f32)]) -> Result<()> {
        for &(gx, gy, z) in new {
            self.each_place(gx, gy, |l, r, c| {
                let Some(h) = l.heights.as_mut() else {
                    return Ok(false);
                };
                h.set_z(r, c, z);
                Ok(true)
            })?;
        }
        self.renormal(new)
    }

    /// Recompute the normals of the moved points and of those next to them (a 3 × 3 kernel).
    fn renormal(&mut self, moved: &[(i32, i32, f32)]) -> Result<()> {
        let mut pts: Vec<(i32, i32)> = moved
            .iter()
            .flat_map(|&(gx, gy, _)| (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| (gx + dx, gy + dy))))
            .collect();
        pts.sort_unstable();
        pts.dedup();
        let kernel = self.kernel;
        let mut new = Vec::with_capacity(pts.len());
        for (gx, gy) in pts {
            if self.height(gx, gy).is_none() {
                continue;
            }
            let n = normals::normal_for(kernel, gx, gy, |dr, dc| self.height(gx + dc, gy + dr));
            new.push((gx, gy, n.map(|v| v as u8)));
        }
        for (gx, gy, n) in new {
            self.each_place(gx, gy, |l, r, c| {
                let Some(v) = l.normals.as_mut() else {
                    return Ok(false);
                };
                let old = std::mem::replace(&mut v[r * SIDE + c], n);
                Ok(old != n)
            })?;
        }
        Ok(())
    }

    /// Recompute the normals of a whole cell; those on its sides are the neighbours' too.
    pub fn cell_normals(&mut self, x: i32, y: i32) -> Result<()> {
        for (dx, dy) in (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b))) {
            self.load(x + dx, y + dy)?;
        }
        // The points round each are taken with it.
        let inner: Vec<_> = (1..STEP).flat_map(|c| (1..STEP).map(move |r| (x * STEP + c, y * STEP + r, 0.0))).collect();
        self.renormal(&inner)
    }

    /// Changed cells (x, y).
    pub fn dirty(&self) -> BTreeSet<(i32, i32)> {
        self.state
            .cells
            .iter()
            .filter(|(_, l)| l.as_ref().is_some_and(|l| l.dirty))
            .map(|(k, _)| *k)
            .collect()
    }

    /// New LAND records for the changed cells.
    pub fn edits(&self) -> Result<Vec<LandEdit>> {
        let mut out = Vec::new();
        for k in self.dirty() {
            let l = self.get(k.0, k.1).unwrap();
            let mut land = l.land.clone();
            let mut record = match l.source {
                Some(q) if q != self.p => {
                    let copy = copy_as_override(self.set, q, self.p, &l.record, self.strings)?;
                    // The parts that are not parsed may have FormIDs too.
                    land.rest = Land::decode(&copy.fields()?).rest;
                    copy
                }
                _ => l.record.clone(),
            };
            if let Some(h) = land.heights.as_mut() {
                h.normalize();
            }
            for x in &mut land.layers {
                let h = x.header_mut();
                if h.texture != 0 {
                    h.texture = self.local(GlobalId(h.texture))?.0;
                }
            }
            record.set_fields(land.encode()?);
            let own = l.source == Some(self.p);
            let copies = if own {
                CellCopies::default()
            } else {
                plan_cell(self.world, self.set, self.p, l.cell, self.strings)?
            };
            out.push(LandEdit {
                cell: l.cell,
                land: self.local(l.land_id)?,
                record,
                cell_local: self.local(l.cell)?,
                replace: own,
                copies,
                created: l.source.is_none(),
            });
        }
        Ok(out)
    }

    /// The world whose cells are being edited.
    pub fn space(&self) -> GlobalId {
        self.space
    }
}

/// Paint a quadrant point with texture `tex` (0 means default) with strength `k`.
///
/// If it is the quadrant base (BTXT), all alpha layers at the point fade. Otherwise the texture's layer (a new one goes
/// on top of the others) gains opacity, and the layers above it fade.
fn paint(l: &mut Land, q: u8, pos: u16, tex: u32, k: f32) -> Result<bool> {
    let base = l
        .layers
        .iter()
        .find_map(|x| match x {
            Layer::Base(h) if h.quadrant == q => Some(h.texture),
            _ => None,
        })
        .unwrap_or(0);
    let mut changed = false;
    let fade = |a: &mut Vec<AlphaPoint>, by: f32| -> bool {
        let mut ch = false;
        for p in a.iter_mut().filter(|p| p.position == pos) {
            let o = quantize(p.opacity * (1.0 - by));
            ch |= o != p.opacity;
            p.opacity = o;
        }
        a.retain(|p| p.opacity >= 1.0 / 255.0 || p.position != pos);
        ch
    };
    let mine = if tex == base {
        None
    } else {
        let at = l
            .layers
            .iter()
            .position(|x| matches!(x, Layer::Alpha(h, _) if h.quadrant == q && h.texture == tex));
        Some(match at {
            Some(i) => l.layers[i].header().layer,
            None => {
                let used: Vec<i16> = l
                    .layers
                    .iter()
                    .filter(|x| matches!(x, Layer::Alpha(h, _) if h.quadrant == q))
                    .map(|x| x.header().layer)
                    .collect();
                if used.len() >= MAX_ALPHA_LAYERS {
                    return Ok(false);
                }
                let n = used.iter().copied().max().map_or(0, |m| m + 1);
                l.layers.push(Layer::Alpha(
                    LayerHeader {
                        texture: tex,
                        quadrant: q,
                        pad: 0,
                        layer: n,
                    },
                    Some(Vec::new()),
                ));
                changed = true;
                n
            }
        })
    };
    for x in l.layers.iter_mut() {
        let Layer::Alpha(h, a) = x else { continue };
        if h.quadrant != q {
            continue;
        }
        let a = a.get_or_insert_with(Vec::new);
        match mine {
            Some(m) if h.layer == m => match a.iter_mut().find(|p| p.position == pos) {
                Some(p) => {
                    let o = quantize(p.opacity + (1.0 - p.opacity) * k);
                    changed |= o != p.opacity;
                    p.opacity = o;
                }
                None => {
                    let at = a.partition_point(|p| p.position < pos);
                    a.insert(
                        at,
                        AlphaPoint {
                            position: pos,
                            pad: 0,
                            opacity: quantize(k),
                        },
                    );
                    changed = true;
                }
            },
            Some(m) if h.layer > m => changed |= fade(a, k),
            Some(_) => {}
            None => changed |= fade(a, k),
        }
    }
    Ok(changed)
}

/// Put the edits into the plugin in one history step (or inside an already open step).
pub fn apply_edits(history: &mut History, plugin: &mut Plugin, edits: Vec<LandEdit>) -> Result<()> {
    let own_step = !history.is_open();
    history.begin(pick("Edit Landscape", "Правка ландшафта"));
    let r = (|| -> Result<()> {
        for e in edits {
            if e.replace {
                history.replace(plugin, e.land, e.record)?;
                continue;
            }
            apply_cell(history, plugin, e.copies)?;
            history.insert_ref(plugin, e.cell_local, RefGroup::Temporary, e.record)?;
            if e.created {
                history.reserve_id(plugin, e.land);
            }
        }
        Ok(())
    })();
    if let Err(e) = r {
        if own_step {
            history.rollback(plugin);
        }
        return Err(e);
    }
    if own_step {
        history.commit();
    }
    Ok(())
}

/// The cell of a LAND in the plugin (to check where the record went).
pub fn land_cell(plugin: &Plugin, land: FormId) -> Option<FormId> {
    container_cell(plugin, land).map(|(c, _)| c)
}

/// The world and grid of a cell, if it is an exterior.
pub fn exterior_of(world: &World, cell: GlobalId) -> Option<(GlobalId, i32, i32)> {
    match world.cells.get(&cell)?.kind {
        CellKind::Exterior { world, x, y } => Some((world, x, y)),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn test_places(gx: i32, gy: i32) -> Vec<((i32, i32), usize, usize)> {
    places(gx, gy)
}

#[cfg(test)]
pub(crate) fn test_quads(r: usize, c: usize) -> Vec<(u8, u16)> {
    quads(r, c)
}

#[cfg(test)]
pub(crate) fn test_paint(l: &mut Land, q: u8, pos: u16, tex: u32, k: f32) -> bool {
    paint(l, q, pos, tex, k).unwrap()
}

/// The CK stores opacity in steps of 1/255 (docs/formats/land.md).
fn quantize(v: f32) -> f32 {
    (v * 255.0).round() / 255.0
}
