//! The built mesh goes into the plugin through [`Editor`].

use openck_world::collision::Soup;
use openck_world::navmesh::edit::{Edge, Editor};
use openck_plugins::{GlobalId, PluginSet};
use openck_world::World;
pub use openck_world::water::level as water;

use crate::seeds::teleport;
use crate::{Error, Mesh, Result, distance};

/// What came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Built {
    pub navmesh: GlobalId,
    pub triangles: usize,
    /// Doors linked and doors with no triangle nearby.
    pub doors: usize,
    pub lost_doors: usize,
    /// Triangles under water.
    pub water: usize,
    /// Triangles with cover, and ledges.
    pub cover: usize,
    pub ledges: usize,
    /// Portals to neighbouring cells.
    pub portals: usize,
}

/// A door is linked to a triangle no farther than this (in plan).
const DOOR_REACH: f32 = 128.0;

/// What to add to the mesh.
#[derive(Clone, Copy, Debug, Default)]
pub struct Extras<'a> {
    /// Collision: cover and ledges are computed from it. Without it there will be none.
    pub soup: Option<&'a Soup>,
    /// Place ledges: Bethesda has few of them, placed by hand.
    pub ledges: bool,
    /// The navmeshes of the cell stay, or the caller has emptied the one this takes the place of.
    pub beside: bool,
}

/// A new navmesh for the cell. If the cell already has a navmesh, it is an error: there is no replacement, so as not to
/// break others' links.
pub fn place(
    ed: &mut Editor,
    world: &World,
    set: &PluginSet,
    cell: GlobalId,
    m: &Mesh,
    x: Extras,
) -> Result<Built> {
    if !x.beside
        && let Some(n) = world
            .navmeshes_in(cell)
            .iter()
            .find(|n| !world.navmeshes[*n].deleted)
    {
        return Err(Error::Exists(*n));
    }
    if m.triangles.is_empty() {
        return Err(Error::Empty);
    }
    // Cover edges go to places 0 and 1, as in the CK.
    let mut turned = m.clone();
    if let Some(soup) = x.soup {
        crate::cover::split(&mut turned, soup);
        crate::cover::turn(&mut turned, soup);
    }
    let m = &turned;
    let id = ed.create(cell)?;
    for v in &m.vertices {
        ed.add_vertex(id, *v)?;
    }
    let level = water(world, set, cell);
    let mut out = Built {
        navmesh: id,
        triangles: m.triangles.len(),
        doors: 0,
        lost_doors: 0,
        water: 0,
        cover: 0,
        ledges: 0,
        portals: 0,
    };
    for (i, t) in m.triangles.iter().enumerate() {
        let t = ed.add_triangle(id, *t)?;
        if level.is_some_and(|w| m.corners(i).iter().all(|v| v[2] < w)) {
            ed.set_flags(id, t, openck_world::navmesh::nvnm::tri_flags::WATER, true)?;
            out.water += 1;
        }
    }
    let d = link_doors(ed, world, set, cell, &[id])?;
    (out.doors, out.lost_doors) = (d.linked, d.lost);
    if let Some(soup) = x.soup {
        let cover = crate::cover::cover(m, soup);
        out.cover = cover.iter().filter(|c| **c & 0xFFF != 0).count();
        ed.set_cover(id, &cover)?;
    }
    out.portals = ed.finalize(id)?.linked;
    // After portals: do not put a ledge on the cell edge.
    if let Some(soup) = x.soup.filter(|_| x.ledges) {
        for [high, low] in crate::cover::ledges(m, soup) {
            let e = |(triangle, edge)| Edge {
                navmesh: id,
                triangle,
                edge,
            };
            let g = ed.geometry(id)?;
            // Edge indices may have shifted: adding a triangle does not change the winding, it only rotates it.
            if g.is_free(high.0, high.1)
                && g.is_free(low.0, low.1)
                && g.triangles[high.0].vertices == m.triangles[high.0]
                && g.triangles[low.0].vertices == m.triangles[low.0]
            {
                ed.link(e(high), e(low), 2)?;
                out.ledges += 1;
            }
        }
    }
    Ok(out)
}

/// What [`link_doors`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Doors {
    pub linked: usize,
    /// Doors with no triangle nearby.
    pub lost: usize,
}

/// Link the teleport doors of a cell that no navmesh of `navmeshes` has yet to the nearest triangle of them: they are
/// used to walk between cells.
pub fn link_doors(ed: &mut Editor, world: &World, set: &PluginSet, cell: GlobalId, navmeshes: &[GlobalId]) -> Result<Doors> {
    let mut places = Vec::new();
    let mut have = std::collections::HashSet::new();
    for &n in navmeshes {
        let g = ed.geometry(n)?;
        have.extend(g.doors.iter().map(|d| d.door));
        for (t, x) in g.triangles.iter().enumerate().filter(|(_, x)| !g.degenerate(x)) {
            places.push((n, t, x.vertices.map(|v| g.vertices.get(usize::from(v)).copied().unwrap_or([f32::NAN; 3]))));
        }
    }
    let have: std::collections::HashSet<GlobalId> = have.into_iter().map(|d| ed.global_id(d)).collect();
    let mut out = Doors::default();
    for r in world.refs_in(cell) {
        let Some(i) = world.refs.get(&r).filter(|i| !i.deleted && i.sig.0 == *b"REFR" && !have.contains(&r)) else { continue };
        if teleport(set, r).is_none() {
            continue;
        }
        let near = places.iter().filter_map(|(n, t, c)| {
            let d = distance(*c, i.transform.pos);
            (d[0] <= DOOR_REACH && d[1] <= 256.0).then_some((d[0] + d[1], *n, *t))
        });
        match near.min_by(|a, b| a.0.total_cmp(&b.0)) {
            Some((_, n, t)) => {
                ed.add_door(n, t, r)?;
                out.linked += 1;
            }
            None => out.lost += 1,
        }
    }
    Ok(out)
}

/// Compute the cover of a navmesh anew. Its edges are not cut, unlike in [`place`]; ⚠ whether the CK's Find Cover Edges
/// cuts them is not known. Returns how many triangles have cover.
pub fn find_cover(ed: &mut Editor, id: GlobalId, soup: &Soup) -> Result<usize> {
    let mesh = |ed: &mut Editor| -> Result<(Mesh, Vec<usize>)> {
        let g = ed.geometry(id)?;
        let live: Vec<usize> = (0..g.triangles.len()).filter(|t| !g.degenerate(&g.triangles[*t])).collect();
        Ok((Mesh { vertices: g.vertices.clone(), triangles: live.iter().map(|t| g.triangles[*t].vertices).collect() }, live))
    };
    let (old, live) = mesh(ed)?;
    let mut turned = old.clone();
    crate::cover::turn(&mut turned, soup);
    for (i, t) in live.iter().enumerate() {
        let n = (0..3).find(|n| old.triangles[i][*n] == turned.triangles[i][0]).unwrap_or(0);
        if n > 0 {
            ed.rotate(id, *t, n)?;
        }
    }
    let mut all = vec![0; ed.geometry(id)?.triangles.len()];
    for (t, c) in live.iter().zip(crate::cover::cover(&turned, soup)) {
        all[*t] = c;
    }
    ed.set_cover(id, &all)?;
    Ok(all.iter().filter(|c| **c & 0xFFF != 0).count())
}
