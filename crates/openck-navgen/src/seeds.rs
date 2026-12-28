//! Where walking in a cell starts from.

use openck_world::collision::{Collider, Soup};
use openck_esp::FormId;
use openck_plugins::{GlobalId, PluginSet};
use openck_world::{CellKind, World};

use crate::{Area, Error, Result};

/// Engine markers placed on the floor: COCMarkerHeading, XMarkerHeading, XMarker.
const MARKERS: [GlobalId; 3] = [GlobalId(0x32), GlobalId(0x34), GlobalId(0x3B)];

/// Teleport arrival points (from the `XTEL` of doors on the other side), doors, actors, furniture and anything else
/// standing on the floor.
pub fn seeds(world: &World, set: &PluginSet, cell: GlobalId) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for id in world.refs_in(cell) {
        let Some(r) = world.refs.get(&id).filter(|r| !r.deleted && !r.disabled) else {
            continue;
        };
        // Furniture, chests and idle markers stand where people walk, and they are never on roofs.
        let floor = || {
            r.base
                .and_then(|b| set.winner(b))
                .is_some_and(|(_, b)| [*b"DOOR", *b"FURN", *b"CONT", *b"IDLM"].contains(&b.sig().0))
                || r.base.is_some_and(|b| MARKERS.contains(&b))
        };
        if r.sig.0 == *b"ACHR" || floor() {
            out.push(r.transform.pos);
        }
        // The door on the other side knows where it leads here.
        out.extend(
            teleport(set, id)
                .and_then(|(other, _)| teleport(set, other))
                .map(|(_, pos)| pos),
        );
    }
    out
}

/// The reference's `XTEL`: the door on the other side and the arrival point.
pub fn teleport(set: &PluginSet, id: GlobalId) -> Option<(GlobalId, [f32; 3])> {
    let (p, r) = set.winner(id)?;
    let f = r.fields().ok()?;
    let d = &f.iter().find(|f| f.sig.0 == *b"XTEL")?.data;
    let u = |at: usize| Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?));
    let pos = [u(4)?, u(8)?, u(12)?].map(f32::from_bits);
    pos.iter()
        .all(|x| x.is_finite())
        .then_some((set.to_global(p, FormId(u(0)?)), pos))
}

/// Cell collision (an exterior's with its neighbours), the area and start points: everything [`crate::build`] needs.
pub fn cell(
    col: &Collider,
    world: &World,
    set: &PluginSet,
    id: GlobalId,
) -> Result<(Soup, Area, Vec<[f32; 3]>)> {
    let kind = world.cells.get(&id).ok_or(Error::NoCell(id))?.kind;
    let (mut soup, mut rep) = col.cell(id)?;
    let mut start = seeds(world, set, id);
    let CellKind::Exterior { world: w, x, y } = kind else {
        return Ok((soup, Area::All, start));
    };
    for (dx, dy) in (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y))) {
        let Some(n) = world.cell_at(w, x + dx, y + dy).filter(|n| *n != id) else {
            continue;
        };
        col.add_refs(n, &mut soup, &mut rep)?;
        col.add_land(n, x + dx, y + dy, &mut soup)?;
    }
    // Outside, people walk on the ground: roofs and ledges that cannot be reached from it are not needed.
    for k in 0..256 {
        let p = [
            x as f32 * 4096.0 + 128.0 + (k % 16) as f32 * 256.0,
            y as f32 * 4096.0 + 128.0 + (k / 16) as f32 * 256.0,
        ];
        let land = soup
            .heights(p[0], p[1])
            .into_iter()
            .find(|(_, t)| soup.source[*t as usize].is_none());
        start.extend(land.map(|(z, _)| [p[0], p[1], z]));
    }
    Ok((soup, Area::Cell { x, y }, start))
}
