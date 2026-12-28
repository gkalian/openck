//! NPC head composition: which HDPTs go into the FaceGeom.
//!
//! The rule is from the CK code, checked against the FaceGeom of the test set (docs/formats/facegen.md#состав-головы).


use openck_esp::{Field, FormId, Record};
use openck_plugins::{GlobalId, PluginSet};

/// Head part type (`HDPT.PNAM`).
pub mod part_type {
    pub const MISC: u32 = 0;
    pub const FACE: u32 = 1;
    pub const EYES: u32 = 2;
    pub const HAIR: u32 = 3;
    pub const FACIAL_HAIR: u32 = 4;
    pub const SCAR: u32 = 5;
    pub const EYEBROWS: u32 = 6;
}

/// TRI kind of a head part (`HDPT.NAM0`).
pub mod tri_kind {
    pub const RACE: u32 = 0;
    pub const EXPRESSIONS: u32 = 1;
    pub const CHARGEN: u32 = 2;
}

const ACBS_FEMALE: u32 = 0x1;
const ACBS_CHARGEN_PRESET: u32 = 0x4;
const USE_TRAITS: u16 = 0x1;
const RACE_FACEGEN_HEAD: u32 = 0x2;
/// The player's base form: it has no FaceGen, the face is created in game.
const PLAYER: GlobalId = GlobalId(0x7);

pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().unwrap()))
}

pub(crate) fn text(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

pub(crate) fn find<'a>(fields: &'a [Field], sig: &[u8; 4]) -> Option<&'a [u8]> {
    fields.iter().find(|f| f.sig.0 == *sig).map(|f| &f.data[..])
}

/// The subrecord's FormID; zero means none.
pub(crate) fn form(set: &PluginSet, p: usize, b: &[u8]) -> Option<GlobalId> {
    let id = u32_at(b, 0)?;
    (id != 0).then(|| set.to_global(p, FormId(id)))
}

/// HDPT.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadPart {
    pub id: GlobalId,
    pub edid: String,
    /// Type; without PNAM it is [`part_type::MISC`].
    pub kind: u32,
    pub flags: u8,
    /// Model, path from `meshes`; empty means the part is invisible ("no scar", "bald").
    pub model: String,
    /// Extra parts (HNAM).
    pub extra: Vec<GlobalId>,
    /// TRI: kind ([`tri_kind`]) and path from `meshes`.
    pub tris: Vec<(u32, String)>,
}

impl HeadPart {
    pub fn read(set: &PluginSet, p: usize, rec: &Record) -> openck_esp::Result<HeadPart> {
        let f = rec.fields()?;
        let mut tris = Vec::new();
        let mut tri = None;
        for x in &f {
            match &x.sig.0 {
                b"NAM0" => tri = u32_at(&x.data, 0),
                b"NAM1" => {
                    if let Some(k) = tri.take() {
                        tris.push((k, text(&x.data)));
                    }
                }
                _ => {}
            }
        }
        Ok(HeadPart {
            id: set.to_global(p, rec.form_id()),
            edid: find(&f, b"EDID").map(text).unwrap_or_default(),
            kind: find(&f, b"PNAM").and_then(|b| u32_at(b, 0)).unwrap_or(0),
            flags: find(&f, b"DATA")
                .and_then(|b| b.first().copied())
                .unwrap_or(0),
            model: find(&f, b"MODL").map(text).unwrap_or_default(),
            extra: f
                .iter()
                .filter(|x| x.sig.0 == *b"HNAM")
                .filter_map(|x| form(set, p, &x.data))
                .collect(),
            tris,
        })
    }

    /// The winning HDPT; `None` means no such form, it is not an HDPT, or it cannot be read.
    pub fn load(set: &PluginSet, id: GlobalId) -> Option<HeadPart> {
        let (p, rec) = set.winner(id)?;
        if rec.sig().0 != *b"HDPT" {
            return None;
        }
        HeadPart::read(set, p, rec).ok()
    }
}

/// What is needed from RACE.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RaceHead {
    /// The FaceGen Head flag: heads of NPCs of this race are built from HDPTs.
    pub facegen: bool,
    /// Default parts: male and female.
    pub parts: [Vec<GlobalId>; 2],
}

impl RaceHead {
    pub fn read(set: &PluginSet, p: usize, rec: &Record) -> openck_esp::Result<RaceHead> {
        let f = rec.fields()?;
        let mut r = RaceHead {
            facegen: find(&f, b"DATA")
                .and_then(|b| u32_at(b, 32))
                .is_some_and(|x| x & RACE_FACEGEN_HEAD != 0),
            ..Default::default()
        };
        // MNAM and FNAM appear elsewhere in RACE too; the head data starts at NAM0.
        let mut head = false;
        let mut sex = 0;
        for x in &f {
            match &x.sig.0 {
                b"NAM0" => head = true,
                b"MNAM" if head => sex = 0,
                b"FNAM" if head => sex = 1,
                b"HEAD" => r.parts[sex].extend(form(set, p, &x.data)),
                _ => {}
            }
        }
        Ok(r)
    }

    pub fn load(set: &PluginSet, id: GlobalId) -> Option<RaceHead> {
        let (p, rec) = set.winner(id)?;
        if rec.sig().0 != *b"RACE" {
            return None;
        }
        RaceHead::read(set, p, rec).ok()
    }
}

/// What is needed from NPC_.
#[derive(Clone, Debug, PartialEq)]
pub struct NpcHead {
    pub id: GlobalId,
    pub edid: String,
    pub female: bool,
    /// A preset for character creation.
    pub chargen_preset: bool,
    /// Appearance from a template (Use Traits).
    pub traits_from_template: bool,
    pub race: Option<GlobalId>,
    /// PNAM in record order.
    pub parts: Vec<GlobalId>,
}

impl NpcHead {
    pub fn read(set: &PluginSet, p: usize, rec: &Record) -> openck_esp::Result<NpcHead> {
        let f = rec.fields()?;
        let acbs = find(&f, b"ACBS").unwrap_or(&[]);
        let flags = u32_at(acbs, 0).unwrap_or(0);
        let template = acbs
            .get(18..20)
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        Ok(NpcHead {
            id: set.to_global(p, rec.form_id()),
            edid: find(&f, b"EDID").map(text).unwrap_or_default(),
            female: flags & ACBS_FEMALE != 0,
            chargen_preset: flags & ACBS_CHARGEN_PRESET != 0,
            traits_from_template: template & USE_TRAITS != 0,
            race: find(&f, b"RNAM").and_then(|b| form(set, p, b)),
            parts: f
                .iter()
                .filter(|x| x.sig.0 == *b"PNAM")
                .filter_map(|x| form(set, p, &x.data))
                .collect(),
        })
    }

    /// Whether the NPC should have FaceGen.
    pub fn needs_facegen(&self, race: &RaceHead, head: &Head) -> bool {
        race.facegen
            && !self.traits_from_template
            && !self.chargen_preset
            && self.id != PLAYER
            && head.parts.iter().any(|h| h.kind == part_type::FACE)
    }
}

/// A built head.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    /// Parts together with extra parts, without repeats; including those without a model.
    pub parts: Vec<HeadPart>,
    /// References to parts that are not in the set (or are not HDPTs).
    pub missing: Vec<GlobalId>,
    /// NPC parts that are unused: the slot is taken by another part of the same type.
    pub ignored: Vec<GlobalId>,
}

impl Head {
    /// Names of parts visible in the FaceGeom (the part has a model), in alphabetical order.
    pub fn shape_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .parts
            .iter()
            .filter(|h| !h.model.is_empty())
            .map(|h| h.edid.clone())
            .collect();
        v.sort();
        v
    }
}

/// Build an NPC head by the CK rule (from the CK code, 2026-12-03): NPC parts in record order, then race parts; each
/// part is
/// followed right away by its extra parts (`HNAM`), recursively. A part is taken if its type has not been seen yet;
/// "misc"
/// and scars always. This applies to extra parts and race parts alike: a type taken by an NPC extra part is not taken
/// from
/// the race. Of repeats, the first stays. Extra parts are traversed from the end of the record, as the current CK does
/// after loading a master ([`crate::geom::file_order`]); `parts` is in traversal order.
pub fn head_of(set: &PluginSet, npc: &NpcHead, race: &RaceHead) -> Head {
    let mut head = Head::default();
    let mut missing = Vec::new();
    head.parts = walk(set, npc, race, false, &mut missing);
    head.ignored = npc
        .parts
        .iter()
        .filter(|id| !missing.contains(id) && head.parts.iter().all(|h| h.id != **id))
        .copied()
        .collect();
    head.ignored.dedup();
    missing.sort();
    missing.dedup();
    head.missing = missing;
    head
}

/// Head part traversal as the CK does it ([`head_of`]). `as_saved` means extra parts in record order. Parts not found
/// are
/// skipped and go to `missing`.
pub(crate) fn walk(
    set: &PluginSet,
    npc: &NpcHead,
    race: &RaceHead,
    as_saved: bool,
    missing: &mut Vec<GlobalId>,
) -> Vec<HeadPart> {
    struct Walk<'a> {
        set: &'a PluginSet,
        as_saved: bool,
        kinds: u32,
        path: Vec<GlobalId>,
        out: Vec<HeadPart>,
        missing: &'a mut Vec<GlobalId>,
    }
    impl Walk<'_> {
        fn visit(&mut self, id: GlobalId) {
            let Some(h) = HeadPart::load(self.set, id) else {
                self.missing.push(id);
                return;
            };
            let bit = 1u32 << (h.kind & 31);
            let multi = matches!(h.kind, part_type::MISC | part_type::SCAR);
            // A cycle in HNAM: in the CK a repeated "misc" or scar would loop the traversal; we cut it.
            if (self.kinds & bit != 0 && !multi) || self.path.contains(&h.id) {
                return;
            }
            self.kinds |= bit;
            self.path.push(h.id);
            let mut extra = h.extra.clone();
            if !self.as_saved {
                extra.reverse();
            }
            if self.out.iter().all(|o| o.id != h.id) {
                self.out.push(h);
            }
            for e in extra {
                self.visit(e);
            }
            self.path.pop();
        }
    }
    let mut w = Walk {
        set,
        as_saved,
        kinds: 0,
        path: Vec::new(),
        out: Vec::new(),
        missing,
    };
    for id in npc.parts.iter().chain(&race.parts[npc.female as usize]) {
        w.visit(*id);
    }
    w.out
}
