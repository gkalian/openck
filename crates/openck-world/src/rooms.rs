//! Interior rooms and portals (room bounds, portals): what the game draws from a room,
//! docs/formats/world.md#комнаты-и-порталы.

use std::collections::{BTreeMap, BTreeSet};

use openck_esp::FormId;
use openck_plugins::{GlobalId, PluginSet};

use crate::transform::Transform;
use crate::{World, u32_at};

/// Engine base objects.
pub const ROOM: GlobalId = GlobalId(0x1F);
pub const PORTAL: GlobalId = GlobalId(0x20);

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub id: GlobalId,
    /// Half extents (`XPRM`).
    pub half: [f32; 3],
    pub transform: Transform,
    /// Linked rooms (`XLRM`): visible from this one without a portal.
    pub linked: Vec<GlobalId>,
    /// The number of linked rooms written in `XRMR`.
    pub declared: u8,
    /// The room's own lighting (`LNAM`) and image space (`INAM`).
    pub lighting: Option<GlobalId>,
    pub image_space: Option<GlobalId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Portal {
    pub id: GlobalId,
    pub half: [f32; 3],
    pub transform: Transform,
    /// Two rooms (`XPOD`).
    pub rooms: [Option<GlobalId>; 2],
}

/// A cell's rooms and portals.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rooms {
    pub rooms: BTreeMap<GlobalId, Room>,
    pub portals: Vec<Portal>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// A portal without `XPOD`.
    Unlinked,
    /// A portal end is not a room of this cell (deleted, disabled, foreign).
    BadEnd(usize),
    /// Both ends are the same room.
    SameRoom,
    /// The portal does not touch the room at this end.
    Away(usize),
    /// `XRMR` promises a different number of linked rooms.
    Count { declared: u8, have: usize },
    /// A linked room is not a room of this cell.
    BadLink(GlobalId),
    /// A one-way link.
    OneWay(GlobalId),
    /// Neither portals nor links lead to the room, although there are several rooms.
    Isolated,
    /// `LNAM` is not an LGTM.
    BadLighting(GlobalId),
}

impl Room {
    /// Distance from a point to the room box (0 means inside).
    pub fn distance(&self, p: [f32; 3]) -> f32 {
        let q = local(&self.transform, p);
        (0..3).map(|i| (q[i].abs() - self.half[i]).max(0.0).powi(2)).sum::<f32>().sqrt()
    }
}

/// A world point in the reference's axes: the inverse rotation is the transposed matrix.
fn local(t: &Transform, p: [f32; 3]) -> [f32; 3] {
    let m = t.rotation();
    let d: [f32; 3] = std::array::from_fn(|i| p[i] - t.pos[i]);
    std::array::from_fn(|i| (0..3).map(|k| m[k][i] * d[k]).sum::<f32>() / t.scale.max(1e-6))
}

impl Rooms {
    pub fn of_cell(world: &World, set: &PluginSet, cell: GlobalId) -> Rooms {
        let mut out = Rooms::default();
        for id in world.refs_in(cell) {
            let Some(r) = world.refs.get(&id).filter(|r| !r.deleted && !r.disabled) else { continue };
            if r.base != Some(ROOM) && r.base != Some(PORTAL) {
                continue;
            }
            let Some((p, f)) = set.winner(id).and_then(|(p, rec)| Some((p, rec.fields().ok()?))) else { continue };
            let get = |s: &[u8; 4]| f.iter().find(|f| f.sig.0 == *s).map(|f| &f.data[..]);
            let link = |d: &[u8], at| u32_at(d, at).filter(|x| *x != 0).map(|x| set.to_global(p, FormId(x)));
            let prim = get(b"XPRM").unwrap_or(&[]);
            let half = std::array::from_fn(|i| u32_at(prim, 4 * i).map_or(0.0, f32::from_bits));
            if r.base == Some(PORTAL) {
                let d = get(b"XPOD").unwrap_or(&[]);
                out.portals.push(Portal { id, half, transform: r.transform, rooms: [link(d, 0), link(d, 4)] });
            } else {
                out.rooms.insert(id, Room {
                    id,
                    half,
                    transform: r.transform,
                    linked: f.iter().filter(|x| x.sig.0 == *b"XLRM").filter_map(|x| link(&x.data, 0)).collect(),
                    declared: get(b"XRMR").and_then(|d| d.first().copied()).unwrap_or(0),
                    lighting: get(b"LNAM").and_then(|d| link(d, 0)),
                    image_space: get(b"INAM").and_then(|d| link(d, 0)),
                });
            }
        }
        out.portals.sort_by_key(|p| p.id);
        out
    }

    /// Rooms directly visible from `room`: linked ones and those through portals.
    pub fn neighbours(&self, room: GlobalId) -> BTreeSet<GlobalId> {
        let mut out: BTreeSet<GlobalId> = BTreeSet::new();
        for r in self.rooms.values() {
            if r.id == room {
                out.extend(&r.linked);
            } else if r.linked.contains(&room) {
                out.insert(r.id);
            }
        }
        for p in &self.portals {
            if let [Some(a), Some(b)] = p.rooms {
                if a == room {
                    out.insert(b);
                } else if b == room {
                    out.insert(a);
                }
            }
        }
        out.remove(&room);
        out
    }

    /// The room of a point. For a point on a boundary or in several rooms, the nearest by centre.
    pub fn room_at(&self, p: [f32; 3]) -> Option<GlobalId> {
        let d = |r: &Room| (0..3).map(|i| (p[i] - r.transform.pos[i]).powi(2)).sum::<f32>();
        self.rooms.values().filter(|r| r.distance(p) == 0.0).min_by(|a, b| d(a).total_cmp(&d(b))).map(|r| r.id)
    }

    /// Findings: the reference and what is wrong.
    pub fn check(&self, set: &PluginSet) -> Vec<(GlobalId, Problem)> {
        let mut out = Vec::new();
        for p in &self.portals {
            if p.rooms == [None, None] {
                out.push((p.id, Problem::Unlinked));
                continue;
            }
            for (k, e) in p.rooms.iter().enumerate() {
                match e.and_then(|e| self.rooms.get(&e)) {
                    None => out.push((p.id, Problem::BadEnd(k))),
                    // A portal is a shield in an opening: its middle is no farther from the room than its own size.
                    Some(r) if r.distance(p.transform.pos) > p.half.iter().fold(64f32, |m, x| m.max(*x)) => {
                        out.push((p.id, Problem::Away(k)));
                    }
                    Some(_) => {}
                }
            }
            if p.rooms[0].is_some() && p.rooms[0] == p.rooms[1] {
                out.push((p.id, Problem::SameRoom));
            }
        }
        for r in self.rooms.values() {
            if usize::from(r.declared) != r.linked.len() {
                out.push((r.id, Problem::Count { declared: r.declared, have: r.linked.len() }));
            }
            for l in &r.linked {
                match self.rooms.get(l) {
                    None => out.push((r.id, Problem::BadLink(*l))),
                    Some(x) if !x.linked.contains(&r.id) => out.push((r.id, Problem::OneWay(*l))),
                    Some(_) => {}
                }
            }
            if self.rooms.len() > 1 && self.neighbours(r.id).is_empty() {
                out.push((r.id, Problem::Isolated));
            }
            if let Some(l) = r.lighting
                && set.winner(l).is_none_or(|(_, x)| x.sig().0 != *b"LGTM")
            {
                out.push((r.id, Problem::BadLighting(l)));
            }
        }
        out
    }
}
