//! Calling Recast. Its axes have Y up, so game (x, y, z) → (x, z, −y): a rotation, the winding does not change.

use std::collections::HashMap;

use glam::{UVec3, Vec3, Vec3A};
use openck_lang::pick;
use openck_world::collision::Soup;
use rerecast::{
    Aabb3d, AreaType, BuildContoursFlags, CompactHeightfield, HeightfieldBuilder, TriMesh,
};

use crate::{Area, Error, Mesh, Params, Result};

const CELL: f32 = 4096.0;
/// Extra exterior collision margin beyond the radius in the current CK (from the CK code).
const CLIP_PAD: f32 = 64.0;
/// No more cells than this are built: memory.
const MAX_CELLS: usize = 36_000_000;

/// Build the mesh. `seeds` are where walking starts from ([`crate::seeds`]): whatever cannot be reached from them is
/// dropped. Empty means everything is built.
pub fn build(soup: &Soup, area: Area, seeds: &[[f32; 3]], p: &Params) -> Result<Mesh> {
    let range = |v: f32, lo: f32, hi: f32| v >= lo && v <= hi;
    if !range(p.cell, 1.0, 256.0) || !range(p.cell_height, 0.5, 64.0) {
        return Err(Error::Params(pick("cell: side 1…256, height 0.5…64", "клетка: сторона 1…256, высота 0,5…64")));
    }
    if !range(p.height, 1.0, 900.0)
        || !range(p.radius, 0.0, 512.0)
        || !range(p.climb, 0.0, 512.0)
        || !range(p.slope, 1.0, 89.0)
    {
        return Err(Error::Params(
            pick("height 1…900, margin and step 0…512, slope 1…89°", "высота 1…900, отступ и ступень 0…512, уклон 1…89°"),
        ));
    }
    if !range(p.error, 0.0, 64.0) || !range(p.off, 1.0, 1024.0) || !range(p.edge, 16.0, 4096.0) {
        return Err(Error::Params(
            pick("deviation of the outline 0…64, from the floor 1…1024, edge 16…4096",
                "отклонение контура 0…64, от пола 1…1024, ребро 16…4096"),
        ));
    }
    let Some((mesh, aabb, border)) = input(soup, area, p.cell, p.cell_height, p.radius, p.height, false)?
    else {
        return Ok(Mesh::default());
    };
    let params = *p;
    let seeds = seeds.to_vec();
    // The port has assertions inside: on broken data, an error rather than a program crash.
    std::panic::catch_unwind(move || run(mesh, aabb, border, &seeds, &params))
        .unwrap_or_else(|_| Err(Error::Recast(pick("internal error", "внутренняя ошибка").into())))
        .map(|mut m| {
            snap(&mut m, soup, p.cell_height * 4.0);
            manifold(&mut m);
            refine(&mut m, soup, p);
            m
        })
}

/// Triangles in Recast axes, field bounds and border width (for an exterior, the neighbouring cells).
fn input(
    soup: &Soup,
    area: Area,
    cell: f32,
    cell_height: f32,
    radius: f32,
    height: f32,
    clip: bool,
) -> Result<Option<(TriMesh, Aabb3d, u16)>> {
    let vx = |v: f32| (v / cell).ceil() as u16;
    let border = match area {
        Area::All => 0,
        Area::Cell { .. } if CELL % cell != 0.0 => {
            return Err(Error::Params(pick("4096 must be divisible by the cell", "4096 должно делиться на клетку")));
        }
        // The current CK: Recast has no border, collision has a "radius + 64" margin, the mesh is then cut at the cell
        // boundary.
        Area::Cell { .. } if clip => 0,
        Area::Cell { .. } => vx(radius) + 3,
    };
    let pad = if clip { radius + CLIP_PAD } else { f32::from(border) * cell };
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    if let Area::Cell { x, y } = area {
        for (k, c) in [x, y].into_iter().enumerate() {
            lo[k] = c as f32 * CELL - pad;
            hi[k] = (c + 1) as f32 * CELL + pad;
        }
    }
    let mut mesh = TriMesh::default();
    for t in &soup.triangles {
        if let Area::Cell { .. } = area {
            let out =
                (0..2).any(|k| t.iter().all(|v| v[k] < lo[k]) || t.iter().all(|v| v[k] > hi[k]));
            if out {
                continue;
            }
        }
        let n = mesh.vertices.len() as u32;
        for v in t {
            mesh.vertices.push(Vec3A::new(v[0], v[2], -v[1]));
            let from = if area == Area::All { 0 } else { 2 };
            for k in from..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        // Collision winding can be anything: the slope is taken by absolute value, flipping the normal up.
        let [a, b, c] = t.map(Vec3::from);
        let up = (b - a).cross(c - a).z >= 0.0;
        mesh.indices.push(if up {
            UVec3::new(n, n + 1, n + 2)
        } else {
            UVec3::new(n, n + 2, n + 1)
        });
        mesh.area_types.push(AreaType::NOT_WALKABLE);
    }
    if mesh.indices.is_empty() {
        return Ok(None);
    }
    // Headroom on top: otherwise the upper floor and bridges over gaps would end up outside the field.
    hi[2] += height;
    let (w, h) = (
        ((hi[0] - lo[0]) / cell) as usize,
        ((hi[1] - lo[1]) / cell) as usize,
    );
    if w == 0 || h == 0 {
        return Ok(None);
    }
    if w > 60_000 || h > 60_000 || w * h > MAX_CELLS || (hi[2] - lo[2]) / cell_height > 60_000.0 {
        return Err(Error::Size(w, h));
    }
    let aabb = Aabb3d {
        min: Vec3::new(lo[0], lo[2], -hi[1]),
        max: Vec3::new(hi[0], hi[2], -lo[1]),
    };
    Ok(Some((mesh, aabb, border)))
}

/// Build the mesh the way the CK does (Recast-Based Generation): no pruning of unreachable parts, no bridging of gaps
/// and no snapping to the floor.
pub fn build_ck(soup: &Soup, area: Area, s: &crate::ck::Settings) -> Result<Mesh> {
    s.check()?;
    let clip = s.version == crate::ck::Version::Current && s.finish.unwrap_or(true);
    let Some((mesh, aabb, border)) = input(soup, area, s.cell_size, s.cell_height, s.radius, 0.0, clip)?
    else {
        return Ok(Mesh::default());
    };
    let s = *s;
    let cell = match area {
        Area::All => None,
        Area::Cell { x, y } => Some((
            [x as f32 * CELL, y as f32 * CELL],
            [(x + 1) as f32 * CELL, (y + 1) as f32 * CELL],
        )),
    };
    // Buried triangles are pruned only by the current CK's cut along the cell.
    let ground = cell.filter(|_| clip).and_then(|(lo, _)| crate::finish::ground_of(soup, lo));
    std::panic::catch_unwind(move || crate::ck::run(mesh, aabb, border, &s, cell, ground))
        .unwrap_or_else(|_| Err(Error::Recast(pick("internal error", "внутренняя ошибка").into())))
        .map(|mut m| {
            manifold(&mut m);
            m
        })
}

fn run(
    mut mesh: TriMesh,
    aabb: Aabb3d,
    border: u16,
    seeds: &[[f32; 3]],
    p: &Params,
) -> Result<Mesh> {
    let e = |x: &dyn std::fmt::Display| Error::Recast(x.to_string());
    mesh.mark_walkable_triangles(p.slope.to_radians());
    let height = (p.height / p.cell_height).ceil() as u16;
    let climb = (p.climb / p.cell_height).floor() as u16;
    let radius = (p.radius / p.cell).ceil() as u16;
    let field = |mesh: &TriMesh, strict: bool| -> Result<CompactHeightfield> {
        let mut hf = HeightfieldBuilder {
            aabb,
            cell_size: p.cell,
            cell_height: p.cell_height,
        }
        .build()
        .map_err(|x| e(&x))?;
        hf.rasterize_triangles(mesh, climb).map_err(|x| e(&x))?;
        hf.filter_low_hanging_walkable_obstacles(climb);
        // A gap edge is a ledge: until gaps are bridged, ledges are not filtered.
        if strict {
            hf.filter_ledge_spans(height, climb);
        }
        hf.filter_walkable_low_height_spans(height);
        hf.into_compact(height, climb).map_err(|x| e(&x))
    };
    let span = (p.gap / p.cell).floor() as i32;
    if span > 0 {
        let c = field(&mesh, false)?;
        bridge(&c, &mut mesh, span, height, climb);
    }
    let mut c = field(&mesh, true)?;
    drop(mesh);
    let mut tight = p.tight.map(|r| (c.clone(), (r / p.cell).ceil() as u16));
    c.erode_walkable_area(radius);
    if let Some((t, r)) = tight.as_mut().filter(|t| t.1 < radius) {
        t.erode_walkable_area(*r);
        passages(&mut c, t, p.passage);
    }
    flood(&mut c, seeds, (p.island / (p.cell * p.cell)) as usize);
    c.build_distance_field();
    c.build_regions(border, p.min_region, p.merge_region)
        .map_err(|x| e(&x))?;
    let set = c.build_contours(p.error, 0, BuildContoursFlags::default());
    let m = set.into_polygon_mesh(3).map_err(|x| e(&x))?;
    Ok(mesh_of(&m))
}

/// A Recast mesh in game coordinates.
pub(crate) fn mesh_of(m: &rerecast::PolygonNavmesh) -> Mesh {
    let o = m.aabb.min;
    let vertices: Vec<[f32; 3]> = m
        .vertices
        .iter()
        .map(|v| {
            [
                o.x + f32::from(v.x) * m.cell_size,
                -(o.z + f32::from(v.z) * m.cell_size),
                o.y + f32::from(v.y) * m.cell_height,
            ]
        })
        .collect();
    let mut out = Mesh {
        vertices,
        triangles: Vec::new(),
    };
    for t in m.polygons() {
        let v: Vec<u16> = t.collect();
        let [a, b, c] = v[..] else { continue };
        let k = openck_world::navmesh::mesh::area2(
            out.vertices[a as usize],
            out.vertices[b as usize],
            out.vertices[c as usize],
        );
        if k != 0.0 {
            out.triangles
                .push(if k > 0.0 { [a, b, c] } else { [a, c, b] });
        }
    }
    out
}

/// How far a start point can be off the floor: a door's origin is in the middle of the doorway.
const REACH: f32 = 128.0;
const BELOW: f32 = 256.0;
const ABOVE: f32 = 64.0;

/// Bridge floor gaps narrower than `span` cells: in Bethesda interiors the tiles do not always meet, and a character
/// steps over such a gap. The space above the gap must be free, and its edges at the same height.
fn bridge(c: &CompactHeightfield, mesh: &mut TriMesh, span: i32, height: u16, climb: u16) {
    let walk = |i: usize| c.areas[i] != AreaType::NOT_WALKABLE;
    let inside =
        |x: i32, z: i32| x >= 0 && z >= 0 && x < i32::from(c.width) && z < i32::from(c.height);
    for z in 0..i32::from(c.height) {
        for x in 0..i32::from(c.width) {
            for i in c
                .cell_at(x as u16, z as u16)
                .index_range()
                .filter(|i| walk(*i))
            {
                let y = c.spans[i].y;
                // Directions 1 and 2 (forward along the axes): each gap is met once.
                for (dir, dx, dz) in [(1u8, 0, 1), (2, 1, 0)] {
                    if c.spans[i].con(dir).is_some() {
                        continue;
                    }
                    for k in 1..=span + 1 {
                        let (nx, nz) = (x + dx * k, z + dz * k);
                        if !inside(nx, nz) {
                            break;
                        }
                        let cell = c.cell_at(nx as u16, nz as u16);
                        let other = cell
                            .index_range()
                            .find(|n| c.spans[*n].y.abs_diff(y) <= climb && walk(*n));
                        if let Some(n) = other {
                            if k > 1 {
                                let o = c.aabb.min;
                                let at = |x: i32, y: u16, z: i32| {
                                    Vec3A::new(
                                        o.x + x as f32 * c.cell_size,
                                        o.y + f32::from(y) * c.cell_height - 0.1 * c.cell_height,
                                        o.z + z as f32 * c.cell_size,
                                    )
                                };
                                let (a, b) = (y, c.spans[n].y);
                                let (px, pz) = (dz, dx);
                                let q = [
                                    at(x + dx, a, z + dz),
                                    at(x + dx + px, a, z + dz + pz),
                                    at(nx, b, nz),
                                    at(nx + px, b, nz + pz),
                                ];
                                let f = mesh.vertices.len() as u32;
                                mesh.vertices.extend(q);
                                for t in
                                    [UVec3::new(f, f + 1, f + 2), UVec3::new(f + 1, f + 3, f + 2)]
                                {
                                    mesh.indices.push(t);
                                    mesh.area_types.push(AreaType::DEFAULT_WALKABLE);
                                }
                            }
                            break;
                        }
                        // The gap column must have clearance of a character's height above the edge floor: a wall is
                        // not a gap.
                        let open = cell.index_range().any(|n| {
                            let s = &c.spans[n];
                            s.y < y
                                && (s.height() == u8::MAX
                                    || u32::from(s.y) + u32::from(s.height())
                                        >= u32::from(y) + u32::from(height))
                        });
                        let empty = cell.index_range().is_empty();
                        if !open && !empty {
                            break;
                        }
                    }
                }
            }
        }
    }
}

/// Restore narrow passages: places passable with margin `tight` but not with the normal one. The rim along walls that
/// the
/// normal margin rightly removed is not restored: only pieces at least `least` cells away from what remains stay.
fn passages(c: &mut CompactHeightfield, tight: &CompactHeightfield, least: usize) {
    let mut at = vec![(0i32, 0i32); c.spans.len()];
    for z in 0..c.height {
        for x in 0..c.width {
            for i in c.cell_at(x, z).index_range() {
                at[i] = (i32::from(x), i32::from(z));
            }
        }
    }
    let near = |i: usize, c: &CompactHeightfield| -> Vec<usize> {
        let mut v = Vec::with_capacity(8);
        for dir in 0..4u8 {
            let Some(con) = c.spans[i].con(dir) else {
                continue;
            };
            let (x, z, n) = c.con_indices(at[i].0, at[i].1, dir, con);
            v.push(n);
            // Diagonally too: the Recast margin takes diagonals into account as well.
            let next = (dir + 1) % 4;
            if let Some(con) = c.spans[n].con(next) {
                v.push(c.con_indices(x, z, next, con).2);
            }
        }
        v
    };
    let wide: Vec<bool> = c
        .areas
        .iter()
        .map(|a| *a != AreaType::NOT_WALKABLE)
        .collect();
    let open: Vec<bool> = tight
        .areas
        .iter()
        .map(|a| *a != AreaType::NOT_WALKABLE)
        .collect();
    let rim: Vec<bool> = (0..wide.len())
        .map(|i| open[i] && !wide[i] && near(i, c).into_iter().any(|n| wide[n]))
        .collect();
    let mut seen = vec![false; wide.len()];
    let mut add = Vec::new();
    for i in 0..wide.len() {
        if !open[i] || wide[i] || rim[i] || seen[i] {
            continue;
        }
        let mut part = vec![i];
        seen[i] = true;
        let mut k = 0;
        while k < part.len() {
            for n in near(part[k], c) {
                if open[n] && !wide[n] && !rim[n] && !seen[n] {
                    seen[n] = true;
                    part.push(n);
                }
            }
            k += 1;
        }
        if part.len() >= least {
            // Together with the rim that connects the passage to the rest.
            let edge: Vec<usize> = part
                .iter()
                .flat_map(|p| near(*p, c))
                .filter(|n| rim[*n])
                .collect();
            add.extend(part);
            add.extend(edge);
        }
    }
    for i in add {
        c.areas[i] = tight.areas[i];
    }
}

/// Block everything that cannot be reached from the start points.
fn flood(c: &mut CompactHeightfield, seeds: &[[f32; 3]], least: usize) {
    if seeds.is_empty() {
        return;
    }
    let mut seen = vec![false; c.spans.len()];
    let mut stack = Vec::new();
    let mut parts: Vec<Vec<usize>> = Vec::new();
    for s in seeds {
        let (x, z) = (
            (s[0] - c.aabb.min.x) / c.cell_size,
            (-s[1] - c.aabb.min.z) / c.cell_size,
        );
        let r = (REACH / c.cell_size) as i32;
        let mut best: Option<(f32, usize, u16, u16)> = None;
        for dx in -r..=r {
            for dz in -r..=r {
                let (cx, cz) = ((x.floor() as i32).saturating_add(dx), (z.floor() as i32).saturating_add(dz));
                if cx < 0 || cz < 0 || cx >= i32::from(c.width) || cz >= i32::from(c.height) {
                    continue;
                }
                for i in c.cell_at(cx as u16, cz as u16).index_range() {
                    let up = c.aabb.min.y + f32::from(c.spans[i].y) * c.cell_height - s[2];
                    if c.areas[i] == AreaType::NOT_WALKABLE || !(-BELOW..=ABOVE).contains(&up) {
                        continue;
                    }
                    let d = ((dx * dx + dz * dz) as f32).sqrt() * c.cell_size + up.abs();
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, i, cx as u16, cz as u16));
                    }
                }
            }
        }
        if let Some((_, i, x, z)) = best
            && !seen[i]
        {
            seen[i] = true;
            let mut part = vec![i];
            stack.push((i, i32::from(x), i32::from(z)));
            while let Some((i, x, z)) = stack.pop() {
                for dir in 0..4 {
                    let Some(con) = c.spans[i].con(dir) else {
                        continue;
                    };
                    let (nx, nz, n) = c.con_indices(x, z, dir, con);
                    if !seen[n] && c.areas[n] != AreaType::NOT_WALKABLE {
                        seen[n] = true;
                        part.push(n);
                        stack.push((n, nx, nz));
                    }
                }
            }
            // An island the size of a tabletop: an item stood on furniture.
            parts.push(part);
        }
    }
    let big = parts.iter().map(Vec::len).max().unwrap_or(0);
    for part in parts.iter().filter(|p| p.len() < least.min(big)) {
        part.iter().for_each(|i| seen[*i] = false);
    }
    for (a, s) in c.areas.iter_mut().zip(seen) {
        if !s {
            *a = AreaType::NOT_WALKABLE;
        }
    }
}

/// Recast simplifies the contour only in plan, so on uneven floor edges hang in the air. Such edges are split
/// in half and the midpoint is put on the floor; both triangles of the edge are split together, so there are no
/// T-junctions.
fn refine(m: &mut Mesh, soup: &Soup, p: &Params) {
    for _ in 0..8 {
        let mut mid: HashMap<(u16, u16), Option<u16>> = HashMap::new();
        for t in m.triangles.clone() {
            for i in 0..3 {
                let k = (t[i].min(t[(i + 1) % 3]), t[i].max(t[(i + 1) % 3]));
                if mid.contains_key(&k) {
                    continue;
                }
                let (a, b) = (m.vertices[k.0 as usize], m.vertices[k.1 as usize]);
                let at = |s: f32| -> [f32; 3] { std::array::from_fn(|j| a[j] + (b[j] - a[j]) * s) };
                let length = (a[0] - b[0]).hypot(a[1] - b[1]);
                // Another floor level does not count as the floor; a long edge over a hill lifts further: a 50° slope
                // gives 0.6 of its length.
                let reach = (length * 0.6).max(160.0);
                let gap = |s: f32| soup.gap(at(s)).filter(|g| g.abs() <= reach).unwrap_or(0.0);
                let long = length >= p.edge;
                let off = long && [0.25, 0.5, 0.75].into_iter().any(|s| gap(s).abs() > p.off);
                let n = m.vertices.len();
                let v = (off && n < usize::from(u16::MAX)).then(|| {
                    let mut c = at(0.5);
                    c[2] -= gap(0.5);
                    m.vertices.push(c);
                    n as u16
                });
                mid.insert(k, v);
            }
        }
        if mid.values().all(Option::is_none) {
            return;
        }
        let mut out = Vec::with_capacity(m.triangles.len() * 2);
        for t in &m.triangles {
            let h: [Option<u16>; 3] =
                std::array::from_fn(|i| mid[&(t[i].min(t[(i + 1) % 3]), t[i].max(t[(i + 1) % 3]))]);
            match h {
                [None, None, None] => out.push(*t),
                [Some(x), Some(y), Some(z)] => {
                    out.extend([[t[0], x, z], [x, t[1], y], [z, y, t[2]], [x, y, z]])
                }
                _ => {
                    // Rotate so that the first edge is split and the last one is not.
                    let r = (0..3)
                        .find(|r| h[*r].is_some() && h[(*r + 2) % 3].is_none())
                        .unwrap();
                    let (a, b, c) = (t[r], t[(r + 1) % 3], t[(r + 2) % 3]);
                    let x = h[r].unwrap();
                    match h[(r + 1) % 3] {
                        None => out.extend([[a, x, c], [x, b, c]]),
                        Some(y) => out.extend([[x, b, y], [a, x, y], [a, y, c]]),
                    }
                }
            }
        }
        if out.len() > i16::MAX as usize {
            return;
        }
        m.triangles = out;
    }
}

/// At most two triangles share an edge, and they traverse it in opposite directions: NVNM cannot describe a third one.
pub(crate) fn manifold(m: &mut Mesh) {
    let mut seen = std::collections::HashSet::new();
    m.triangles.retain(|t| {
        let e: [(u16, u16); 3] = std::array::from_fn(|i| (t[i], t[(i + 1) % 3]));
        let ok = e.iter().all(|x| !seen.contains(x));
        if ok {
            seen.extend(e);
        }
        ok
    });
}

/// Put vertices on the nearest collision surface (Recast rounds the height to a cell).
fn snap(m: &mut Mesh, soup: &Soup, reach: f32) {
    for v in &mut m.vertices {
        if let Some(g) = soup.gap(*v).filter(|g| g.abs() <= reach) {
            v[2] -= g;
        }
    }
}
