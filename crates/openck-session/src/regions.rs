//! The Region Editor's side of the plugin (docs/ck/region-editor.md): the regions of a world, a region taken apart with
//! global FormIDs, and written back with the XCLR of the cells as one undo step.

use std::collections::BTreeSet;

use openck_edit::forms::Names;
use openck_esp::{Field, FormId, Sig};
use openck_lang::{pick, tr};
use openck_mesh::nif::Nif;
use openck_plugins::GlobalId;
use openck_world::edit::StringLookup;
use openck_world::region::objects::{self, Avoid, NO_PARENT, Object};
use openck_world::region::{cover, Area, Data, Grass, Region, Sound, Weather, data_kind, edit};

use crate::{Result, RowState, Session, other};

const REGN: Sig = Sig(*b"REGN");
/// The record flag Border Region.
const BORDER: u32 = 0x40;
/// Override in the RDAT flags.
const OVERRIDE: u8 = 1;

/// A region in the list and on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionRow {
    pub form: GlobalId,
    pub edid: String,
    /// `None` for black: the CK's "No Color".
    pub color: Option<[u8; 3]>,
    pub world: Option<GlobalId>,
    pub areas: Vec<Vec<[f32; 2]>>,
    /// The kinds of data it has ([`data_kind`]).
    pub kinds: Vec<u32>,
    pub state: RowState,
    pub deleted: bool,
}

/// What a tab of the Region Editor holds besides the switch, the priority and Override.
#[derive(Clone, Debug, PartialEq)]
pub enum RegionPart {
    /// `None`: the rows did not parse and are kept as they are.
    Objects(Option<Vec<Object>>),
    Weather(Option<Vec<Weather>>),
    Map(String),
    /// The icon's path.
    Land(String),
    Sound { music: Option<GlobalId>, sounds: Option<Vec<Sound>> },
    Grass(Option<Vec<Grass>>),
    /// Kinds that are not known: kept as they are.
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegionData {
    pub kind: u32,
    pub priority: u8,
    pub overrides: bool,
    pub part: RegionPart,
    /// The subrecords as they were, FormIDs global.
    raw: Data,
}

/// A region taken apart. FormIDs, the ones in weathers, sounds and objects too, are global.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionForm {
    /// `None` for a region that is not in the plugin yet.
    pub form: Option<GlobalId>,
    pub edid: String,
    pub color: Option<[u8; 3]>,
    pub border: bool,
    pub world: Option<GlobalId>,
    pub areas: Vec<Area>,
    pub data: Vec<RegionData>,
    raw: Region,
}

/// What [`Session::region_save`] has done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionSaved {
    pub form: GlobalId,
    /// Cells the region was put into and taken from.
    pub added: usize,
    pub removed: usize,
    /// Cells that were not there and had to be made.
    pub created: usize,
}

fn u32_of(d: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?))
}

fn field(sig: &[u8; 4], d: Vec<u8>) -> Field {
    Field::new(Sig(*sig), d)
}

/// Every FormID of a region through `f`: it is given and returns them in another numbering.
fn map_ids(r: &mut Region, f: &mut dyn FnMut(u32) -> Result<u32>) -> Result<()> {
    if let Some(w) = &mut r.world {
        *w = f(*w)?;
    }
    for d in &mut r.data {
        for x in &mut d.fields {
            // The size of a row; its FormIDs are in the first columns.
            let (row, ids): (usize, &[usize]) = match &x.sig.0 {
                b"RDOT" => (objects::ROW, &[0]),
                b"RDWT" => (12, &[0, 8]),
                b"RDSA" => (12, &[0]),
                b"RDGS" => (8, &[0, 4]),
                b"RDMO" => (4, &[0]),
                _ => continue,
            };
            let mut b = x.data.to_vec();
            if b.len() % row != 0 {
                return other(tr!("subrecord {} of the region is not decoded",
                    "подзапись {} региона не разобрана", x.sig));
            }
            for r in b.chunks_exact_mut(row) {
                for &i in ids {
                    let id = f(u32_of(&r[i..]).unwrap_or_default())?;
                    r[i..i + 4].copy_from_slice(&id.to_le_bytes());
                }
            }
            *x = Field::new(x.sig, b);
        }
    }
    Ok(())
}

impl RegionData {
    pub fn new(kind: u32) -> RegionData {
        let part = match kind {
            data_kind::OBJECTS => RegionPart::Objects(Some(Vec::new())),
            data_kind::WEATHER => RegionPart::Weather(Some(Vec::new())),
            data_kind::MAP => RegionPart::Map(String::new()),
            data_kind::LAND => RegionPart::Land(String::new()),
            data_kind::GRASS => RegionPart::Grass(Some(Vec::new())),
            data_kind::SOUND => RegionPart::Sound { music: None, sounds: Some(Vec::new()) },
            _ => RegionPart::Other,
        };
        // The CK's new data has priority 50.
        RegionData { kind, priority: 50, overrides: false, part, raw: Data { kind, flags: 0, priority: 50, pad: 0, fields: Vec::new() } }
    }
}

impl RegionForm {
    /// A new region of a world with nothing in it.
    pub fn new(world: Option<GlobalId>, edid: String, color: [u8; 3]) -> RegionForm {
        RegionForm { form: None, edid, color: Some(color), border: false, world, areas: Vec::new(), data: Vec::new(), raw: Region::default() }
    }

    pub fn part(&self, kind: u32) -> Option<&RegionData> {
        self.data.iter().find(|d| d.kind == kind)
    }

    pub fn part_mut(&mut self, kind: u32) -> Option<&mut RegionData> {
        self.data.iter_mut().find(|d| d.kind == kind)
    }

    /// Switch a kind of data on or off. It goes back to its place; new data goes to the end, as in the game's files.
    pub fn enable(&mut self, data: RegionData) {
        let at = self.raw.data.iter().position(|d| d.kind == data.kind).unwrap_or(usize::MAX);
        self.data.insert(at.min(self.data.len()), data);
    }

    pub fn disable(&mut self, kind: u32) -> Option<RegionData> {
        Some(self.data.remove(self.data.iter().position(|d| d.kind == kind)?))
    }
}

impl Session {
    /// Every region by its editor ID.
    pub fn region_rows(&mut self) -> Vec<RegionRow> {
        let forms = self.forms_of(REGN);
        let mut out: Vec<RegionRow> = forms
            .into_iter()
            .filter_map(|g| {
                let (p, rec) = self.shown(g)?;
                let r = Region::decode(&rec.fields().ok()?);
                Some(RegionRow {
                    form: g,
                    edid: self.names_of(p, rec).0,
                    color: color_of(&r),
                    world: r.world.filter(|w| *w != 0).map(|w| self.set.to_global(p, FormId(w))),
                    kinds: r.data.iter().map(|d| d.kind).collect(),
                    areas: r.areas.into_iter().filter_map(|a| a.points).collect(),
                    state: self.state_of(g),
                    deleted: rec.header.flags.has(openck_esp::RecordFlags::DELETED),
                })
            })
            .collect();
        out.sort_by_cached_key(|r| r.edid.to_lowercase());
        out
    }

    /// Take a region apart: the version the active plugin sees.
    pub fn region_form(&self, g: GlobalId) -> Result<RegionForm> {
        let Some((p, rec)) = self.shown(g).filter(|(_, r)| r.sig() == REGN) else { return other(tr!("no region {g}",
            "региона {g} нет")) };
        let mut r = Region::decode(&rec.fields()?);
        map_ids(&mut r, &mut |id| Ok(if id == 0 { 0 } else { self.set.to_global(p, FormId(id)).0 }))?;
        let some = |id: u32| (id != 0).then_some(GlobalId(id));
        let find = |d: &Data, s: &[u8; 4]| d.fields.iter().find(|f| f.sig.0 == *s).map(|f| f.data.clone());
        let data = r
            .data
            .iter()
            .map(|d| {
                // No subrecord is an empty list, one that did not parse is not.
                let part = match d.kind {
                    data_kind::OBJECTS => RegionPart::Objects(if find(d, b"RDOT").is_some() { d.objects() } else { Some(Vec::new()) }),
                    data_kind::WEATHER => RegionPart::Weather(if find(d, b"RDWT").is_some() { d.weathers() } else { Some(Vec::new()) }),
                    data_kind::MAP => RegionPart::Map(find(d, b"RDMP").map_or_else(String::new, |b| match u32_of(&b) {
                        Some(id) if self.localized(p) && b.len() == 4 => self.lstring(p, REGN, Sig(*b"RDMP"), id).unwrap_or_default(),
                        _ => self.encoding.decode(&b),
                    })),
                    data_kind::LAND => RegionPart::Land(find(d, b"ICON").map_or_else(String::new, |b| self.encoding.decode(&b))),
                    data_kind::GRASS => RegionPart::Grass(if find(d, b"RDGS").is_some() { d.grasses() } else { Some(Vec::new()) }),
                    data_kind::SOUND => RegionPart::Sound {
                        music: find(d, b"RDMO").and_then(|b| u32_of(&b)).and_then(some),
                        sounds: if find(d, b"RDSA").is_some() { d.sounds() } else { Some(Vec::new()) },
                    },
                    _ => RegionPart::Other,
                };
                RegionData { kind: d.kind, priority: d.priority, overrides: d.flags & OVERRIDE != 0, part, raw: d.clone() }
            })
            .collect();
        Ok(RegionForm {
            form: Some(g),
            edid: self.names_of(p, rec).0,
            color: color_of(&r),
            border: rec.header.flags.has(BORDER),
            world: r.world.and_then(some),
            areas: r.areas.clone(),
            data,
            raw: r,
        })
    }

    /// Write a region, a new one too, and the XCLR of the cells whose membership it changes: one undo step.
    pub fn region_save(&mut self, form: &RegionForm) -> Result<RegionSaved> {
        self.build_world()?;
        let label = tr!("Region {}", "Регион {}", form.edid);
        self.placing(&label, |s| s.region_write(form))
    }

    fn region_write(&mut self, form: &RegionForm) -> Result<RegionSaved> {
        let p = self.active;
        let old = form.form.map(|g| self.region_form(g)).transpose()?;
        if old.as_ref().is_none_or(|o| o.edid != form.edid) {
            openck_edit::forms::check_edid(&form.edid)?;
            let own = form.form.and_then(|g| self.set.to_local(p, g));
            openck_edit::forms::require_free(&Names::build(&self.set, p), &self.set.plugins[p].plugin, &form.edid, own)?;
        }
        if let Some(g) = form.form {
            self.ensure_override(g)?;
        }
        if let Some(w) = form.world {
            // With all the versions of the world, so that its cells are seen.
            self.masters_of(w)?;
        }
        let mut r = self.region_region(form, old.as_ref())?;
        let mut need = BTreeSet::new();
        map_ids(&mut r, &mut |id| {
            if id != 0 {
                need.insert(self.owner(GlobalId(id))?);
            }
            Ok(id)
        })?;
        self.ensure_masters(need)?;
        map_ids(&mut r, &mut |id| match (id, self.set.to_local(p, GlobalId(id))) {
            (0, _) => Ok(0),
            (_, Some(l)) => Ok(l.0),
            _ => other(tr!("form {id:08X} is not visible to the active plugin",
                "форма {id:08X} не видна активному плагину")),
        })?;
        self.build_world()?;
        let plan = |s: &Session| -> Result<edit::RegionEdit> {
            let strings = &s.strings;
            let lookup: StringLookup = &|q: usize, rec: Sig, sub: Sig, id: u32| Some(strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec());
            let w = s.world.as_ref().unwrap();
            Ok(match form.form {
                Some(g) => edit::plan(w, &s.set, p, g, &r, Some(lookup)).map_err(text)?,
                None => edit::plan_new(w, &s.set, p, &r, Some(lookup)).map_err(text)?,
            })
        };
        let mut e = plan(self)?;
        // The cells are copied by the session: it knows about the strings of a localized plugin.
        let copies: Vec<GlobalId> = e.cells.iter().filter(|c| !c.created && self.set.record(p, c.cell).is_none()).map(|c| c.cell).collect();
        if !copies.is_empty() {
            for c in copies {
                self.ensure_override(c)?;
            }
            self.build_world()?;
            e = plan(self)?;
        }
        let count = |f: &dyn Fn(&edit::CellEdit) -> bool| e.cells.iter().filter(|c| f(c)).count();
        let done = RegionSaved { form: e.region, added: count(&|c| c.added), removed: count(&|c| !c.added), created: count(&|c| c.created) };
        let plugin = &mut self.set.plugins[p].plugin;
        edit::apply(&mut self.history, plugin, e).map_err(text)?;
        self.set.reindex(p)?;
        let Some(local) = self.set.to_local(p, done.form) else { return other(pick("the region did not get into the plugin",
            "регион не попал в плагин")) };
        if old.map_or(form.border, |o| o.border != form.border) {
            self.history.modify(&mut self.set.plugins[p].plugin, local, |rec| {
                rec.header.flags.set(BORDER, form.border);
                Ok::<(), crate::Error>(())
            })??;
            self.set.reindex(p)?;
        }
        if done.created > 0 {
            self.world = None;
        }
        Ok(done)
    }

    /// Take a region out of the active plugin, one of its own with its mark in the cells; an override goes back to the
    /// master's version, and the cells with it.
    pub fn region_delete(&mut self, g: GlobalId) -> Result<()> {
        self.build_world()?;
        let mut form = self.region_form(g)?;
        self.placing(&tr!("Delete Region {}", "Удаление региона {}", form.edid), |s| {
            let p = s.active;
            form.areas.clear();
            if let Some(q) = s.set.chain(g).into_iter().rfind(|q| *q < p)
                && let Some(rec) = s.set.record(q, g)
            {
                form.areas = Region::decode(&rec.fields()?).areas;
            }
            s.region_write(&form)?;
            s.delete(g).map(|_| ())
        })
    }

    /// The record's parts with global FormIDs. What was not edited keeps its bytes.
    fn region_region(&mut self, form: &RegionForm, old: Option<&RegionForm>) -> Result<Region> {
        let mut r = form.raw.clone();
        if old.is_none_or(|o| o.edid != form.edid) {
            let f = field(b"EDID", self.region_text(&form.edid)?);
            match r.head.iter_mut().find(|f| f.sig.0 == *b"EDID") {
                Some(x) => *x = f,
                None => r.head.insert(0, f),
            }
        }
        if old.is_none_or(|o| o.color != form.color) {
            let [a, b, c] = form.color.unwrap_or_default();
            let f = field(b"RCLR", vec![a, b, c, 0]);
            match r.head.iter_mut().find(|f| f.sig.0 == *b"RCLR") {
                Some(x) => *x = f,
                None => r.head.push(f),
            }
        }
        if old.is_none_or(|o| o.world != form.world) {
            r.world = form.world.map(|w| w.0);
        }
        r.areas = form.areas.clone();
        r.data.clear();
        // The copy in the active plugin has a map name of its own: a text or its own string.
        let own = form.form.and_then(|g| self.set.record(self.active, g)).map(|rec| rec.fields()).transpose()?;
        let own_name = own.map(|f| Region::decode(&f)).and_then(|r| r.data.into_iter().flat_map(|d| d.fields).find(|f| f.sig.0 == *b"RDMP"));
        for d in &form.data {
            let was = old.and_then(|o| o.part(d.kind)).filter(|w| w.raw == d.raw);
            let mut x = d.raw.clone();
            x.priority = d.priority;
            x.flags = x.flags & !OVERRIDE | u8::from(d.overrides);
            if was.is_none_or(|w| w.part != d.part) {
                let mut put = |sig: &[u8; 4], b: Option<Vec<u8>>| {
                    let at = x.fields.iter().position(|f| f.sig.0 == *sig);
                    match (at, b) {
                        (Some(i), Some(b)) => x.fields[i] = field(sig, b),
                        (Some(i), None) => _ = x.fields.remove(i),
                        // RDMO goes before RDSA.
                        (None, Some(b)) if sig == b"RDMO" => x.fields.insert(0, field(sig, b)),
                        (None, Some(b)) => x.fields.push(field(sig, b)),
                        (None, None) => {}
                    }
                };
                match &d.part {
                    RegionPart::Map(t) => put(b"RDMP", Some(self.region_name(t)?)),
                    RegionPart::Land(t) => put(b"ICON", if t.is_empty() { None } else { Some(self.region_text(t)?) }),
                    RegionPart::Sound { music, sounds } => {
                        put(b"RDMO", music.map(|m| m.0.to_le_bytes().to_vec()));
                        match sounds {
                            Some(v) if v.is_empty() => put(b"RDSA", None),
                            Some(v) => x.set_sounds(v),
                            None => {}
                        }
                    }
                    // The CK writes an empty one when the list is empty.
                    RegionPart::Grass(Some(v)) => x.set_grasses(v),
                    RegionPart::Weather(Some(v)) if v.is_empty() => put(b"RDWT", None),
                    RegionPart::Weather(Some(v)) => x.set_weathers(v),
                    RegionPart::Objects(Some(v)) if v.is_empty() => put(b"RDOT", None),
                    RegionPart::Objects(Some(v)) => x.set_objects(v),
                    _ => {}
                }
            }
            if d.kind == data_kind::MAP
                && was.is_some_and(|w| w.part == d.part)
                && let (Some(own), Some(f)) = (&own_name, x.fields.iter_mut().find(|f| f.sig.0 == *b"RDMP"))
            {
                *f = own.clone();
            }
            r.data.push(x);
        }
        Ok(r)
    }

    fn region_text(&self, t: &str) -> Result<Vec<u8>> {
        match self.encoding.encode(t) {
            Ok(mut b) => {
                b.push(0);
                Ok(b)
            }
            Err(c) => other(tr!("the encoding of strings has no character '{c}'",
                "в кодировке строк нет символа «{c}»")),
        }
    }

    /// The bytes of a map name: a text, or the number of a new string of a localized plugin.
    fn region_name(&mut self, t: &str) -> Result<Vec<u8>> {
        let p = self.active;
        if !self.localized(p) {
            return self.region_text(t);
        }
        let mut t = self.region_text(t)?;
        t.pop();
        let kind = openck_data::table_for(*b"REGN", *b"RDMP");
        let table = self.strings[p].get_or_insert_with(Default::default).table_mut(kind);
        let id = table.max_id() + 1;
        table.set(id, &t);
        self.adopt_language();
        self.spread_new_string(kind, id, &t, None);
        Ok(id.to_le_bytes().to_vec())
    }

    /// The exterior cells a region touches, by the rule of XCLR.
    pub fn region_cells(&mut self, g: GlobalId) -> Result<Vec<GlobalId>> {
        self.build_world()?;
        let form = self.region_form(g)?;
        let mut cells: Vec<(i32, i32, GlobalId)> = self
            .world
            .as_ref()
            .unwrap()
            .cells
            .values()
            .filter_map(|c| match c.kind {
                openck_world::CellKind::Exterior { world, x, y } if !c.deleted && Some(world) == form.world => Some((y, x, c.id)),
                _ => None,
            })
            .filter(|(y, x, _)| form.areas.iter().any(|a| a.covers(*x, *y)))
            .collect();
        cells.sort_unstable();
        Ok(cells.into_iter().map(|c| c.2).collect())
    }

    /// A new row of the Objects tab, as the CK makes it: the radius is half the diagonal of the object's bounds in plan.
    pub fn region_object(&self, object: GlobalId) -> Object {
        let b = objects::bounds(&self.set, object).unwrap_or_default();
        Object { radius: ((b[3] - b[0]).hypot(b[4] - b[1]) / 2.0) as u16, ..region_object(object) }
    }

    /// The references a region has placed in its cells: those of the active plugin with the mark of the Region system. As
    /// in the CK, the ones of other regions in the same cells are among them.
    pub fn region_generated(&mut self, g: GlobalId) -> Result<Vec<GlobalId>> {
        let cells = self.region_cells(g)?;
        let (w, p) = (self.world.as_ref().unwrap(), self.active);
        let own = |r: &GlobalId| self.set.chain(*r).first() == Some(&p) && self.set.record(p, *r).is_some_and(|x| objects::is_generated(&x.header));
        Ok(cells.into_iter().flat_map(|c| w.refs_in(c)).filter(own).collect())
    }

    /// Take away what [`Session::region_generated`] finds ("Obliterate Now"); how many there were.
    pub fn region_obliterate(&mut self, g: GlobalId) -> Result<usize> {
        let gone = self.region_generated(g)?;
        if !gone.is_empty() {
            self.placing(pick("Clear Region Objects", "Очистка от объектов региона"), |s| s.delete_refs(&gone))?;
        }
        Ok(gone.len())
    }

    /// Place the objects of the region over its cells ("Generate Now"); returns the new references. The region must be in
    /// the plugin as `region_save` left it.
    ///
    /// As in the CK the cells are done anew: what was generated in them goes away, and every region with objects takes its
    /// part, first with its landscape textures, then with the objects.
    pub fn region_generate(&mut self, g: GlobalId, seed: u32) -> Result<Vec<GlobalId>> {
        let form = self.region_form(g)?;
        if !matches!(form.part(data_kind::OBJECTS).map(|d| &d.part), Some(RegionPart::Objects(Some(_)))) {
            return other(pick("the region has no objects", "у региона нет объектов"));
        }
        self.placing(pick("Region Objects", "Объекты региона"), |s| s.region_fill(g, seed, true))
    }

    /// [`Session::region_save`] after an answer "yes" to the CK's question about the objects: the cells the region had are
    /// done anew without it.
    pub fn region_save_clearing(&mut self, form: &RegionForm, seed: u32) -> Result<RegionSaved> {
        self.placing(&tr!("Region {}", "Регион {}", form.edid), |s| {
            if let Some(g) = form.form {
                s.region_fill(g, seed, false)?;
            }
            s.region_save(form)
        })
    }

    /// The same for [`Session::region_delete`].
    pub fn region_delete_clearing(&mut self, g: GlobalId, seed: u32) -> Result<()> {
        let edid = self.region_form(g)?.edid;
        self.placing(&tr!("Delete Region {edid}", "Удаление региона {edid}"), |s| {
            s.region_fill(g, seed, false)?;
            s.region_delete(g)
        })
    }

    /// Do the cells of region `g` anew by all the regions with objects, `with` it or without.
    fn region_fill(&mut self, g: GlobalId, seed: u32, with: bool) -> Result<Vec<GlobalId>> {
        struct One {
            /// FormIDs in the numbering of the active plugin, then global.
            region: Region,
            local: Vec<Object>,
            rows: Vec<Object>,
            lands: Vec<bool>,
            overrides: bool,
        }
        let ids = self.region_cells(g)?;
        self.region_obliterate(g)?;
        let Some(space) = self.region_form(g)?.world else { return other(pick("the region has no world",
            "у региона нет мира")) };
        let w = self.build_world()?;
        let cells: BTreeSet<(i32, i32)> = ids
            .iter()
            .filter_map(|c| match w.cells.get(c)?.kind {
                openck_world::CellKind::Exterior { x, y, .. } => Some((x, y)),
                _ => None,
            })
            .collect();
        let near: Vec<GlobalId> = self
            .region_rows()
            .into_iter()
            .filter(|r| !r.deleted && r.world == Some(space) && (r.form != g || with) && r.kinds.contains(&data_kind::OBJECTS))
            .map(|r| r.form)
            .collect();
        let p = self.active;
        let mut all = Vec::new();
        for r in near {
            let form = self.region_form(r)?;
            if !cells.iter().any(|(x, y)| form.areas.iter().any(|a| a.covers(*x, *y))) {
                continue;
            }
            let Some(d) = form.part(data_kind::OBJECTS) else { continue };
            // The rows of another region that did not parse are passed over.
            let RegionPart::Objects(Some(rows)) = d.part.clone() else { continue };
            self.masters_of(r)?;
            let need: BTreeSet<usize> = rows.iter().map(|o| self.owner(GlobalId(o.object))).collect::<Result<_>>()?;
            self.ensure_masters(need)?;
            let mut local = rows.clone();
            for o in &mut local {
                o.object = match self.set.to_local(p, GlobalId(o.object)) {
                    Some(l) => l.0,
                    None => return other(tr!("form {:08X} is not visible to the active plugin",
                        "форма {:08X} не видна активному плагину", o.object)),
                };
            }
            let region = edit::region(&self.set, p, r, None).map_err(text)?;
            all.push(One { region, lands: objects::lands(&self.set, p, &local), local, rows, overrides: d.overrides });
        }
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        let mut taken = Vec::new();
        let mut placed = Vec::new();
        let shape = |g: GlobalId| openck_world::region::rock::Shape::of(&Nif::parse(&self.fs.read(&self.model_of(g)?.path).ok()??).ok()?);
        for (i, o) in all.iter().enumerate() {
            let within = objects::Within { cells: Some(&cells), taken: &taken, shapes: Some(&shape) };
            let v = objects::scatter_within(&self.set, w, p, &o.region, &o.local, seed.wrapping_add(i as u32), Avoid::default(), objects::Tuning::default(), within).map_err(text)?;
            taken.extend(objects::stood(&self.set, p, &o.local, &v));
            placed.push(v);
        }
        let jobs: Vec<cover::Job> = all.iter().map(|o| cover::Job { region: &o.region, rows: &o.rows, lands: &o.lands, overrides: o.overrides }).collect();
        let mut sources = BTreeSet::new();
        let mut painted = false;
        let land = self.terrain(w, space, Default::default(), |t| {
            cover::textures(t, &mut objects::Ground::new(&self.set, w, space), &cells, &jobs).map_err(text)?;
            for (o, v) in all.iter().zip(&placed) {
                cover::under(t, &self.set, &o.rows, &o.lands, v).map_err(text)?;
            }
            sources = t.sources();
            painted = !t.dirty().is_empty();
            Ok(())
        })?;
        if painted {
            self.store_land(space, land, sources)?;
        }
        let into: BTreeSet<GlobalId> = placed.iter().flatten().map(|x| x.cell).collect();
        for c in into {
            self.masters_of(c)?;
            self.ensure_override(c)?;
        }
        let mut new = Vec::new();
        for (o, v) in all.iter().zip(&placed).filter(|x| !x.1.is_empty()) {
            self.build_world()?;
            let e = objects::plan(&self.set, self.world.as_ref().unwrap(), p, &o.local, v, None).map_err(text)?;
            new.extend(e.refs().map(|r| self.set.to_global(p, r)));
            objects::apply(&mut self.history, &mut self.set.plugins[p].plugin, e).map_err(text)?;
            self.set.reindex(p)?;
            self.world = None;
        }
        Ok(new)
    }
}

/// A new row of the Objects tab for form `object`, with the numbers of the CK. The radius is by the size of the object:
/// [`Session::region_object`].
pub fn region_object(object: GlobalId) -> Object {
    Object {
        object: object.0,
        parent: NO_PARENT,
        unknown: [0; 2],
        density: 30.0,
        clustering: 0,
        slope: [0, 90],
        flags: 0,
        parent_radius: 512,
        radius: 0,
        height: [0.0, 200_000.0],
        sink: [0.0; 2],
        size: 0.0,
        angle: [0; 3],
        tail: [0, 0, 255, 255, 255, 0],
    }
}

fn color_of(r: &Region) -> Option<[u8; 3]> {
    let f = r.head.iter().find(|f| f.sig.0 == *b"RCLR")?;
    let c: [u8; 3] = f.data.get(..3)?.try_into().ok()?;
    (c != [0; 3]).then_some(c)
}

fn text(e: openck_world::region::Error) -> crate::Error {
    crate::Error::Other(e.to_string())
}
