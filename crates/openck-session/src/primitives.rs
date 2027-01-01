//! Primitives of the Render Window: triggers, rooms, portals, occlusion and collision (docs/ck/render-window.md#примитивы).
//! The subrecords, colours and flags are those the CK writes, as they stand in the files of the game.

use openck_esp::{Field, FormId, Record, RecordHeader, Sig};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;
use openck_world::rooms::{PORTAL, ROOM};
use openck_world::transform::Mat3;
use openck_world::{Transform, ref_info};

use crate::folders::{find, u32_at};
use crate::place::ref_cell;
use crate::scene::{Primitive, primitive, put};
use crate::{Error, Result, Session, other};

/// Engine objects primitives are references to.
pub const MULTIBOUND: GlobalId = GlobalId(0x15);
pub const OCCLUSION: GlobalId = GlobalId(0x17);
pub const COLLISION: GlobalId = GlobalId(0x21);
pub const CURRENT: GlobalId = GlobalId(0xC4);

/// The number of the collision layer L_NAVCUT, by the references of Skyrim.esm.
const NAVCUT: u32 = 49;

/// Half the thickness of every plane.
pub const PLANE: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Shape {
    Box = 1,
    Sphere = 2,
    Plane = 3,
    Line = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrimitiveKind {
    /// Of an acoustic space (ASPC).
    Acoustic(GlobalId),
    /// Of an activator.
    Trigger(GlobalId),
    Multibound,
    Occlusion,
    Collision,
    /// Collision of the layer L_NAVCUT: it takes a hole out of the navmesh while the game runs.
    NavCut,
    Portal,
    Room,
    /// Of a sound marker (SOUN).
    Sound(GlobalId),
    /// A water current zone.
    Current,
}

impl PrimitiveKind {
    pub fn base(self) -> GlobalId {
        match self {
            PrimitiveKind::Acoustic(g) | PrimitiveKind::Trigger(g) | PrimitiveKind::Sound(g) => g,
            PrimitiveKind::Multibound => MULTIBOUND,
            PrimitiveKind::Occlusion => OCCLUSION,
            PrimitiveKind::Collision | PrimitiveKind::NavCut => COLLISION,
            PrimitiveKind::Portal => PORTAL,
            PrimitiveKind::Room => ROOM,
            PrimitiveKind::Current => CURRENT,
        }
    }

    /// The colour and the number after it, by the references of Skyrim.esm.
    fn look(self) -> ([f32; 3], f32) {
        match self {
            PrimitiveKind::Acoustic(_) => ([1.0, 0.2, 0.9], 0.15),
            PrimitiveKind::Trigger(_) => ([0.8, 0.3, 0.2], 0.15),
            PrimitiveKind::Occlusion => ([1.0; 3], 0.15),
            PrimitiveKind::Collision | PrimitiveKind::NavCut => ([1.0, 1.0, 0.0], 0.15),
            PrimitiveKind::Portal => ([0.0; 3], 0.25),
            // ⚠ No reference to a multibound has a primitive in the game: as a room.
            PrimitiveKind::Multibound | PrimitiveKind::Room => ([0.0, 0.5, 1.0], 0.2),
            PrimitiveKind::Sound(_) | PrimitiveKind::Current => ([1.0; 3], 1.0),
        }
    }

    fn sig(self) -> Option<Sig> {
        match self {
            PrimitiveKind::Acoustic(_) => Some(Sig(*b"ASPC")),
            PrimitiveKind::Trigger(_) => Some(Sig(*b"ACTI")),
            PrimitiveKind::Sound(_) => Some(Sig(*b"SOUN")),
            _ => None,
        }
    }

    /// The bounds are repeated in XMBO.
    fn bounded(self) -> bool {
        matches!(self, PrimitiveKind::Room | PrimitiveKind::Multibound)
    }
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// The sizes of a sphere are all as the first one: the CK makes them so whatever the file has.
pub(crate) fn round_sphere(data: &mut [u8]) {
    if u32_at(data, 28) == Some(Shape::Sphere as u32) {
        data.copy_within(..4, 4);
        data.copy_within(..4, 8);
    }
}

fn after(fields: &[Field], sig: &[u8; 4]) -> usize {
    fields.iter().position(|f| f.sig.0 == *sig).map_or(fields.len(), |i| i + 1)
}

fn times(m: &Mat3, v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (0..3).map(|k| m[i][k] * v[k]).sum())
}

/// The portal in the opening between two rooms: the common part of their walls, standing across the shorter way through
/// it. `None` if the rooms are turned otherwise than by quarters to each other, tilted, or do not meet.
pub fn portal_between(a: (&Transform, [f32; 3]), b: (&Transform, [f32; 3])) -> Option<(Transform, [f32; 3])> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let level = |t: &Transform| t.rot[0].abs() < 1e-3 && t.rot[1].abs() < 1e-3;
    if !level(a.0) || !level(b.0) {
        return None;
    }
    let turn = (b.0.rot[2] - a.0.rot[2]).rem_euclid(PI);
    let quarter = (turn - FRAC_PI_2).abs() < 1e-3;
    if !quarter && turn > 1e-3 && PI - turn > 1e-3 {
        return None;
    }
    // In the axes of the first room.
    let m = a.0.rotation();
    let back: Mat3 = std::array::from_fn(|i| std::array::from_fn(|k| m[k][i]));
    let at = times(&back, std::array::from_fn(|i| b.0.pos[i] - a.0.pos[i]));
    let half = if quarter { [b.1[1], b.1[0], b.1[2]] } else { b.1 };
    let lo: [f32; 3] = std::array::from_fn(|i| (-a.1[i]).max(at[i] - half[i]));
    let hi: [f32; 3] = std::array::from_fn(|i| a.1[i].min(at[i] + half[i]));
    // Rooms that only touch meet in a plane.
    if (0..3).any(|i| hi[i] < lo[i] - 0.5) || hi[2] - lo[2] < 1.0 {
        return None;
    }
    let size: [f32; 3] = std::array::from_fn(|i| (hi[i] - lo[i]).max(0.0));
    let along_y = size[1] > size[0];
    let wide = size[0].max(size[1]);
    if wide < 1.0 {
        return None;
    }
    let mut t = Transform { pos: [0.0; 3], rot: a.0.rot, scale: 1.0 };
    let middle = times(&m, std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5));
    t.pos = std::array::from_fn(|i| a.0.pos[i] + middle[i]);
    if along_y {
        t.rotate_world(2, FRAC_PI_2);
    }
    Some((t, [wide * 0.5, PLANE, size[2] * 0.5]))
}

impl Session {
    /// Put a new primitive with half sizes `half` into the open cell `cell`. A plane gets the thickness of all planes.
    pub fn place_primitive(&mut self, kind: PrimitiveKind, shape: Shape, half: [f32; 3], cell: GlobalId, t: Transform) -> Result<GlobalId> {
        self.build_world()?;
        self.placing(pick("New Primitive", "Новый примитив"), |s| s.new_primitive(kind, shape, half, cell, t))
    }

    fn new_primitive(&mut self, kind: PrimitiveKind, shape: Shape, mut half: [f32; 3], cell: GlobalId, t: Transform) -> Result<GlobalId> {
        let base = kind.base();
        let sig = self.shown(base).map(|(_, r)| r.sig());
        if let Some(want) = kind.sig()
            && sig != Some(want)
        {
            return other(tr!("{} is not {want}", "{} — не {want}", self.describe(base)));
        }
        if half.iter().any(|h| !h.is_finite() || *h <= 0.0) {
            return other(pick("the sizes of a primitive must be above zero", "размеры примитива должны быть больше нуля"));
        }
        match shape {
            Shape::Plane => half[1] = PLANE,
            Shape::Sphere => half = [half[0]; 3],
            _ => {}
        }
        let persistent = kind == PrimitiveKind::Room;
        self.masters_of(base)?;
        let to = ref_cell(self.world.as_ref().unwrap(), cell, t.pos, persistent)?;
        self.ensure_override(to)?;
        let id = self.local_of(base)?;
        let mut fields = vec![Field::new(Sig(*b"NAME"), id.to_le_bytes().to_vec())];
        if kind.bounded() {
            fields.push(Field::new(Sig(*b"XMBO"), floats(&half)));
        }
        let (color, last) = kind.look();
        let mut data = floats(&[half[0], half[1], half[2], color[0], color[1], color[2], last]);
        data.extend((shape as u32).to_le_bytes());
        fields.push(Field::new(Sig(*b"XPRM"), data));
        if kind == PrimitiveKind::NavCut {
            fields.push(Field::new(Sig(*b"XTRI"), NAVCUT.to_le_bytes().to_vec()));
        }
        let mut rec = Record::new(RecordHeader::new(Sig(*b"REFR"), FormId(0)), fields);
        openck_world::edit::set_transform(&mut rec, &t)?;
        Ok(self.insert_refs(vec![(rec, to, persistent)], None)?[0])
    }

    /// Change the size of a primitive and, if given, its place, in one undo step.
    pub fn resize_primitive(&mut self, g: GlobalId, half: [f32; 3], at: Option<Transform>) -> Result<()> {
        if half.iter().any(|h| !h.is_finite() || *h <= 0.0) {
            return other(pick("the sizes of a primitive must be above zero", "размеры примитива должны быть больше нуля"));
        }
        self.build_world()?;
        self.placing(pick("Primitive Size", "Размер примитива"), |s| {
            if let Some(t) = at {
                s.move_all(&[(g, t)])?;
            }
            s.edit_fields(&[g], |_, _, fields| {
                let Some(old) = find(fields, b"XPRM").filter(|f| f.data.len() >= 32) else {
                    return other(tr!("reference {g} has no primitive", "у ссылки {g} нет примитива"));
                };
                let mut data = old.data.to_vec();
                data[..12].copy_from_slice(&floats(&half));
                round_sphere(&mut data);
                put(fields, b"XPRM", data);
                if find(fields, b"XMBO").is_some() {
                    put(fields, b"XMBO", floats(&half));
                }
                Ok(())
            })
        })
    }

    /// The base of a reference as a room or a portal.
    fn is_engine(&self, g: GlobalId, base: GlobalId) -> bool {
        self.world.as_ref().and_then(|w| w.refs.get(&g)).is_some_and(|r| !r.deleted && r.base == Some(base))
    }

    pub fn primitive_of(&self, g: GlobalId) -> Option<Primitive> {
        let fields = self.shown(g)?.1.fields().ok()?;
        primitive(&find(&fields, b"XPRM")?.data)
    }

    pub fn is_room(&self, g: GlobalId) -> bool {
        self.is_engine(g, ROOM)
    }

    pub fn is_portal(&self, g: GlobalId) -> bool {
        self.is_engine(g, PORTAL)
    }

    fn portal_ends(&self, g: GlobalId) -> [Option<GlobalId>; 2] {
        let Some((p, rec)) = self.shown(g) else { return [None; 2] };
        let Ok(fields) = rec.fields() else { return [None; 2] };
        let d = find(&fields, b"XPOD").map(|f| f.data.to_vec()).unwrap_or_default();
        [0, 4].map(|i| u32_at(&d, i).filter(|x| *x != 0).map(|x| self.set.to_global(p, FormId(x))))
    }

    /// Set the two rooms of a portal; no rooms remove XPOD.
    fn set_portal(&mut self, portal: GlobalId, ends: [Option<GlobalId>; 2]) -> Result<()> {
        self.edit_fields(&[portal], |s, _, fields| {
            fields.retain(|f| f.sig.0 != *b"XPOD");
            if ends != [None; 2] {
                let mut data = Vec::new();
                for e in ends {
                    data.extend(e.map_or(Ok(0), |g| s.local_of(g))?.to_le_bytes());
                }
                fields.insert(after(fields, b"XPRM"), Field::new(Sig(*b"XPOD"), data));
            }
            Ok(())
        })
    }

    /// Link the selected portals to the selected rooms. A portal has two ends: a third room is refused.
    pub fn link_portals(&mut self, refs: &[GlobalId]) -> Result<()> {
        let (portals, rooms) = self.portals_and_rooms(refs)?;
        self.placing(pick("Link Portal to Room", "Связь портала с комнатой"), |s| {
            for p in portals {
                let mut ends = s.portal_ends(p);
                for r in &rooms {
                    if ends.contains(&Some(*r)) {
                        continue;
                    }
                    let Some(free) = ends.iter_mut().find(|e| e.is_none()) else {
                        return other(tr!("portal {p} is already linked to two rooms",
                            "портал {p} уже связан с двумя комнатами"));
                    };
                    *free = Some(*r);
                }
                s.set_portal(p, ends)?;
            }
            Ok(())
        })
    }

    /// Take the selected rooms off the selected portals; with no room selected, both ends.
    pub fn detach_portals(&mut self, refs: &[GlobalId]) -> Result<()> {
        self.build_world()?;
        let rooms: Vec<GlobalId> = refs.iter().copied().filter(|g| self.is_room(*g)).collect();
        let portals: Vec<GlobalId> = refs.iter().copied().filter(|g| self.is_portal(*g)).collect();
        if portals.is_empty() {
            return other(pick("select a portal", "выделите портал"));
        }
        self.placing(pick("Unlink Portal", "Отвязка портала"), |s| {
            for p in portals {
                let ends = s.portal_ends(p).map(|e| e.filter(|g| !rooms.is_empty() && !rooms.contains(g)));
                s.set_portal(p, ends)?;
            }
            Ok(())
        })
    }

    fn portals_and_rooms(&mut self, refs: &[GlobalId]) -> Result<(Vec<GlobalId>, Vec<GlobalId>)> {
        self.build_world()?;
        let portals: Vec<GlobalId> = refs.iter().copied().filter(|g| self.is_portal(*g)).collect();
        let rooms: Vec<GlobalId> = refs.iter().copied().filter(|g| self.is_room(*g)).collect();
        if portals.is_empty() || rooms.is_empty() || rooms.len() > 2 {
            return other(pick("select a portal and one or two rooms", "выделите портал и одну или две комнаты"));
        }
        Ok((portals, rooms))
    }

    /// A portal of the selected rooms: between two it is fitted, linked to both; for one it stands in the middle of the
    /// room with the size `half` and is linked to it.
    pub fn place_portal(&mut self, rooms: &[GlobalId], cell: GlobalId, half: [f32; 3]) -> Result<GlobalId> {
        self.build_world()?;
        let rooms: Vec<GlobalId> = rooms.iter().copied().filter(|g| self.is_room(*g)).collect();
        let known: Vec<(Transform, [f32; 3])> = rooms
            .iter()
            .filter_map(|g| {
                let at = self.world.as_ref()?.refs.get(g)?.transform;
                Some((at, self.primitive_of(*g)?.half))
            })
            .collect();
        let (t, half) = match &known[..] {
            [a] => (a.0, half),
            [a, b] => match portal_between((&a.0, a.1), (&b.0, b.1)) {
                Some(x) => x,
                None => return other(pick("the rooms do not touch, or the angle between them is not a quarter turn: a portal cannot stand between them",
                    "комнаты не соприкасаются или повёрнуты друг к другу не на четверть оборота — портал между ними не встанет")),
            },
            _ => return other(pick("select the room that needs a portal, or two rooms to put it between",
                "выделите комнату, в которой нужен портал, или две комнаты, между которыми он встанет")),
        };
        self.placing(pick("New Portal", "Новый портал"), |s| {
            let g = s.new_primitive(PrimitiveKind::Portal, Shape::Plane, half, cell, t)?;
            s.set_portal(g, [rooms.first().copied(), rooms.get(1).copied()])?;
            Ok(g)
        })
    }

    /// Join the rooms, every one with every other; if they already are, part them. `true` if joined.
    pub fn join_rooms(&mut self, refs: &[GlobalId]) -> Result<bool> {
        self.build_world()?;
        let rooms: Vec<GlobalId> = refs.iter().copied().filter(|g| self.is_room(*g)).collect();
        if rooms.len() < 2 {
            return other(pick("select at least two rooms", "выделите хотя бы две комнаты"));
        }
        let links: Vec<Vec<GlobalId>> = rooms.iter().map(|g| self.room_links(*g)).collect();
        let joined = rooms.iter().zip(&links).all(|(g, l)| rooms.iter().all(|x| x == g || l.contains(x)));
        self.placing(if joined { pick("Unlink Rooms", "Разделение комнат") } else { pick("Link Rooms", "Объединение комнат") }, |s| {
            for (g, old) in rooms.iter().zip(&links) {
                let mut now: Vec<GlobalId> = old.iter().copied().filter(|x| !rooms.contains(x)).collect();
                if !joined {
                    now.extend(rooms.iter().copied().filter(|x| x != g));
                }
                s.set_room_links(*g, &now)?;
            }
            Ok(!joined)
        })
    }

    fn room_links(&self, g: GlobalId) -> Vec<GlobalId> {
        let Some((p, rec)) = self.shown(g) else { return Vec::new() };
        let ids = rec.fields().unwrap_or_default();
        let ids = ids.iter().filter(|f| f.sig.0 == *b"XLRM").filter_map(|f| u32_at(&f.data, 0));
        ids.map(|x| self.set.to_global(p, FormId(x))).collect()
    }

    fn set_room_links(&mut self, g: GlobalId, links: &[GlobalId]) -> Result<()> {
        self.edit_fields(&[g], |s, _, fields| {
            let mut ids = links.iter().map(|x| s.local_of(*x)).collect::<Result<Vec<u32>>>()?;
            ids.sort_unstable();
            ids.dedup();
            let Ok(count) = u8::try_from(ids.len()) else { return other(pick("a room has 255 linked rooms at most",
                "у комнаты не больше 255 связанных комнат")) };
            let mut head = find(fields, b"XRMR").map(|f| f.data.to_vec()).unwrap_or_default();
            head.resize(head.len().max(4), 0);
            head[0] = count;
            // The lighting template and the image space of the room keep their places.
            let own: Vec<Field> = [*b"LNAM", *b"INAM"].iter().filter_map(|x| find(fields, x).cloned()).collect();
            fields.retain(|f| !matches!(&f.sig.0, b"XRMR" | b"LNAM" | b"INAM" | b"XLRM"));
            if count > 0 || !own.is_empty() || head[1] != 0 {
                let mut new = vec![Field::new(Sig(*b"XRMR"), head)];
                new.extend(own);
                new.extend(ids.iter().map(|x| Field::new(Sig(*b"XLRM"), x.to_le_bytes().to_vec())));
                let at = after(fields, b"XPRM");
                fields.splice(at..at, new);
            }
            Ok(())
        })
    }

    pub(crate) fn local_of(&self, g: GlobalId) -> Result<u32> {
        self.set.to_local(self.active, g).map(|x| x.0).ok_or_else(|| Error::Other(tr!("the active plugin does not see form {g}",
            "активный плагин не видит форму {g}")))
    }

    /// Change the subrecords of references in the active plugin, overriding them there first. Inside [`Session::placing`].
    pub(crate) fn edit_fields(
        &mut self,
        refs: &[GlobalId],
        mut f: impl FnMut(&Session, GlobalId, &mut Vec<Field>) -> Result<()>,
    ) -> Result<()> {
        let p = self.active;
        let mut new = Vec::new();
        for &g in refs {
            self.ensure_override(g)?;
            let Some(mut rec) = self.set.record(p, g).cloned() else { return other(tr!("reference {g} is not in the active plugin",
                "ссылки {g} нет в активном плагине")) };
            let mut fields = rec.fields()?;
            f(self, g, &mut fields)?;
            rec.set_fields(fields);
            let (cell, persistent) = self.world.as_ref().unwrap().refs.get(&g).map(|r| (r.cell, r.persistent)).unwrap();
            new.push((rec, cell, persistent));
        }
        self.edit_refs(|set, history, plugin| {
            let mut out = Vec::new();
            for (rec, cell, persistent) in new {
                out.push(ref_info(set, p, &rec, cell, persistent)?);
                history.replace(plugin, rec.header.form_id, rec)?;
            }
            Ok(out)
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pos: [f32; 3], z: f32) -> Transform {
        Transform { pos, rot: [0.0, 0.0, z], scale: 1.0 }
    }

    #[test]
    fn portals_between_rooms() {
        use std::f32::consts::FRAC_PI_2;
        let a = at([0.0; 3], 0.0);
        // To the east, lower and narrower: the wall between them is across X.
        let (t, half) = portal_between((&a, [100.0, 100.0, 50.0]), (&at([200.0, 20.0, -10.0], 0.0), [100.0, 60.0, 50.0])).unwrap();
        assert_eq!((t.pos, half), ([100.0, 20.0, -5.0], [60.0, PLANE, 45.0]));
        // The width of the portal goes along Y.
        let end = t.apply([1.0, 0.0, 0.0]);
        assert!((end[1] - t.pos[1]).abs() > 0.99);
        // A room turned by a quarter has its sides swapped.
        let q = portal_between((&a, [100.0, 100.0, 50.0]), (&at([200.0, 20.0, -10.0], FRAC_PI_2), [60.0, 100.0, 50.0])).unwrap();
        assert_eq!(q.1, half);
        assert!(portal_between((&a, [10.0; 3]), (&at([50.0, 0.0, 0.0], 0.0), [10.0; 3])).is_none());
        assert!(portal_between((&a, [10.0; 3]), (&at([20.0, 0.0, 0.0], 0.5), [10.0; 3])).is_none());
    }
}
