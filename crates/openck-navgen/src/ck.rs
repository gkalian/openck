//! Generation as in the CK (NavMesh → Recast-Based Generation): the same parameters and the design of Recast of the
//! time
//! (2009–2010) it is built on. How it was found: docs/formats/navmesh.md#как-в-ck. Rasterization, contours and polygons
//! come from the `rerecast` port.
//!
//! The rules are in docs/formats/navmesh.md#по-коду-ck; the implementation is our own (ADR-0014).

use glam::{U16Vec3, Vec3};
use openck_lang::pick;
use rerecast::{
    Aabb3d, AreaType, BuildContoursFlags, CompactHeightfield, Contour, Heightfield,
    HeightfieldBuilder, RegionId, RegionVertexId, TriMesh,
};

use crate::{Error, Mesh, Result};

/// Whose Recast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Version {
    /// The one Skyrim navmeshes were built with (2011): reconstructed and checked against them.
    #[default]
    Skyrim,
    /// The current CK, from its code ⚠: there is no current CK output to compare with.
    Current,
}

/// CK dialog parameters. Defaults come from `CreationKitPrefs.ini`, `[recast]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub cell_size: f32,
    pub cell_height: f32,
    pub height: f32,
    /// In Bethesda's finished cells, more often 16.
    pub radius: f32,
    pub climb: f32,
    pub slope: f32,
    /// The minimum and merge regions: the side of a square in cells.
    pub min_region: u16,
    pub merge_region: u16,
    pub edge_length: f32,
    pub edge_error: f32,
    pub version: Version,
    /// Finishing after Recast (finish.rs, from the current CK code). `None` means as the version does: the current CK
    /// does it;
    /// whether the 2011 CK did is not established ⚠.
    pub finish: Option<bool>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            cell_size: 8.0,
            cell_height: 8.0,
            height: 128.0,
            radius: 32.0,
            climb: 32.0,
            slope: 45.0,
            min_region: 50,
            merge_region: 20,
            edge_length: 512.0,
            edge_error: 1.3,
            version: Version::Skyrim,
            finish: None,
        }
    }
}

impl Settings {
    /// From `CreationKitPrefs.ini` text: whatever is missing or unreadable takes the default.
    pub fn from_prefs(text: &str) -> Settings {
        let mut s = Settings::default();
        let mut here = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                here = line.eq_ignore_ascii_case("[recast]");
                continue;
            }
            let Some((k, v)) = line.split_once('=').filter(|_| here) else {
                continue;
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            let f = v.parse::<f32>().ok().filter(|x| x.is_finite());
            let n = v.parse::<u16>().ok();
            let set = |to: &mut f32| *to = f.unwrap_or(*to);
            match &k[..] {
                "frecastcellsize" => set(&mut s.cell_size),
                "frecastcellheight" => set(&mut s.cell_height),
                "frecastagentheight" => set(&mut s.height),
                "frecastagentradius" => set(&mut s.radius),
                "frecastagentmaxclimb" => set(&mut s.climb),
                "frecastagentmaxslope" => set(&mut s.slope),
                "frecastedgemaxlen" => set(&mut s.edge_length),
                "frecastedgemaxerror" => set(&mut s.edge_error),
                "urecastregionminsize" => s.min_region = n.unwrap_or(s.min_region),
                "urecastregionmergesize" => s.merge_region = n.unwrap_or(s.merge_region),
                _ => {}
            }
        }
        s
    }

    pub(crate) fn check(&self) -> Result<()> {
        let range = |v: f32, lo: f32, hi: f32| v >= lo && v <= hi;
        let ok = range(self.cell_size, 1.0, 256.0)
            && range(self.cell_height, 0.5, 64.0)
            && range(self.height, 1.0, 900.0)
            && range(self.radius, 0.0, 512.0)
            && range(self.climb, 0.0, 512.0)
            && range(self.slope, 1.0, 89.0)
            && range(self.edge_length, 0.0, 65_535.0)
            && range(self.edge_error, 0.0, 64.0)
            && self.min_region < 256
            && self.merge_region < 256;
        if ok {
            Ok(())
        } else {
            Err(Error::Params(pick("the Recast parameters are out of bounds", "параметры Recast вне пределов")))
        }
    }
}

pub(crate) fn run(
    mut mesh: TriMesh,
    aabb: Aabb3d,
    border: u16,
    s: &Settings,
    cell: Option<([f32; 2], [f32; 2])>,
    ground: Option<Vec<f32>>,
) -> Result<Mesh> {
    let e = |x: &dyn std::fmt::Display| Error::Recast(x.to_string());
    let height = (s.height / s.cell_height).ceil() as u16;
    let now = s.version == Version::Current;
    let climb = s.climb / s.cell_height;
    let climb = if now { climb.ceil() } else { climb.floor() } as u16;
    let radius = (s.radius / s.cell_size).ceil() as u16;
    mesh.mark_walkable_triangles(s.slope.to_radians());
    let mut hf = if now {
        field(&mesh, aabb, s)?
    } else {
        let mut hf = HeightfieldBuilder {
            aabb,
            cell_size: s.cell_size,
            cell_height: s.cell_height,
        }
        .build()
        .map_err(|x| e(&x))?;
        hf.rasterize_triangles(&mesh, climb).map_err(|x| e(&x))?;
        hf
    };
    drop(mesh);
    if now {
        ledges(&mut hf, i32::from(height), i32::from(climb));
    } else {
        ledges_2011(&mut hf, i32::from(height), i32::from(climb));
    }
    hf.filter_walkable_low_height_spans(height + 1);
    let mut c = hf.into_compact(height, climb).map_err(|x| e(&x))?;
    c.build_distance_field();
    Regions::new(&mut c, radius, now).build(
        border,
        usize::from(s.min_region).pow(2),
        usize::from(s.merge_region).pow(2),
    )?;
    // Contours are taken unsimplified and simplified by us.
    let mut set = c.build_contours(s.edge_error, 0, BuildContoursFlags::default());
    // The current CK measures length in cells.
    let limit = if now {
        s.edge_length as i64
    } else {
        (s.edge_length / s.cell_size) as i64
    };
    for k in &mut set.contours {
        let raw: Vec<_> = k.raw_vertices.clone();
        k.vertices = if raw.is_empty() {
            Vec::new()
        } else {
            simplify(&raw, s.edge_error, limit, now)
        };
    }
    set.contours.retain(|k| k.vertices.len() >= 3);
    merge_holes(&mut set.contours);
    set.contours.retain(|k| k.vertices.len() >= 3);
    // The current CK: polygons of up to 8 vertices, cut as a fan; then finishing (finish.rs).
    let finish = s.finish.unwrap_or(now);
    let m = set
        .into_polygon_mesh(if finish { 8 } else { 3 })
        .map_err(|x| e(&x))?;
    if !finish {
        return Ok(crate::build::mesh_of(&m));
    }
    let o = m.aabb.min;
    let polygons: Vec<Vec<[f32; 3]>> = m
        .polygons()
        .map(|p| {
            p.map(|v| m.vertices[usize::from(v)])
                .map(|v| {
                    [
                        o.x + f32::from(v.x) * m.cell_size,
                        -(o.z + f32::from(v.z) * m.cell_size),
                        o.y + f32::from(v.y) * m.cell_height,
                    ]
                })
                .collect()
        })
        .collect();
    let mut g = crate::finish::Gen::new(&polygons, cell);
    g.set_ground(ground);
    g.finish();
    Ok(g.mesh())
}

/// Columns. The walkability of a merged span is that of the highest of the merged ones, so walkable triangles are also
/// rasterized separately: a span is walkable if there is a span with the same top there.
fn field(mesh: &TriMesh, aabb: Aabb3d, s: &Settings) -> Result<Heightfield> {
    let e = |x: &dyn std::fmt::Display| Error::Recast(x.to_string());
    let build = || {
        HeightfieldBuilder {
            aabb,
            cell_size: s.cell_size,
            cell_height: s.cell_height,
        }
        .build()
        .map_err(|x| e(&x))
    };
    let (mut all, mut walk) = (build()?, build()?);
    for (t, area) in mesh.indices.iter().zip(&mesh.area_types) {
        let c = [
            mesh.vertices[t.x as usize],
            mesh.vertices[t.y as usize],
            mesh.vertices[t.z as usize],
        ];
        all.rasterize_triangle(c, AreaType::NOT_WALKABLE, 0)
            .map_err(|x| e(&x))?;
        if area.is_walkable() {
            walk.rasterize_triangle(c, *area, 0).map_err(|x| e(&x))?;
        }
    }
    for z in 0..all.height {
        for x in 0..all.width {
            let mut tops = Vec::new();
            let mut k = walk.span_key_at(x, z);
            while let Some(i) = k {
                tops.push(walk.span(i).max);
                k = walk.span(i).next;
            }
            let mut k = all.span_key_at(x, z);
            while let Some(i) = k {
                let span = all.span_mut(i);
                if tops.contains(&span.max) {
                    span.area = AreaType::DEFAULT_WALKABLE;
                }
                k = span.next;
            }
        }
    }
    Ok(all)
}

/// A ledge filter without a slope check.
fn ledges_2011(hf: &mut Heightfield, height: i32, climb: i32) {
    const TOP: i32 = u16::MAX as i32;
    for z in 0..hf.height {
        for x in 0..hf.width {
            let mut key = hf.span_key_at(x, z);
            while let Some(k) = key {
                let s = hf.span(k).clone();
                key = s.next;
                if !s.area.is_walkable() {
                    continue;
                }
                let bottom = i32::from(s.max);
                let top = s.next.map_or(TOP, |n| i32::from(hf.span(n).min));
                let mut lowest = TOP;
                for (dx, dz) in [(-1i32, 0i32), (0, 1), (1, 0), (0, -1)] {
                    let (nx, nz) = (i32::from(x) + dx, i32::from(z) + dz);
                    if nx < 0 || nz < 0 || nx >= i32::from(hf.width) || nz >= i32::from(hf.height) {
                        lowest = -climb - 1;
                        break;
                    }
                    let mut n = hf.span_at(nx as u16, nz as u16);
                    // Below the first span of a column there is empty space.
                    if top.min(n.map_or(TOP, |s| i32::from(s.min))) - bottom > height {
                        lowest = -climb - 1;
                        break;
                    }
                    while let Some(o) = n {
                        let (nb, nt) = (
                            i32::from(o.max),
                            o.next.map_or(TOP, |k| i32::from(hf.span(k).min)),
                        );
                        if top.min(nt) - bottom.max(nb) >= height {
                            lowest = lowest.min(nb - bottom);
                            if nb - bottom < -climb {
                                break;
                            }
                        }
                        n = o.next.map(|k| hf.span(k));
                    }
                }
                if lowest < -climb {
                    hf.span_mut(k).area = AreaType::NOT_WALKABLE;
                }
            }
        }
    }
}

/// The same in the current CK.
fn ledges(hf: &mut Heightfield, height: i32, climb: i32) {
    const TOP: i32 = u16::MAX as i32;
    for z in 0..hf.height {
        for x in 0..hf.width {
            let mut key = hf.span_key_at(x, z);
            while let Some(k) = key {
                let s = hf.span(k).clone();
                key = s.next;
                if !s.area.is_walkable() {
                    continue;
                }
                let bottom = i32::from(s.max);
                let top = s.next.map_or(TOP, |n| i32::from(hf.span(n).min));
                let mut lowest = TOP;
                for (dx, dz) in [(-1i32, 0i32), (0, 1), (1, 0), (0, -1)] {
                    let (nx, nz) = (i32::from(x) + dx, i32::from(z) + dz);
                    if nx < 0 || nz < 0 || nx >= i32::from(hf.width) || nz >= i32::from(hf.height) {
                        lowest = lowest.min(-climb - bottom);
                        continue;
                    }
                    let mut n = hf.span_at(nx as u16, nz as u16);
                    // Below the neighbour's first span: empty space one step below the bottom of the field.
                    if top.min(n.map_or(TOP, |s| i32::from(s.min))) - bottom.max(-climb) > height {
                        lowest = lowest.min(-climb - bottom);
                    }
                    while let Some(o) = n {
                        let (nb, nt) = (
                            i32::from(o.max),
                            o.next.map_or(TOP, |k| i32::from(hf.span(k).min)),
                        );
                        if top.min(nt) - bottom.max(nb) > height {
                            lowest = lowest.min(nb - bottom);
                        }
                        n = o.next.map(|k| hf.span(k));
                    }
                }
                if lowest < -climb {
                    hf.span_mut(k).area = AreaType::NOT_WALKABLE;
                }
            }
        }
    }
}

const DX: [i32; 4] = [-1, 0, 1, 0];
const DZ: [i32; 4] = [0, 1, 0, -1];
const BORDER: u16 = 0x8000;

#[derive(Clone, Default)]
struct Region {
    id: u16,
    spans: usize,
    remap: bool,
    /// Clearance of the cell the region started from.
    room: u8,
    /// Itself under itself (2011 only: the current CK does not check this).
    overlap: bool,
    around: Vec<u16>,
    floors: Vec<u16>,
}

impl Region {
    fn can_merge(&self, o: &Region) -> bool {
        self.room.abs_diff(o.room) <= 4
            && self.around.iter().filter(|c| **c == o.id).count() <= 1
            && !self.floors.contains(&o.id)
    }

    fn squeeze(&mut self) {
        let mut i = 0;
        while i < self.around.len() && self.around.len() > 1 {
            if self.around[i] == self.around[(i + 1) % self.around.len()] {
                self.around.remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn rename(&mut self, old: u16, new: u16) {
        let found = self.around.contains(&old);
        for c in self
            .around
            .iter_mut()
            .chain(&mut self.floors)
            .filter(|c| **c == old)
        {
            *c = new;
        }
        if found {
            self.squeeze();
        }
    }

    fn absorb(&mut self, o: &Region) -> bool {
        let (Some(a), Some(b)) = (
            self.around.iter().position(|c| *c == o.id),
            o.around.iter().position(|c| *c == self.id),
        ) else {
            return false;
        };
        let turn = |v: &[u16], from: usize| -> Vec<u16> {
            (1..v.len()).map(|i| v[(from + i) % v.len()]).collect()
        };
        self.around = [turn(&self.around, a), turn(&o.around, b)].concat();
        self.squeeze();
        for f in &o.floors {
            if !self.floors.contains(f) {
                self.floors.push(*f);
            }
        }
        self.spans += o.spans;
        true
    }
}

/// Region partitioning (watershed) of the old Recast.
struct Regions<'a> {
    c: &'a mut CompactHeightfield,
    radius: u16,
    reg: Vec<u16>,
    dist: Vec<u16>,
    /// The span's column.
    at: Vec<(i32, i32)>,
    /// Region clearance by number: the current CK also splits regions by it.
    rooms: Option<Vec<u8>>,
}

impl<'a> Regions<'a> {
    fn new(c: &'a mut CompactHeightfield, radius: u16, now: bool) -> Regions<'a> {
        let n = c.spans.len();
        let mut at = vec![(0, 0); n];
        for z in 0..c.height {
            for x in 0..c.width {
                for i in c.cell_at(x, z).index_range() {
                    at[i] = (i32::from(x), i32::from(z));
                }
            }
        }
        Regions {
            c,
            radius,
            reg: vec![0; n],
            dist: vec![0; n],
            at,
            rooms: now.then(|| vec![0]),
        }
    }

    fn next(&self, i: usize, dir: usize) -> Option<usize> {
        let con = self.c.spans[i].con(dir as u8)?;
        let (x, z) = (self.at[i].0 + DX[dir], self.at[i].1 + DZ[dir]);
        Some(self.c.cell_at(x as u16, z as u16).index() as usize + usize::from(con))
    }

    fn region(&self, i: Option<usize>) -> u16 {
        i.map_or(0, |i| self.reg[i])
    }

    fn build(&mut self, border: u16, least: usize, merge: usize) -> Result<()> {
        let n = self.c.spans.len();
        let floor = self.radius * 2;
        let iters = 4 + usize::from(self.radius) * 2;
        let mut id = 1u16;
        if border > 0 {
            let (w, h, b) = (
                i32::from(self.c.width),
                i32::from(self.c.height),
                i32::from(border),
            );
            let sides: [&dyn Fn(i32, i32) -> bool; 4] =
                [&|x, _| x < b, &|x, _| x >= w - b, &|_, z| z < b, &|_, z| {
                    z >= h - b
                }];
            for side in sides {
                for i in 0..n {
                    if side(self.at[i].0, self.at[i].1) && self.c.areas[i].is_walkable() {
                        self.reg[i] = id | BORDER;
                    }
                }
                id += 1;
            }
        }
        self.c.border_size = border;
        let mut level = (self.c.max_distance + 1) & !1;
        if self.rooms.is_some() {
            while level > floor {
                id = self.flood_level(level, floor, id)?;
                level = level.saturating_sub(2);
                self.expand(None, level);
            }
        } else {
            while level > floor {
                level = level.saturating_sub(2);
                self.expand(Some(iters), level);
                id = self.flood_level(level, floor, id)?;
            }
            self.expand(Some(iters * 8), floor);
        }
        self.c.max_region = RegionId(id);
        self.filter(id, least, merge);
        for (s, r) in self.c.spans.iter_mut().zip(&self.reg) {
            s.region = RegionId(*r);
        }
        Ok(())
    }

    fn flood_level(&mut self, level: u16, floor: u16, mut id: u16) -> Result<u16> {
        for i in 0..self.reg.len() {
            if self.c.dist[i] >= level
                && self.reg[i] == 0
                && self.c.areas[i].is_walkable()
                && self.flood(i, level.saturating_sub(2).max(floor), id)
            {
                id = id
                    .checked_add(1)
                    .filter(|x| *x < BORDER)
                    .ok_or_else(|| Error::Recast(pick("more than 32,767 areas", "областей больше 32 767").into()))?;
            }
        }
        Ok(id)
    }

    /// Region expansion: all cells of a step look at the state before it. `None` means until done.
    fn expand(&mut self, iters: Option<usize>, level: u16) {
        let mut list: Vec<usize> = (0..self.reg.len())
            .filter(|i| {
                self.c.dist[*i] >= level && self.reg[*i] == 0 && self.c.areas[*i].is_walkable()
            })
            .collect();
        let mut done = 0;
        while !list.is_empty() {
            let mut set = Vec::new();
            list.retain(|&i| {
                let (mut r, mut d) = (0, u16::MAX);
                for n in (0..4).filter_map(|k| self.next(i, k)) {
                    let q = self.reg[n];
                    if q != 0
                        && q & BORDER == 0
                        && self.fits(q, i)
                        && self.dist[n].saturating_add(2) < d
                    {
                        (r, d) = (q, self.dist[n].saturating_add(2));
                    }
                }
                if r != 0 {
                    set.push((i, r, d));
                }
                r == 0
            });
            if set.is_empty() {
                break;
            }
            for (i, r, d) in set {
                (self.reg[i], self.dist[i]) = (r, d);
            }
            done += 1;
            if level > 0 && iters.is_some_and(|n| done >= n) {
                break;
            }
        }
    }

    /// The cell's clearance is not greater than the region's.
    fn fits(&self, region: u16, i: usize) -> bool {
        self.rooms.as_ref().is_none_or(|r| {
            r.get(usize::from(region))
                .is_some_and(|r| self.c.spans[i].height() <= *r)
        })
    }

    fn flood(&mut self, from: usize, level: u16, id: u16) -> bool {
        let mut stack = vec![from];
        (self.reg[from], self.dist[from]) = (id, 0);
        if let Some(r) = &mut self.rooms {
            r.resize(usize::from(id) + 1, 0);
            r[usize::from(id)] = self.c.spans[from].height();
        }
        let mut any = false;
        while let Some(i) = stack.pop() {
            // Another region is already adjacent: the cell stays unowned.
            let alien = |r: u16| r != 0 && r & BORDER == 0 && r != id;
            let mut touched = false;
            for k in (0..4).filter(|_| self.rooms.is_none()) {
                let Some(a) = self.next(i, k) else { continue };
                if self.reg[a] & BORDER != 0 {
                    break;
                }
                if alien(self.reg[a])
                    || self
                        .next(a, (k + 1) & 3)
                        .is_some_and(|b| self.reg[b] != 0 && self.reg[b] != id)
                {
                    touched = true;
                    break;
                }
            }
            if touched {
                self.reg[i] = 0;
                continue;
            }
            any = true;
            for a in (0..4).filter_map(|k| self.next(i, k)).collect::<Vec<_>>() {
                if self.c.dist[a] >= level
                    && self.reg[a] == 0
                    && self.c.areas[a].is_walkable()
                    && self.fits(id, a)
                {
                    (self.reg[a], self.dist[a]) = (id, 0);
                    stack.push(a);
                }
            }
        }
        any
    }

    /// Neighbours along the region contour, in traversal order.
    fn walk(&self, mut i: usize, mut dir: usize) -> Vec<u16> {
        let start = (i, dir);
        let mut now = self.region(self.next(i, dir));
        let mut out = vec![now];
        for _ in 0..40_000 {
            let n = self.next(i, dir);
            let r = self.region(n);
            if r != self.reg[i] {
                if r != now {
                    now = r;
                    out.push(r);
                }
                dir = (dir + 1) & 3;
            } else {
                let Some(n) = n else { break };
                i = n;
                dir = (dir + 3) & 3;
            }
            if (i, dir) == start {
                break;
            }
        }
        let mut r = Region {
            around: out,
            ..Region::default()
        };
        r.squeeze();
        r.around
    }

    fn filter(&mut self, count: u16, least: usize, merge: usize) {
        let n = usize::from(count) + 1;
        let mut regs: Vec<Region> = (0..n)
            .map(|i| Region {
                id: i as u16,
                room: self
                    .rooms
                    .as_ref()
                    .and_then(|r| r.get(i).copied())
                    .unwrap_or(0),
                ..Region::default()
            })
            .collect();
        for z in 0..self.c.height {
            for x in 0..self.c.width {
                let range = self.c.cell_at(x, z).index_range();
                for i in range.clone() {
                    let r = usize::from(self.reg[i]);
                    if r == 0 || r >= n {
                        continue;
                    }
                    regs[r].spans += 1;
                    for j in range.clone().filter(|j| *j != i) {
                        let f = self.reg[j];
                        if f != 0 && usize::from(f) < n {
                            regs[r].overlap |= f == self.reg[i] && self.rooms.is_none();
                            if !regs[r].floors.contains(&f) {
                                regs[r].floors.push(f);
                            }
                        }
                    }
                    if regs[r].around.is_empty()
                        && let Some(d) =
                            (0..4).find(|d| self.region(self.next(i, *d)) != self.reg[i])
                    {
                        regs[r].around = self.walk(i, d);
                    }
                }
            }
        }
        for r in regs.iter_mut().skip(1) {
            if r.spans > 0 && r.spans < least && r.around[..] == [0] {
                r.spans = 0;
                r.id = 0;
            }
        }
        loop {
            let mut merged = false;
            for i in 1..n {
                let r = regs[i].clone();
                if r.id == 0
                    || r.overlap
                    || r.spans == 0
                    || r.spans > merge && r.around.contains(&0)
                {
                    continue;
                }
                let mut best = (usize::MAX, r.id);
                for c in r.around.iter().filter(|c| **c != 0 && **c & BORDER == 0) {
                    let m = &regs[usize::from(*c)];
                    if m.id != 0
                        && !m.overlap
                        && m.spans < best.0
                        && r.can_merge(m)
                        && m.can_merge(&r)
                    {
                        best = (m.spans, m.id);
                    }
                }
                if best.1 == r.id || !regs[usize::from(best.1)].absorb(&r) {
                    continue;
                }
                regs[i].spans = 0;
                regs[i].around.clear();
                for q in regs.iter_mut().skip(1).filter(|q| q.id != 0) {
                    if q.id == r.id {
                        q.id = best.1;
                    }
                    q.rename(r.id, best.1);
                }
                merged = true;
            }
            if !merged {
                break;
            }
        }
        // Consecutive numbers.
        for r in &mut regs {
            r.remap = r.id != 0;
        }
        let mut fresh = 0;
        for i in 0..n {
            if !regs[i].remap {
                continue;
            }
            let old = regs[i].id;
            fresh += 1;
            for q in regs[i..].iter_mut().filter(|q| q.remap && q.id == old) {
                q.id = fresh;
                q.remap = false;
            }
        }
        self.c.max_region = RegionId(fresh);
        for r in &mut self.reg {
            if *r & BORDER == 0 {
                *r = regs[usize::from(*r)].id;
            }
        }
    }
}

type Raw = (U16Vec3, RegionVertexId);

fn flat(p: U16Vec3) -> [i64; 2] {
    [i64::from(p.x), i64::from(p.z)]
}

/// Squared distance from a point to a segment in plan.
fn deviation(p: U16Vec3, a: U16Vec3, b: U16Vec3) -> f32 {
    let (p, a, b) = (p.as_vec3(), a.as_vec3(), b.as_vec3());
    let (dx, dz) = (b.x - a.x, b.z - a.z);
    let l = dx * dx + dz * dz;
    let t = if l > 0.0 {
        (((p.x - a.x) * dx + (p.z - a.z) * dz) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = Vec3::new(a.x + dx * t - p.x, 0.0, a.z + dz * t - p.z);
    q.x * q.x + q.z * q.z
}

fn simplify(raw: &[Raw], error: f32, limit: i64, now: bool) -> Vec<(U16Vec3, u32)> {
    let n = raw.len();
    let region = |i: usize| raw[i % n].1 & RegionVertexId::REGION_MASK;
    let mut keep: Vec<usize> = (0..n).filter(|i| region(*i) != region(i + 1)).collect();
    if keep.is_empty() {
        // Bottom-left and top-right; in the current CK, the last of the rightmost ones.
        let key = |i: &usize| (raw[*i].0.x, raw[*i].0.z);
        let right = if now {
            (0..n).max_by_key(|i| raw[*i].0.x)
        } else {
            (0..n).rev().max_by_key(key)
        };
        let (Some(a), Some(b)) = ((0..n).min_by_key(key), right) else {
            return Vec::new();
        };
        keep = vec![a, b];
    }
    let wall = |i: usize| region(i + 1) == RegionVertexId::NONE;
    let mut i = 0;
    while i < keep.len() && keep.len() <= n {
        let (a, b) = (keep[i], keep[(i + 1) % keep.len()]);
        let mut far = (0.0, None);
        if wall(a) {
            let mut k = (a + 1) % n;
            while k != b {
                let d = deviation(raw[k].0, raw[a].0, raw[b].0);
                if d > far.0 {
                    far = (d, Some(k));
                }
                k = (k + 1) % n;
            }
        }
        match far {
            (d, Some(k)) if d > error * error => keep.insert(i + 1, k),
            _ => i += 1,
        }
    }
    let mut i = 0;
    while limit > 0 && i < keep.len() {
        let (a, b) = (keep[i], keep[(i + 1) % keep.len()]);
        let d = [0, 1].map(|k| flat(raw[b].0)[k] - flat(raw[a].0)[k]);
        let steps = if b > a { b - a } else { b + n - a };
        if wall(a) && d[0] * d[0] + d[1] * d[1] > limit * limit && steps > 1 {
            keep.insert(i + 1, (a + steps / 2) % n);
        } else {
            i += 1;
        }
    }
    let mut out: Vec<(U16Vec3, u32)> = keep
        .iter()
        .map(|k| {
            (
                raw[*k].0,
                (region(k + 1) | raw[*k].1 & RegionVertexId::BORDER_VERTEX).bits(),
            )
        })
        .collect();
    let mut i = 0;
    while i < out.len() && out.len() > 1 {
        if flat(out[i].0) == flat(out[(i + 1) % out.len()].0) {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

fn area(v: &[(U16Vec3, u32)]) -> i64 {
    (0..v.len())
        .map(|i| {
            let (a, b) = (flat(v[i].0), flat(v[(i + 1) % v.len()].0));
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// Splice holes into the outer contour of the same region along the shortest bridge that crosses nothing.
fn merge_holes(list: &mut [Contour]) {
    let side = |a: [i64; 2], b: [i64; 2], p: [i64; 2]| {
        ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])).signum()
    };
    let cross = |a, b, c, d| side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0;
    // The sign of outer contours is that of the largest one.
    let Some(outer) = list
        .iter()
        .map(|c| area(&c.vertices))
        .max_by_key(|a| a.abs())
        .map(i64::signum)
    else {
        return;
    };
    let mut holes: Vec<usize> = (0..list.len())
        .filter(|i| area(&list[*i].vertices).signum() == -outer)
        .collect();
    holes.sort_by_key(|i| list[*i].vertices.iter().map(|v| (v.0.x, v.0.z)).min());
    for h in holes {
        let region = list[h].region;
        let hole = std::mem::take(&mut list[h].vertices);
        let Some(m) = (0..list.len())
            .find(|i| list[*i].region == region && area(&list[*i].vertices).signum() == outer)
        else {
            continue;
        };
        let out = &list[m].vertices;
        let mut pairs: Vec<(i64, usize, usize)> = Vec::with_capacity(out.len() * hole.len());
        for (i, a) in out.iter().enumerate() {
            for (j, b) in hole.iter().enumerate() {
                let (p, q) = (flat(a.0), flat(b.0));
                pairs.push(((p[0] - q[0]).pow(2) + (p[1] - q[1]).pow(2), i, j));
            }
        }
        pairs.sort_unstable();
        let free = |a: [i64; 2], b: [i64; 2]| {
            [out, &hole].iter().all(|r| {
                (0..r.len()).all(|k| !cross(a, b, flat(r[k].0), flat(r[(k + 1) % r.len()].0)))
            })
        };
        let Some((_, i, j)) = pairs
            .iter()
            .copied()
            .find(|(_, i, j)| free(flat(out[*i].0), flat(hole[*j].0)))
        else {
            continue;
        };
        let mut v: Vec<(U16Vec3, u32)> =
            (0..=out.len()).map(|k| out[(i + k) % out.len()]).collect();
        v.extend((0..=hole.len()).map(|k| hole[(j + k) % hole.len()]));
        list[m].vertices = v;
    }
}
