//! Reference Batch Action: one change made on many references as one undo step (docs/ck/batch-action.md). References
//! the action does not fit are skipped and reported, as the CK does with a warning at the end.

use openck_edit::forms::{Names, check_edid, unique_edid};
use openck_esp::Sig;
use openck_lang::{pick, tr};
use openck_model::defs::{MemberDef, RecordDef};
use openck_model::{Addable, Item, Path, encode_value, sub_def};
use openck_papyrus::pex::Library;
use openck_papyrus::vmad::{Script, Vmad, script_flag};
use openck_plugins::GlobalId;
use openck_world::edit::{apply_move, plan_persistent};
use openck_world::{INITIALLY_DISABLED, Transform, ref_info};

use crate::folders::{find, u32_at};
use crate::place::ref_cell;
use crate::{Error, Form, Result, Session, other};

/// Reference record flags the actions switch (docs/formats/record-flags.md).
const HIDDEN: u32 = 0x0000_0200;
const AUTO_WATER: u32 = 0x1000_0000;
const NO_HAVOK_SETTLE: u32 = 0x2000_0000;
const NO_RESPAWN: u32 = 0x4000_0000;

/// The base of a room marker: only it has bound data.
const ROOM_MARKER: GlobalId = GlobalId(0x1F);
/// Room marker header (XRMR) flag: a lighting template follows.
const HAS_LIGHTING: u8 = 0x80;

/// What to do, in the order of the CK's list. `None` in place of a form clears the field.
#[derive(Clone, Debug, PartialEq)]
pub enum BatchAction {
    /// The target is a water activator.
    ReflectedBy,
    AutoWater(bool),
    /// No target clears the parent.
    EnableParent { opposite: bool },
    /// No target removes the link with this keyword (the CK does nothing then).
    LinkedRef { keyword: Option<GlobalId> },
    /// Each reference gets its own delay between `min` and `max`; `seed` starts the random numbers.
    ActivateRef { min: f32, max: f32, parent_only: bool, seed: u64 },
    /// The rank is for a faction.
    Owner { owner: Option<GlobalId>, rank: Option<i32> },
    MultiBound,
    /// A light or a region.
    Emittance(Option<GlobalId>),
    PersistLocation(Option<GlobalId>),
    LocRefType(Option<GlobalId>),
    AttachScript(String),
    LeveledItemBase(Option<GlobalId>),
    InitiallyDisabled(bool),
    Align { position: bool, rotation: bool },
    BypassHavokSettle(bool),
    Respawns(bool),
    LightingTemplate(Option<GlobalId>),
    AttachRef,
    EncounterZone(Option<GlobalId>),
    HideFromLocalMap(bool),
    /// The first occurrence in each editor ID, without regard to case.
    ReplaceEditorIds { find: String, replace: String },
}

/// What the action does with its target reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The action has none.
    Unused,
    /// Without one the field is cleared.
    Optional,
    Required,
}

/// What a batch action did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatchReport {
    pub changed: Vec<GlobalId>,
    /// References left as they are, with the reason.
    pub skipped: Vec<(GlobalId, String)>,
}

impl BatchAction {
    pub fn target(&self) -> Target {
        use BatchAction::*;
        match self {
            ReflectedBy | ActivateRef { .. } | Align { .. } => Target::Required,
            EnableParent { .. } | LinkedRef { .. } | MultiBound | AttachRef => Target::Optional,
            _ => Target::Unused,
        }
    }
}

/// Why a reference is skipped.
type Skip = String;

/// The path of subrecord `sig` outside repeating members.
pub(crate) fn sub(def: &'static RecordDef, sig: &[u8; 4]) -> Option<Path> {
    fn go(ms: &'static [MemberDef], sig: &[u8; 4], at: &mut Path) -> bool {
        ms.iter().enumerate().any(|(i, m)| {
            at.push(i as u16);
            let found = match m {
                MemberDef::Sub(s) => s.sig == *sig,
                MemberDef::Struct(s) => go(s.members, sig, at),
                MemberDef::Union(u) => go(u.members, sig, at),
                _ => false,
            };
            if !found {
                at.pop();
            }
            found
        })
    }
    let mut at = Path::new();
    go(def.members, sig, &mut at).then_some(at)
}

/// The path of the repeating member made of `sig` subrecords.
pub(crate) fn list(def: &'static RecordDef, sig: &[u8; 4]) -> Option<Path> {
    fn go(ms: &'static [MemberDef], sig: &[u8; 4], at: &mut Path) -> bool {
        ms.iter().enumerate().any(|(i, m)| {
            at.push(i as u16);
            let found = match m {
                MemberDef::Array(a) => matches!(a.element, MemberDef::Sub(s) if s.sig == *sig),
                MemberDef::Struct(s) => go(s.members, sig, at),
                _ => false,
            };
            if !found {
                at.pop();
            }
            found
        })
    }
    let mut at = Path::new();
    go(def.members, sig, &mut at).then_some(at)
}

fn unfit(form: &Form, sig: &[u8; 4]) -> Error {
    Error::Other(tr!("{} has no field {}", "у {} нет поля {}", form.sig, Sig(*sig)))
}

/// The bytes of the subrecord at `path` (FormIDs global, as in the form).
pub(crate) fn bytes_at(form: &Form, path: &[u16]) -> Result<Option<Vec<u8>>> {
    let v = &form.value;
    match v.items.iter().find(|it| it.path().is_some_and(|p| p == path)) {
        Some(Item::Sub { value, .. }) => {
            let mut out = Vec::new();
            encode_value(&sub_def(v.def, path).unwrap().value, value, &v.ctx, &mut out)?;
            Ok(Some(out))
        }
        // Its FormIDs were not mapped: such bytes cannot be edited.
        Some(_) => other(pick("a subrecord of the record is not decoded by the schema",
            "подзапись записи не разбирается по схеме")),
        None => Ok(None),
    }
}

pub(crate) fn set_at(form: &mut Form, path: &[u16], data: &[u8]) -> Result<()> {
    let v = &mut form.value;
    let sd = sub_def(v.def, path).unwrap();
    match v.decode_at(path, data) {
        Ok(x) => Ok(v.set_path(path, x)?),
        Err(e) => other(format!("{}: {e:?}", Sig(sd.sig))),
    }
}

/// Set subrecord `sig`; `None` removes it.
pub(crate) fn set(form: &mut Form, sig: &[u8; 4], data: Option<&[u8]>) -> Result<()> {
    let path = sub(form.value.def, sig).ok_or_else(|| unfit(form, sig))?;
    match data {
        Some(d) => set_at(form, &path, d),
        None => {
            form.value.remove_path(&path);
            Ok(())
        }
    }
}

fn set_form(form: &mut Form, sig: &[u8; 4], g: Option<GlobalId>) -> Result<()> {
    set(form, sig, g.map(|g| g.0.to_le_bytes()).as_ref().map(|b| &b[..]))
}

/// The elements of a list of `sig` subrecords.
pub(crate) fn elements(form: &Form, list: &[u16]) -> Result<Vec<(Path, Vec<u8>)>> {
    (0..form.value.element_count(list) as u16)
        .map(|i| {
            let p = [list, &[i]].concat();
            Ok((p.clone(), bytes_at(form, &p)?.unwrap_or_default()))
        })
        .collect()
}

pub(crate) fn push(form: &mut Form, list: &[u16], data: &[u8]) -> Result<()> {
    let p = form.value.add(&Addable::Element(list.to_vec()))?;
    set_at(form, &p, data)
}

/// Keyword and reference of a linked reference: 4 bytes are a reference without a keyword.
fn link(d: &[u8]) -> (u32, Option<u32>) {
    match d.len() {
        4 => (0, u32_at(d, 0)),
        _ => (u32_at(d, 0).unwrap_or(0), u32_at(d, 4)),
    }
}

/// Numbers in 0..1 (xorshift).
fn random(state: &mut u64) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 40) as f32 / (1u64 << 24) as f32
}

/// `text` with the first occurrence of `find` replaced, without regard to ASCII case.
fn replace_first(text: &str, find: &str, replace: &str) -> Option<String> {
    let (t, f) = (text.to_ascii_lowercase(), find.to_ascii_lowercase());
    let at = t.find(&f).filter(|_| !f.is_empty())?;
    Some(format!("{}{replace}{}", &text[..at], &text[at + find.len()..]))
}

impl Session {
    /// Do `action` on `refs` (the first one leads: the leveled item base takes its type) with reference `target`. One
    /// undo step; the target itself and the references the action does not fit are left alone. A reference others start
    /// pointing at becomes persistent.
    pub fn batch(&mut self, refs: &[GlobalId], target: Option<GlobalId>, action: &BatchAction) -> Result<BatchReport> {
        self.build_world()?;
        let kind = action.target();
        let target = target.filter(|_| kind != Target::Unused);
        if kind == Target::Required && target.is_none() {
            return other(pick("the action needs a target reference", "действию нужна целевая ссылка"));
        }
        if let Some(t) = target {
            if !self.world.as_ref().unwrap().refs.get(&t).is_some_and(|r| !r.deleted) {
                return other(tr!("reference {t} is not in any cell", "ссылки {t} нет ни в одной ячейке"));
            }
            if self.base_version(t).is_none() {
                return other(tr!("reference {t} is only in the plugins after the active one",
                    "ссылка {t} есть только в плагинах после активного"));
            }
        }
        match action {
            BatchAction::ReflectedBy if !target.is_some_and(|t| self.is_water(t)) => {
                return other(pick("only an activator with a water type can reflect",
                    "отражать может только активатор с типом воды"));
            }
            BatchAction::AttachScript(name) if name.trim().is_empty() => return other(pick("no script is given",
                "не указан скрипт")),
            BatchAction::ReplaceEditorIds { find, .. } if find.is_empty() => return other(pick("nothing to search for is given",
                "не указано, что искать")),
            BatchAction::ActivateRef { min, max, .. } if !(min.is_finite() && max.is_finite() && *min >= 0.0) => {
                return other(pick("the delay must be a number, zero or larger",
                    "задержка должна быть неотрицательным числом"));
            }
            _ => {}
        }

        // The list of scripts comes from file names, which are in lower case here; the name inside the file is the real one.
        let named = match action {
            BatchAction::AttachScript(name) => Library::new(&self.fs).get(name.trim()).map(|i| BatchAction::AttachScript(i.name.clone())),
            _ => None,
        };
        let action = named.as_ref().unwrap_or(action);

        let mut order: Vec<GlobalId> = Vec::new();
        for &g in refs {
            if Some(g) != target && !order.contains(&g) {
                order.push(g);
            }
        }
        self.placing(pick("Batch Action on References", "Пакетное действие над ссылками"), |s| {
            let mut report = BatchReport::default();
            if let BatchAction::Align { position, rotation } = *action {
                s.align(&order, target.unwrap(), position, rotation, &mut report)?;
                return Ok(report);
            }
            let names = matches!(action, BatchAction::ReplaceEditorIds { .. }).then(|| Names::build(&s.set, s.active));
            let lead = order.first().and_then(|&g| s.base_sig(g));
            let mut seed = match action {
                BatchAction::ActivateRef { seed, .. } => *seed | 1,
                _ => 1,
            };
            for &g in &order {
                if let Some(why) = s.misfit(g, action, lead) {
                    report.skipped.push((g, why));
                    continue;
                }
                let changed = if let Some((bits, on)) = Session::flag_of(action) {
                    s.set_flag(g, bits, on)?
                } else {
                    let mut form = s.open_form(g)?;
                    match s.edit(&mut form, target, action, names.as_ref(), &mut seed) {
                        Ok(()) if form.is_changed() => {
                            s.apply_items(&form)?;
                            true
                        }
                        Ok(()) => false,
                        Err(e) => {
                            report.skipped.push((g, e.to_string()));
                            continue;
                        }
                    }
                };
                if changed {
                    report.changed.push(g);
                }
            }
            if let Some(t) = target.filter(|_| !report.changed.is_empty()) {
                s.make_persistent(t)?;
            }
            s.reread(&report.changed)?;
            Ok(report)
        })
    }

    /// Names of the compiled scripts the game sees, in lower case and in order.
    pub fn script_names(&self) -> Vec<String> {
        let names = self.fs.paths_under("scripts\\").filter_map(|p| p.strip_prefix(b"scripts\\")?.strip_suffix(b".pex"));
        let mut v: Vec<String> = names.filter(|n| !n.contains(&b'\\')).map(|n| String::from_utf8_lossy(n).into_owned()).collect();
        v.sort_unstable();
        v
    }

    /// Whether reference `g` is an activator with a water type: the CK lets only those reflect.
    pub fn is_water(&self, g: GlobalId) -> bool {
        self.base_of(g).and_then(|b| self.set.winner(b)).is_some_and(|(_, r)| {
            &r.sig().0 == b"ACTI" && r.fields().is_ok_and(|f| find(&f, b"WNAM").and_then(|f| u32_at(&f.data, 0)).is_some_and(|w| w != 0))
        })
    }

    fn base_of(&self, g: GlobalId) -> Option<GlobalId> {
        self.world.as_ref()?.refs.get(&g)?.base
    }

    /// The type of the form reference `g` puts into the world.
    pub fn base_sig(&self, g: GlobalId) -> Option<Sig> {
        Some(self.set.winner(self.base_of(g)?)?.1.sig())
    }

    /// Why the action does not fit reference `g`.
    fn misfit(&self, g: GlobalId, action: &BatchAction, lead: Option<Sig>) -> Option<Skip> {
        use BatchAction::*;
        let skip = |s: &str| Some(s.to_string());
        match self.world.as_ref().unwrap().refs.get(&g) {
            Some(r) if !r.deleted => {}
            _ => return skip(pick("the reference is not in any cell", "ссылки нет ни в одной ячейке")),
        }
        if self.base_version(g).is_none() {
            return skip(pick("it is only in the plugins after the active one", "есть только в плагинах после активного"));
        }
        let Some(base) = self.base_sig(g) else { return skip(pick("no base object", "нет базового объекта")) };
        let actor = &base.0 == b"NPC_";
        match action {
            ReflectedBy | AutoWater(_) if actor => skip(pick("not for actors", "не для актёров")),
            Owner { .. } if actor || &base.0 == b"STAT" => skip(pick("actors and statics have no owner",
                "у актёров и статики нет владельца")),
            PersistLocation(_) if !actor => skip(pick("only for actors", "только для актёров")),
            LeveledItemBase(_) if Some(base) != lead => skip(pick("the type of the base object is not that of the first reference",
                "тип базового объекта не как у первой ссылки")),
            LightingTemplate(_) if self.base_of(g) != Some(ROOM_MARKER) => skip(pick("only for a room marker",
                "только для маркера комнаты")),
            AttachRef if !matches!(&base.0, b"ACTI" | b"CONT" | b"DOOR" | b"STAT" | b"MSTT" | b"TREE" | b"FLOR") => {
                skip(pick("such an object cannot be attached", "такой объект не прикрепить"))
            }
            // For other bases the bit means something else: Motion Blur, Casts Shadows, Starts Dead.
            HideFromLocalMap(_) if !matches!(&base.0, b"STAT" | b"TREE" | b"ACTI") => skip(pick(
                "only for statics, trees and activators", "только для статики, деревьев и активаторов")),
            _ => None,
        }
    }

    /// The record flag the action switches and its new state.
    fn flag_of(action: &BatchAction) -> Option<(u32, bool)> {
        Some(match *action {
            BatchAction::AutoWater(on) => (AUTO_WATER, on),
            BatchAction::InitiallyDisabled(on) => (INITIALLY_DISABLED, on),
            BatchAction::BypassHavokSettle(on) => (NO_HAVOK_SETTLE, on),
            BatchAction::Respawns(on) => (NO_RESPAWN, !on),
            BatchAction::HideFromLocalMap(on) => (HIDDEN, on),
            _ => return None,
        })
    }

    fn set_flag(&mut self, g: GlobalId, bits: u32, on: bool) -> Result<bool> {
        if self.shown(g).is_none_or(|(_, r)| r.header.flags.has(bits) == on) {
            return Ok(false);
        }
        self.ensure_override(g)?;
        let p = self.active;
        let local = self.local_id(p, g);
        self.history.modify(&mut self.set.plugins[p].plugin, local, |rec| {
            rec.header.flags.set(bits, on);
            Ok::<_, Error>(())
        })??;
        Ok(true)
    }

    /// Change the fields of an opened reference. An error means it is skipped.
    fn edit(
        &self,
        form: &mut Form,
        target: Option<GlobalId>,
        action: &BatchAction,
        names: Option<&Names>,
        seed: &mut u64,
    ) -> Result<()> {
        use BatchAction::*;
        let id = target.map_or(0, |t| t.0).to_le_bytes();
        match action {
            ReflectedBy => {
                let l = list(form.value.def, b"XPWR").ok_or_else(|| unfit(form, b"XPWR"))?;
                if !elements(form, &l)?.iter().any(|(_, d)| d.starts_with(&id)) {
                    // All records of the game files hold the reference alone, without the type.
                    push(form, &l, &id)?;
                }
                Ok(())
            }
            EnableParent { opposite } => {
                let path = sub(form.value.def, b"XESP").ok_or_else(|| unfit(form, b"XESP"))?;
                if target.is_none() {
                    form.value.remove_path(&path);
                    return Ok(());
                }
                let mut d = bytes_at(form, &path)?.unwrap_or_default();
                d.resize(8, 0);
                d[..4].copy_from_slice(&id);
                d[4] = d[4] & !1 | *opposite as u8;
                set_at(form, &path, &d)
            }
            LinkedRef { keyword } => {
                let l = list(form.value.def, b"XLKR").ok_or_else(|| unfit(form, b"XLKR"))?;
                let kw = keyword.map_or(0, |k| k.0);
                let old = elements(form, &l)?.into_iter().find(|(_, d)| link(d).0 == kw);
                let data = [kw.to_le_bytes(), id].concat();
                match (old, target) {
                    (Some((_, d)), Some(t)) if link(&d).1 == Some(t.0) => Ok(()),
                    (Some((p, _)), Some(_)) => set_at(form, &p, &data),
                    (None, Some(_)) => push(form, &l, &data),
                    (Some((p, _)), None) => Ok(form.value.remove_member(&p)?),
                    (None, None) => Ok(()),
                }
            }
            ActivateRef { min, max, parent_only, .. } => {
                let l = list(form.value.def, b"XAPR").ok_or_else(|| unfit(form, b"XAPR"))?;
                let only = sub(form.value.def, b"XAPD").ok_or_else(|| unfit(form, b"XAPD"))?;
                let flags = bytes_at(form, &only)?.and_then(|d| d.first().copied()).unwrap_or(0);
                set_at(form, &only, &[flags & !1 | *parent_only as u8])?;
                // An empty maximum means the minimum.
                let max = if *max < *min { *min } else { *max };
                let delay = min + random(seed) * (max - min);
                let data = [id, delay.to_le_bytes()].concat();
                match elements(form, &l)?.into_iter().find(|(_, d)| d.starts_with(&id)) {
                    Some((p, _)) => set_at(form, &p, &data),
                    None => push(form, &l, &data),
                }
            }
            Owner { owner, rank } => {
                set_form(form, b"XOWN", *owner)?;
                let rank = rank.filter(|_| owner.is_some_and(|o| self.set.winner(o).is_some_and(|(_, r)| &r.sig().0 == b"FACT")));
                set(form, b"XRNK", rank.map(|r| r.to_le_bytes()).as_ref().map(|b| &b[..]))
            }
            MultiBound => set_form(form, b"XMBR", target),
            Emittance(g) => set_form(form, b"XEMI", *g),
            PersistLocation(g) => set_form(form, b"XLCN", *g),
            LocRefType(g) => set_form(form, b"XLRT", *g),
            LeveledItemBase(g) => set_form(form, b"XLIB", *g),
            EncounterZone(g) => set_form(form, b"XEZN", *g),
            AttachRef => set_form(form, b"XATR", target),
            LightingTemplate(g) => {
                let path = sub(form.value.def, b"XRMR").ok_or_else(|| unfit(form, b"XRMR"))?;
                let old = bytes_at(form, &path)?;
                if old.is_some() || g.is_some() {
                    let mut head = old.unwrap_or_default();
                    head.resize(head.len().max(4), 0);
                    head[1] = head[1] & !HAS_LIGHTING | if g.is_some() { HAS_LIGHTING } else { 0 };
                    set_at(form, &path, &head)?;
                }
                set_form(form, b"LNAM", *g)
            }
            AttachScript(name) => {
                let name = name.trim();
                let path = sub(form.value.def, b"VMAD").ok_or_else(|| unfit(form, b"VMAD"))?;
                let mut vmad = match bytes_at(form, &path)? {
                    Some(d) => Vmad::decode(&d, form.sig).map_err(|e| Error::Other(e.to_string()))?,
                    None => Vmad { version: 5, object_format: 2, ..Vmad::default() },
                };
                if vmad.script(name).is_none() {
                    vmad.scripts.push(Script { name: name.into(), flags: script_flag::LOCAL, properties: Vec::new() });
                    set_at(form, &path, &vmad.encode())?;
                }
                Ok(())
            }
            ReplaceEditorIds { find, replace } => {
                let old = self.editor_id(form.form);
                let Some(new) = replace_first(&old, find, replace) else { return Ok(()) };
                check_edid(&new)?;
                let plugin = &self.set.plugins[self.active].plugin;
                if !new.eq_ignore_ascii_case(&old) && names.is_some_and(|n| unique_edid(n, plugin, &new) != new) {
                    return other(tr!("Editor ID {new} is already taken", "Editor ID {new} уже занят"));
                }
                let mut data = self.encoding.encode(&new).map_err(|c| Error::Other(tr!("{new}: the encoding has no letter '{c}'",
                    "{new}: буквы «{c}» нет в кодировке")))?;
                data.push(0);
                set(form, b"EDID", Some(&data))
            }
            AutoWater(_) | InitiallyDisabled(_) | Align { .. } | BypassHavokSettle(_) | Respawns(_) | HideFromLocalMap(_) => Ok(()),
        }
    }

    /// Put the references at the target's position and (or) turn them as it is turned.
    fn align(&mut self, refs: &[GlobalId], target: GlobalId, position: bool, rotation: bool, report: &mut BatchReport) -> Result<()> {
        let to = self.world.as_ref().unwrap().refs[&target].transform;
        let mut moves = Vec::new();
        for &g in refs {
            if let Some(why) = self.misfit(g, &BatchAction::Align { position, rotation }, None) {
                report.skipped.push((g, why));
                continue;
            }
            let old = self.world.as_ref().unwrap().refs[&g].transform;
            let t = Transform {
                pos: if position { to.pos } else { old.pos },
                rot: if rotation { to.rot } else { old.rot },
                ..old
            };
            if t != old {
                moves.push((g, t));
                report.changed.push(g);
            }
        }
        self.move_all(&moves)
    }

    /// Make reference `g` persistent: other forms point at it now.
    pub(crate) fn make_persistent(&mut self, g: GlobalId) -> Result<()> {
        let w = self.world.as_ref().unwrap();
        let r = &w.refs[&g];
        if r.persistent {
            return Ok(());
        }
        let to = ref_cell(w, r.cell, r.transform.pos, true)?;
        self.masters_of(g)?;
        self.ensure_override(to)?;
        let (p, strings) = (self.active, &self.strings);
        let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> {
            Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec())
        };
        let plan = plan_persistent(self.world.as_ref().unwrap(), &self.set, p, g, Some(&lookup))?;
        self.edit_refs(|set, history, plugin| plan.into_iter().map(|m| Ok(apply_move(history, plugin, set, p, m)?)).collect())?;
        Ok(())
    }

    /// Read edited references of the active plugin into the world index again.
    pub(crate) fn reread(&mut self, refs: &[GlobalId]) -> Result<()> {
        let p = self.active;
        self.set.reindex(p)?;
        for g in refs {
            let old = &self.world.as_ref().unwrap().refs[g];
            let Some(rec) = self.set.record(p, *g) else { continue };
            let new = ref_info(&self.set, p, rec, old.cell, old.persistent)?;
            // Its place has not changed: the lists of the index stay, so the order in the cell does too.
            self.world.as_mut().unwrap().refs.insert(*g, new);
        }
        Ok(())
    }
}
