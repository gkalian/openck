//! What an actor carries on it for its picture, and the body that shows a race or an outfit: rules of the CK's code
//! (docs/ck/form-windows.md#актёр).

use openck_esp::{Field, FormId, Record, RecordHeader, Sig};
use openck_lang::tr;
use openck_plugins::{GlobalId, PluginSet};

use crate::actor::{ActorLook, DEPTH, Fields, USE_ALL, byte, slots};
use crate::folders::{find, u32_at};
use crate::model::ModelRef;
use crate::{Form, Result, Session, other};

/// The actor that is in no plugin: the CK makes one like it to show a race.
const NOBODY: GlobalId = GlobalId(u32::MAX);
/// The weight of a new actor.
const WEIGHT: f32 = 50.0;
/// Kinds of weapons (the first byte of `DNAM`).
const BOW: usize = 7;
const STAFF: usize = 8;
const CROSSBOW: usize = 9;
/// Where a weapon of each kind hangs if its model does not say.
const BONES: [&str; 10] =
    ["", "WeaponSword", "WeaponDagger", "WeaponAxe", "WeaponMace", "WeaponBack", "WeaponBack", "WeaponBow", "", "WeaponBow"];
pub(crate) const QUIVER: &str = "QUIVER";
/// AMMO: it is an arrow, not a bolt.
const NOT_BOLT: u32 = 4;
/// The flags of RACE in its `DATA`.
const RACE_FLAGS: usize = 32;
const PLAYABLE: u32 = 1;

/// Fields of NPC_ and RACE the picture is made of. Edits of the others do not make it again.
const SEEN: [&[u8; 4]; 38] = [
    b"ACBS", b"RNAM", b"WNAM", b"DOFT", b"TPLT", b"CNTO", b"NAM6", b"NAM7", b"NAM9", b"NAMA", b"QNAM", b"PNAM", b"HCLF", b"FTST", b"TINI", b"TINC", b"TINV",
    b"TIAS", b"DNAM", b"ANAM", b"DATA", b"NAM0", b"NAM8", b"MNAM", b"FNAM", b"INDX", b"HEAD", b"TINT", b"TINP", b"TIND", b"DFTM", b"DFTF", b"KWDA", b"INAM", b"MODL",
    b"MPAI", b"MPAV", b"LVLO",
];

impl Form {
    /// The record of the form as it is being edited, with global FormIDs: it can be laid over the set.
    pub(crate) fn draft(&self) -> Result<Record> {
        let mut rec = Record::new(RecordHeader::new(self.sig, FormId(self.form.0)), Vec::new());
        rec.header.flags.0 = self.flags;
        self.value.write_to(&mut rec)?;
        Ok(rec)
    }

    /// What of the form as it is being edited its picture is made of.
    pub fn seen(&self) -> Vec<Field> {
        let mut f = self.draft().and_then(|r| Ok(r.fields()?)).unwrap_or_default();
        f.retain(|f| SEEN.contains(&&f.sig.0));
        f
    }
}

fn float(b: &[u8], at: usize) -> f32 {
    u32_at(b, at).map_or(0.0, f32::from_bits)
}

impl Session {
    /// Do something while the records are as the form has them, applied or not.
    pub fn with_draft<T>(&mut self, form: &Form, f: impl FnOnce(&mut Session) -> T) -> T {
        let laid = form.is_changed().then(|| form.draft().ok()).flatten().map(|r| self.set.lay(r));
        let out = f(self);
        if let Some(g) = laid {
            self.set.lift(g);
        }
        out
    }

    /// The forms an entry of an outfit or of a container gives. ⚠ Of a leveled list that does not give all, the first entry.
    pub(crate) fn given(&self, g: GlobalId, depth: usize, out: &mut Vec<GlobalId>) {
        let Some(f) = self.shown_fields(g).filter(|_| depth < DEPTH) else { return };
        if self.kind(g) != *b"LVLI" {
            return out.push(g);
        }
        let n = if byte(&f.1, b"LVLF", 0) & USE_ALL != 0 { usize::MAX } else { 1 };
        self.links_in(&f, b"LVLO", 4).into_iter().take(n).for_each(|g| self.given(g, depth + 1, out));
    }

    pub(crate) fn kind(&self, g: GlobalId) -> [u8; 4] {
        self.shown(g).map_or([0; 4], |r| r.1.sig().0)
    }

    /// The armor of an outfit.
    pub(crate) fn outfit_armor(&self, outfit: GlobalId) -> Vec<GlobalId> {
        let mut out = Vec::new();
        if let Some((p, o)) = self.shown_fields(outfit) {
            let all = find(&o, b"INAM").map(|f| f.data.to_vec()).unwrap_or_default();
            (0..all.len()).step_by(4).filter_map(|i| self.ref_in(p, &all, i)).for_each(|g| self.given(g, 0, &mut out));
        }
        out.retain(|g| self.kind(*g) == *b"ARMO");
        out
    }

    /// The weapons and arrows that lie in the inventory themselves: the CK's picture shows none from leveled lists.
    pub(crate) fn at_hand(&self, npc: &Fields) -> Vec<GlobalId> {
        self.links_in(npc, b"CNTO", 0).into_iter().filter(|g| [*b"WEAP", *b"AMMO"].contains(&self.kind(*g))).collect()
    }

    /// What is in the inventory of an actor.
    pub(crate) fn carried(&self, npc: &Fields) -> Vec<GlobalId> {
        let mut out = Vec::new();
        self.links_in(npc, b"CNTO", 0).into_iter().for_each(|g| self.given(g, 0, &mut out));
        out
    }

    /// Without an outfit the CK puts on the best armor of the inventory, slot by slot.
    pub(crate) fn best_armor(&self, items: &[GlobalId], race: GlobalId) -> Vec<GlobalId> {
        let armor = items.iter().filter(|g| self.kind(**g) == *b"ARMO");
        let fits = |f: &Fields| self.links_in(f, b"MODL", 0).into_iter().any(|a| self.addon_fits(a, race));
        let all: Vec<(GlobalId, u32, u32)> = armor
            .filter_map(|&g| {
                let f = self.shown_fields(g).filter(fits)?;
                Some((g, slots(&f.1), find(&f.1, b"DNAM").and_then(|d| u32_at(&d.data, 0)).unwrap_or(0)))
            })
            .collect();
        let mut out: Vec<(GlobalId, u32)> = Vec::new();
        for slot in 0..32 {
            // Of equal ones the first.
            let Some(&(g, bits, _)) = all.iter().rev().filter(|a| a.1 >> slot & 1 != 0).max_by_key(|a| a.2) else { continue };
            if out.iter().all(|o| o.0 != g) {
                out.retain(|o| o.1 & bits == 0);
                out.push((g, bits));
            }
        }
        out.into_iter().map(|o| o.0).collect()
    }

    /// What hangs on an actor: the strongest weapon but a staff, of equal ones of a kind the dearer. A bow comes with the best
    /// arrows. Children carry it too. The CK hangs one, whatever Geared Up Weapons says, unless its bDisableGearedUp is off.
    pub(crate) fn weapons(&self, items: &[GlobalId]) -> Vec<(GlobalId, &'static str)> {
        let mut best: [Option<(GlobalId, u16, u32)>; 10] = [None; 10];
        for &g in items.iter().filter(|g| self.kind(**g) == *b"WEAP") {
            let Some((_, f)) = self.shown_fields(g) else { continue };
            let kind = usize::from(byte(&f, b"DNAM", 0));
            let data = find(&f, b"DATA").map(|d| &d.data[..]).unwrap_or_default();
            let damage = data.get(8..10).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            let value = u32_at(data, 0).unwrap_or(0);
            if (1..best.len()).contains(&kind) && kind != STAFF && best[kind].is_none_or(|b| (damage, value) > (b.1, b.2)) {
                best[kind] = Some((g, damage, value));
            }
        }
        // Of equal ones the first kind.
        let Some((kind, g, _)) = best.iter().enumerate().rev().filter_map(|(k, b)| b.map(|b| (k, b.0, b.1))).max_by_key(|b| b.2) else {
            return Vec::new();
        };
        let mut out = vec![(g, BONES[kind])];
        if [BOW, CROSSBOW].contains(&kind) {
            out.extend(self.arrows(items, kind == CROSSBOW).map(|a| (a, QUIVER)));
        }
        out
    }

    fn arrows(&self, items: &[GlobalId], bolts: bool) -> Option<GlobalId> {
        let mut best: Option<(GlobalId, f32)> = None;
        for &g in items.iter().filter(|g| self.kind(**g) == *b"AMMO") {
            let Some((_, f)) = self.shown_fields(g) else { continue };
            let data = find(&f, b"DATA").map(|d| &d.data[..]).unwrap_or_default();
            let bolt = u32_at(data, 4).unwrap_or(0) & NOT_BOLT == 0;
            if bolt == bolts && best.is_none_or(|b| float(data, 8) > b.1) {
                best = Some((g, float(data, 8)));
            }
        }
        best.map(|b| b.0)
    }

    fn race_flags(&self, race: GlobalId) -> u32 {
        let f = self.shown_fields(race);
        f.and_then(|f| u32_at(&find(&f.1, b"DATA")?.data, RACE_FLAGS)).unwrap_or(0)
    }

    /// How a race looks. As in the CK, it is a new actor of the race: the head is made with the race's own morph and tints
    /// and no sliders, the body is bare.
    pub fn race_look(&mut self, race: GlobalId, female: bool, tag: u64) -> Result<ActorLook> {
        if self.kind(race) != *b"RACE" {
            return other(tr!("{race}: not a race", "{race}: не раса"));
        }
        Ok(self.nobody(race, female, None, race, tag))
    }

    /// How an outfit looks on somebody it is for. The CK has no such picture.
    pub fn outfit_look(&mut self, outfit: GlobalId, female: bool, tag: u64) -> Result<ActorLook> {
        if self.kind(outfit) != *b"OTFT" {
            return other(tr!("{outfit}: not an outfit", "{outfit}: не наряд"));
        }
        let armor = self.outfit_armor(outfit);
        let Some(race) = self.race_for(&armor) else { return other(tr!("{outfit}: there is no race it fits",
            "{outfit}: нет расы, которой он подходит")) };
        Ok(self.nobody(race, female, Some(outfit), outfit, tag))
    }

    /// The race most of the armor is for: a Nord, then the playable ones, then any.
    fn race_for(&mut self, armor: &[GlobalId]) -> Option<GlobalId> {
        let addons: Vec<Vec<GlobalId>> = armor.iter().filter_map(|a| Some(self.links_in(&self.shown_fields(*a)?, b"MODL", 0))).collect();
        let nord = self.form_typed(&[Sig(*b"RACE")], "NordRace");
        let all = self.forms_of(Sig(*b"RACE"));
        let score = |s: &Session, r: GlobalId| {
            let fit = addons.iter().filter(|a| a.iter().any(|a| s.addon_fits(*a, r))).count();
            (fit, Some(r) == nord, s.race_flags(r) & PLAYABLE != 0)
        };
        // Of equal ones the first.
        all.into_iter().rev().map(|r| (score(self, r), r)).max_by_key(|x| x.0).map(|x| x.1)
    }

    fn nobody(&mut self, race: GlobalId, female: bool, outfit: Option<GlobalId>, whose: GlobalId, tag: u64) -> ActorLook {
        let id = |g: GlobalId| g.0.to_le_bytes().to_vec();
        let mut acbs = vec![0; 24];
        acbs[0] = u8::from(female);
        let mut fields = vec![
            Field::new(Sig(*b"ACBS"), acbs),
            Field::new(Sig(*b"RNAM"), id(race)),
            Field::new(Sig(*b"NAM6"), 1f32.to_le_bytes().to_vec()),
            Field::new(Sig(*b"NAM7"), WEIGHT.to_le_bytes().to_vec()),
        ];
        fields.extend(outfit.map(|o| Field::new(Sig(*b"DOFT"), id(o))));
        let lay = |set: &mut PluginSet, f: &[Field]| set.lay(Record::new(RecordHeader::new(Sig(*b"NPC_"), FormId(NOBODY.0)), f.to_vec()));
        lay(&mut self.set, &fields);
        // The body has the colour of the face.
        if let Ok(c) = openck_facegen::tint::body_tint(&self.set, NOBODY) {
            fields.push(Field::new(Sig(*b"QNAM"), c.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()));
            lay(&mut self.set, &fields);
        }
        let look = self.look(NOBODY, whose, tag).unwrap_or_else(|e| ActorLook { error: Some(e.to_string()), ..Default::default() });
        self.set.lift(NOBODY);
        look
    }

    pub(crate) fn hung(&self, g: GlobalId) -> Option<ModelRef> {
        let (p, f) = self.shown_fields(g)?;
        self.model_in(p, &f, b"MODL", b"MODS")
    }
}

