//! A new form and a duplicate.

use openck_defs::MemberDef;
use openck_esp::{
    CellPlace, Field, FormId, GroupType, Plugin, REF_TYPES, Record, RecordFlags, RecordHeader, RefGroup, Sig,
};
use openck_history::History;
use openck_lang::pick;
use openck_model::{Context, Item, RawReason, encode_value, zero_value};
use openck_plugins::{GlobalId, PluginSet};

use crate::forms::ck_new;
use crate::forms::edid::{Names, require_free};
use crate::forms::{EDID, Error, Result, edid_of, find_field, step, unique_edid};

/// Where to put a record. FormIDs in the plugin's numbering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// The top group of its type.
    Top,
    Cell(CellPlace),
    /// A reference in a plugin cell.
    Ref(FormId, RefGroup),
    /// A response of a plugin topic, after `Some(response)` or at the end.
    Topic(FormId, Option<FormId>),
}

/// A new record: editor ID and what the CK writes for a new form of this type (`ck_new`). Types not worked out from the
/// CK code get the schema's required subrecords with zeros. A subrecord whose zero form does not parse by schema (the
/// variant depends on neighbours) is not written: better to omit it than write garbage. Form version 44.
pub fn default_record(sig: Sig, id: FormId, edid: &str, localized: bool) -> Result<Record> {
    new_record(sig, id, edid, localized, &Around::default())
}

/// What a new form needs from around the plugin: the index of Skyrim.esm among the masters (default objects, DOBJ) and
/// the
/// forms CK edit windows set by default. Whatever is missing, the subrecord is not written (a reference inside data is
/// 0).
#[derive(Default)]
pub(crate) struct Around {
    pub skyrim: Option<u8>,
    /// The first race by editor ID.
    pub alpha_race: Option<FormId>,
    /// The first race and class in load order.
    pub first_race: Option<FormId>,
    pub first_class: Option<FormId>,
    /// The next free number of the type.
    pub number: u32,
    /// The default combat style's subrecords (DOBJ `CSTY`).
    pub csty: Option<Vec<Field>>,
}

/// The same with the plugin's surroundings (`Around`).
/// Header of a new record. The CK always compresses CELL, NAVM and NPC_, even small ones (Dwarfsphere: 86, 105 and 87
/// out of as many).
fn header(sig: Sig, id: FormId) -> RecordHeader {
    let mut h = RecordHeader::new(sig, id);
    if matches!(&sig.0, b"CELL" | b"NAVM" | b"NPC_") {
        h.flags.set(RecordFlags::COMPRESSED, true);
    }
    h
}

pub(crate) fn new_record(sig: Sig, id: FormId, edid: &str, localized: bool, around: &Around) -> Result<Record> {
    let skyrim = around.skyrim;
    let form = |f: Option<FormId>| f.map(|f| f.0.to_le_bytes().to_vec());
    let def = openck_defs::record(sig.0).ok_or(Error::Type(sig))?;
    let ctx = Context {
        localized,
        form_version: 44,
    };
    let mut fields = Vec::new();
    // A game setting: DATA by the type in the name's first letter.
    if sig.0 == *b"GMST" {
        if !edid.is_empty() {
            fields.push(Field::new(EDID, [edid.as_bytes(), &[0]].concat()));
        }
        if let Some(d) = ck_new::gmst_data(edid, localized) {
            fields.push(Field::new(Sig(*b"DATA"), d));
        }
        return Ok(Record::new(header(sig, id), fields));
    }
    if let Some(ck) = ck_new::fields(&sig.0) {
        if !edid.is_empty() {
            fields.push(Field::new(EDID, [edid.as_bytes(), &[0]].concat()));
        }
        for (s, v) in ck {
            let data = match v {
                ck_new::V::Bytes(b) => b.to_vec(),
                ck_new::V::LStr if localized => vec![0; 4],
                ck_new::V::LStr => vec![0],
                ck_new::V::Dobj(x) => match skyrim {
                    Some(i) => ((u32::from(i) << 24) | x).to_le_bytes().to_vec(),
                    None => continue,
                },
                ck_new::V::Dobj4(x) => skyrim.map_or(0, |i| (u32::from(i) << 24) | x).to_le_bytes().repeat(4),
                ck_new::V::DobjIn(b, at, x) => {
                    let mut d = b.to_vec();
                    let v = skyrim.map_or(0, |i| (u32::from(i) << 24) | x);
                    d[*at..at + 4].copy_from_slice(&v.to_le_bytes());
                    d
                }
                ck_new::V::AlphaRace => match form(around.alpha_race) {
                    Some(d) => d,
                    None => continue,
                },
                ck_new::V::FirstRace => match form(around.first_race) {
                    Some(d) => d,
                    None => continue,
                },
                ck_new::V::FirstClass => match form(around.first_class) {
                    Some(d) => d,
                    None => continue,
                },
                ck_new::V::NextNumber => around.number.to_le_bytes().to_vec(),
                // The master's bytes over the class defaults: what the master lacks keeps the default.
                ck_new::V::Csty(b) => {
                    let mut d = b.to_vec();
                    if let Some(f) = around.csty.iter().flatten().find(|f| f.sig.0 == **s) {
                        let n = f.data.len().min(d.len());
                        d[..n].copy_from_slice(&f.data[..n]);
                    }
                    d
                }
            };
            fields.push(Field::new(Sig(**s), data));
        }
        return Ok(Record::new(header(sig, id), fields));
    }
    for m in def.members {
        let MemberDef::Sub(s) = m else { continue };
        if s.sig == EDID.0 {
            if !edid.is_empty() {
                fields.push(Field::new(EDID, [edid.as_bytes(), &[0]].concat()));
            }
            continue;
        }
        // All forms with a model have bounds, although the schema does not require them.
        if !s.required && s.sig != *b"OBND" {
            continue;
        }
        let v = zero_value(&s.value, &ctx);
        let mut data = Vec::new();
        if encode_value(&s.value, &v, &ctx, &mut data).is_ok() {
            fields.push(Field::new(Sig(s.sig), data));
        }
    }
    let mut rec = Record::new(header(sig, id), fields);
    // Whatever the schema does not read back exactly the same is removed.
    if let Some(v) = openck_model::decode(&rec, localized)? {
        let bad: Vec<Sig> = v
            .items
            .iter()
            .filter_map(|i| match i {
                // FormID lookup is irrelevant here: the value is zero.
                Item::Raw { field, reason, .. } if *reason != RawReason::NoFormLookup => Some(field.sig),
                Item::Unknown(f) => Some(f.sig),
                _ => None,
            })
            .collect();
        if !bad.is_empty() {
            let mut f = rec.fields()?;
            f.retain(|f| !bad.contains(&f.sig));
            rec.set_fields(f);
        }
    }
    Ok(rec)
}

fn alloc(plugin: &Plugin) -> Result<FormId> {
    plugin.object_ids().alloc().ok_or(Error::NoIds)
}

fn insert(plugin: &mut Plugin, h: &mut History, rec: Record, place: Place) -> Result<()> {
    let sig = rec.sig();
    let id = rec.form_id();
    let is_ref = REF_TYPES.contains(&sig) || matches!(&sig.0, b"LAND" | b"NAVM");
    match place {
        Place::Cell(c) if sig.0 == *b"CELL" => h.insert_cell(plugin, rec, None, c)?,
        Place::Ref(cell, kind) if is_ref => h.insert_ref(plugin, cell, kind, rec)?,
        Place::Topic(t, after) if sig.0 == *b"INFO" => h.insert_info(plugin, t, rec, after)?,
        Place::Top if sig.0 != *b"CELL" && sig.0 != *b"INFO" && !is_ref && sig != Sig::TES4 => {
            h.insert_record(plugin, rec)?
        }
        _ => return Err(Error::BadPlace(sig)),
    }
    h.reserve_id(plugin, id);
    Ok(())
}

/// Create a form. The editor ID may be empty only for types that usually lack one (INFO, references, world cells) and
/// for topics: those of scenes have none.
pub fn create(
    names: &Names,
    plugin: &mut Plugin,
    h: &mut History,
    sig: Sig,
    edid: &str,
    place: Place,
) -> Result<FormId> {
    let optional = sig.0 == *b"DIAL"
        || matches!(place, Place::Ref(..) | Place::Topic(..))
        || matches!(place, Place::Cell(CellPlace::Exterior { .. } | CellPlace::WorldPersistent { .. }));
    if !(optional && edid.is_empty()) {
        require_free(names, plugin, edid, None)?;
    }
    let id = alloc(plugin)?;
    let skyrim = plugin.masters().iter().position(|m| m.eq_ignore_ascii_case("Skyrim.esm")).map(|i| i as u8);
    let around = Around {
        skyrim,
        alpha_race: names.first_race(plugin),
        first_race: names.loaded_first(plugin, b"RACE"),
        first_class: names.loaded_first(plugin, b"CLAS"),
        number: names.next_number(plugin, sig),
        csty: names.default_csty().map(<[Field]>::to_vec),
    };
    let mut rec = new_record(sig, id, edid, plugin.flags().has(RecordFlags::LOCALIZED), &around)?;
    if let Place::Cell(CellPlace::Exterior { x, y, .. }) = place {
        let mut f = rec.fields()?;
        // The defaults are those of an interior: an exterior has no light of its own and has water.
        f.retain(|f| f.sig.0 != *b"XCLL");
        if let Some(d) = f.iter_mut().find(|f| f.sig.0 == *b"DATA") {
            d.data = vec![2, 0].into();
        }
        let grid = [&x.to_le_bytes()[..], &y.to_le_bytes(), &[0; 4]].concat();
        match f.iter().position(|f| f.sig.0 == *b"XCLC") {
            Some(i) => f[i].data = grid.into(),
            None => {
                let at = f.iter().position(|f| f.sig.0 == *b"DATA").map_or(f.len(), |i| i + 1);
                f.insert(at, Field::new(Sig(*b"XCLC"), grid));
            }
        }
        rec.set_fields(f);
    }
    step(plugin, h, pick("New Form", "Новая форма"), |plugin, h| {
        insert(plugin, h, rec, place)?;
        if let Place::Topic(t, _) = place {
            link_info(plugin, h, t, id)?;
        }
        Ok(())
    })?;
    Ok(id)
}

/// PNAM is the topic's previous response: the CK takes it from the response order on save. A new response gets the one
/// before it in the plugin's topic (0 if it is first); the next response's PNAM is moved to the new one. ⚠ Topic
/// responses
/// from masters are not taken into account.
fn link_info(plugin: &mut Plugin, h: &mut History, topic: FormId, id: FormId) -> Result<()> {
    let mut order = Vec::new();
    plugin.visit(|groups, r| {
        if let Some(g) = groups.last()
            && g.group_type == GroupType::TopicChildren
            && g.label_form_id() == topic
            && r.sig().0 == *b"INFO"
        {
            order.push(r.form_id());
        }
    });
    let Some(i) = order.iter().position(|x| *x == id) else { return Ok(()) };
    let set_pnam = |plugin: &mut Plugin, h: &mut History, who: FormId, prev: FormId| -> Result<()> {
        let mut r = plugin.find_record(who).ok_or(Error::NotFound(who))?.clone();
        let mut f = r.fields()?;
        let Some(p) = f.iter().position(|f| f.sig.0 == *b"PNAM") else { return Ok(()) };
        f[p].data = prev.0.to_le_bytes().to_vec().into();
        r.set_fields(f);
        h.replace(plugin, who, r)?;
        Ok(())
    };
    let prev = if i > 0 { order[i - 1] } else { FormId(0) };
    set_pnam(plugin, h, id, prev)?;
    if let Some(next) = order.get(i + 1) {
        set_pnam(plugin, h, *next, id)?;
    }
    // TIFC is the topic's response count. ⚠ For a topic override the CK apparently counts master responses too.
    if let Some(t) = plugin.find_record(topic) {
        let mut t = t.clone();
        let mut f = t.fields()?;
        if let Some(p) = f.iter().position(|f| f.sig.0 == *b"TIFC") {
            f[p].data = (order.len() as u32).to_le_bytes().to_vec().into();
            t.set_fields(f);
            h.replace(plugin, topic, t)?;
        }
    }
    Ok(())
}

/// Where a plugin record lies.
fn place_of(plugin: &Plugin, id: FormId) -> Option<Place> {
    let mut out = None;
    plugin.visit(|groups, r| {
        if r.form_id() != id || out.is_some() {
            return;
        }
        let last = groups.last();
        out = match last.map(|g| g.group_type) {
            Some(GroupType::TopicChildren) => Some(Place::Topic(last.unwrap().label_form_id(), Some(id))),
            Some(GroupType::CellPersistent) => Some(Place::Ref(last.unwrap().label_form_id(), RefGroup::Persistent)),
            Some(GroupType::CellTemporary | GroupType::CellVisibleDistant) => {
                Some(Place::Ref(last.unwrap().label_form_id(), RefGroup::Temporary))
            }
            Some(GroupType::InteriorSubBlock) => Some(Place::Cell(CellPlace::Interior)),
            Some(GroupType::Top) => Some(Place::Top),
            _ => None,
        };
    });
    out
}

/// A copy of a record with a new number: self-references move to the copy.
fn renamed(plugin: &Plugin, r: &Record, new: FormId, edid: Option<&str>, map: &[(u32, u32)]) -> Result<Record> {
    let localized = plugin.flags().has(RecordFlags::LOCALIZED);
    let old = r.form_id().0;
    let mut out = r.clone();
    out.header.form_id = new;
    out.header.vc_stamp = 0;
    out.header.vc_info = 0;
    if let Some(mut v) = openck_model::decode(r, localized)? {
        let to = |x: u32| match map.iter().find(|m| m.0 == x) {
            Some(m) => m.1,
            None if x == old => new.0,
            None => x,
        };
        let hit = |d: &[u8]| d.windows(4).any(|w| to(u32::from_le_bytes(w.try_into().unwrap())) != u32::from_le_bytes(w.try_into().unwrap()));
        for i in &v.items {
            if let Item::Raw { field, .. } = i
                && hit(&field.data)
            {
                return Err(Error::Raw {
                    sig: r.sig(),
                    id: r.form_id(),
                    sub: field.sig,
                });
            }
        }
        v.map_form_ids(to);
        v.write_to(&mut out)?;
    }
    if let Some(name) = edid {
        let mut f = out.fields()?;
        if let Some(i) = f.iter().position(|f| f.sig == EDID) {
            f[i].data = [name.as_bytes(), &[0]].concat().into();
            out.set_fields(f);
        }
    }
    Ok(out)
}

/// Duplicate a form of the plugin (or of a master, in which case the copy is taken from the version the plugin sees).
/// The
/// new editor ID is `nameDUPLICATE001`. Children (cell references, topic responses, world cells) are not copied.
/// Strings of
/// a localized plugin are shared between the copy and the original: the string number is the same.
pub fn duplicate(
    names: &Names,
    set: &PluginSet,
    p: usize,
    plugin: &mut Plugin,
    h: &mut History,
    form: GlobalId,
    strings: Option<openck_world::edit::StringLookup>,
) -> Result<FormId> {
    let local = set.to_local(p, form).ok_or(Error::NotFound(FormId(form.0)))?;
    let (src, place) = match plugin.find_record(local) {
        Some(r) => (r.clone(), place_of(plugin, local)),
        None => {
            let q = openck_world::edit::visible_version(set, p, form).ok_or(Error::NotFound(local))?;
            let r = set.record(q, form).ok_or(Error::NotFound(local))?;
            let top = !openck_esp::is_nested_type(r.sig()) && r.sig().0 != *b"CELL";
            (
                openck_world::edit::copy_as_override(set, q, p, r, strings)?,
                top.then_some(Place::Top),
            )
        }
    };
    let place = place.ok_or(Error::BadPlace(src.sig()))?;
    if matches!(&src.sig().0, b"NAVM" | b"LAND" | b"NAVI" | b"TES4") {
        return Err(Error::Type(src.sig()));
    }
    let name = edid_of(&src);
    let name = (!name.is_empty()).then(|| unique_edid(names, plugin, &name));
    let id = alloc(plugin)?;
    let mut rec = renamed(plugin, &src, id, name.as_deref(), &[])?;
    // The CK zeroes the copy's bounds (sample 2026-12-04: an ALCH of its own and a CONT from Skyrim.esm).
    let mut f = rec.fields()?;
    if let Some(i) = f.iter().position(|f| f.sig.0 == *b"OBND") {
        f[i].data = vec![0; f[i].data.len()].into();
        rec.set_fields(f);
    }
    step(plugin, h, pick("Duplicate Form", "Дубль формы"), |plugin, h| insert(plugin, h, rec, place))?;
    Ok(id)
}

/// Duplicate a topic together with its responses from the plugin. References inside the topic (next topic, previous
/// response) in the copies point to the copies. Returns the new topic and "response — its copy" pairs: voice files and
/// fragments must be moved by them.
pub fn duplicate_topic(
    names: &Names,
    plugin: &mut Plugin,
    h: &mut History,
    topic: FormId,
) -> Result<(FormId, Vec<(FormId, FormId)>)> {
    let t = plugin.find_record(topic).ok_or(Error::NotFound(topic))?.clone();
    if t.sig().0 != *b"DIAL" {
        return Err(Error::Type(t.sig()));
    }
    let mut infos = Vec::new();
    plugin.visit(|groups, r| {
        let mine = groups
            .last()
            .is_some_and(|g| g.group_type == GroupType::TopicChildren && g.label_form_id() == topic);
        if mine && r.sig().0 == *b"INFO" {
            infos.push(r.clone());
        }
    });
    let mut ids = plugin.object_ids();
    let mut take = || ids.alloc().ok_or(Error::NoIds);
    let new = take()?;
    let mut pairs = Vec::new();
    for i in &infos {
        pairs.push((i.form_id(), take()?));
    }
    let mut map: Vec<(u32, u32)> = pairs.iter().map(|(a, b)| (a.0, b.0)).collect();
    map.push((topic.0, new.0));
    let name = edid_of(&t);
    let name = (!name.is_empty()).then(|| unique_edid(names, plugin, &name));
    let mut copy = renamed(plugin, &t, new, name.as_deref(), &map)?;
    // The topic's response count.
    let mut f = copy.fields()?;
    if find_field(&f, b"TIFC").is_some() {
        for x in f.iter_mut().filter(|x| x.sig.0 == *b"TIFC") {
            x.data = (infos.len() as u32).to_le_bytes().to_vec().into();
        }
        copy.set_fields(f);
    }
    let mut copies = Vec::new();
    for (i, (_, n)) in infos.iter().zip(&pairs) {
        let name = edid_of(i);
        let name = (!name.is_empty()).then(|| unique_edid(names, plugin, &name));
        copies.push(renamed(plugin, i, *n, name.as_deref(), &map)?);
    }
    step(plugin, h, pick("Duplicate Topic", "Дубль темы"), |plugin, h| {
        insert(plugin, h, copy, Place::Top)?;
        for c in copies {
            insert(plugin, h, c, Place::Topic(new, None))?;
        }
        Ok(())
    })?;
    Ok((new, pairs))
}
