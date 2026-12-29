//! Computed subrecords brought up to date from the menus: the colour of bodies, the bounds of models, the normals of the
//! land (docs/ck/reports.md).

use openck_calc::modt::Modt;
use openck_esp::{Field, Sig};
use openck_lang::{pick, tr};
use openck_mesh::nif::Nif;
use openck_mesh::nif::scene::scene_from_root;
use openck_plugins::GlobalId;
use openck_world::CellKind;
use openck_world::bounds::{ERROR_MODEL, FurnitureMarkers, ck_recomputes, marker_model, obnd_ammo, obnd_bytes, obnd_furniture, obnd_of, obnd_weapon, scene_bounds};
use openck_world::land::terrain::State;

use crate::{Error, Result, Session};

const QNAM: Sig = Sig(*b"QNAM");
const OBND: Sig = Sig(*b"OBND");

fn other<T>(e: impl Into<String>) -> Result<T> {
    Err(Error::Other(e.into()))
}

fn find<'f>(f: &'f [Field], sig: &[u8; 4]) -> Option<&'f Field> {
    f.iter().find(|x| x.sig.0 == *sig)
}

/// The subrecord with the texture hashes of the model subrecord `sig`.
fn list_of(sig: &[u8; 4]) -> Option<Sig> {
    Some(Sig(*match sig {
        b"MODL" => b"MODT",
        b"MOD2" => b"MO2T",
        b"MOD3" => b"MO3T",
        b"MOD4" => b"MO4T",
        b"MOD5" => b"MO5T",
        b"DMDL" => b"DMDT",
        _ => return None,
    }))
}

/// MODL of an outfit part is a form, not a path.
fn is_nif(d: &[u8]) -> bool {
    let d = d.strip_suffix(b"\0").unwrap_or(d);
    d.len() > 4 && d[d.len() - 4..].eq_ignore_ascii_case(b".nif")
}

/// The file of a model by the path in a record.
fn model_path(d: &[u8]) -> String {
    let path = String::from_utf8_lossy(d).trim_end_matches('\0').to_lowercase().replace('/', "\\");
    format!("meshes\\{}", path.trim_start_matches('\\').trim_start_matches("meshes\\"))
}

impl Session {
    /// The hashes of the textures of a model, as they are written after its path. None if the model is not read.
    pub fn texture_list(&self, model: &[u8]) -> Option<Vec<u8>> {
        if !is_nif(model) {
            return None;
        }
        Some(Modt::of_nif(&Nif::parse(&self.fs.read(&model_path(model)).ok()??).ok()?).encode())
    }

    /// Put a subrecord into a form of the active plugin, copying the form there first: one undo step. `at` tells the
    /// place in the list without it.
    pub(crate) fn put_field(&mut self, label: &str, g: GlobalId, sig: Sig, data: Vec<u8>, at: impl Fn(&[Field]) -> usize) -> Result<()> {
        // `placing` is of cells and does not count this.
        self.looks += 1;
        self.placing(label, |s| {
            s.ensure_override(g)?;
            let Some(mut rec) = s.set.record(s.active, g).cloned() else { return other(tr!("form {g} is not in the active plugin",
                "формы {g} нет в активном плагине")) };
            let mut f = rec.fields()?;
            let was = f.iter().position(|x| x.sig == sig);
            f.retain(|x| x.sig != sig);
            let at = was.unwrap_or_else(|| at(&f)).min(f.len());
            f.insert(at, Field { sig, data: data.into() });
            rec.set_fields(f);
            s.edit_refs(|_, history, plugin| {
                history.replace(plugin, rec.header.form_id, rec)?;
                Ok(Vec::new())
            })?;
            Ok(())
        })
    }

    /// The colour of the body an NPC should have, if it has another one. Of an NPC with the traits of a template the CK
    /// leaves the colour be.
    fn new_tint(&self, npc: GlobalId) -> Option<[f32; 3]> {
        let (_, rec) = self.set.winner(npc)?;
        let f = rec.fields().ok()?;
        let traits = find(&f, b"TPLT").is_some() && find(&f, b"ACBS").and_then(|a| a.data.get(18)).is_some_and(|b| b & 1 != 0);
        if traits {
            return None;
        }
        let new = openck_facegen::tint::body_tint(&self.set, npc).ok()?;
        let old = find(&f, b"QNAM").map_or([None; 3], |q| [0, 4, 8].map(|k| q.data.get(k..k + 4).map(|b| f32::from_le_bytes(b.try_into().unwrap()))));
        // The files of the game differ by one in rounding.
        let same = old.iter().zip(new).all(|(a, b)| a.is_some_and(|a| (a - b).abs() * 255.0 < 1.5));
        (!same).then_some(new)
    }

    /// The NPCs whose body colour does not go with the skin tone of the face.
    pub fn tint_targets(&mut self) -> Vec<GlobalId> {
        let mut all = self.forms_of(Sig(*b"NPC_"));
        all.retain(|g| self.new_tint(*g).is_some());
        all
    }

    /// «Update NPC Body Tint Colors» for one NPC. `false`: it is right already.
    pub fn update_tint(&mut self, npc: GlobalId) -> Result<bool> {
        let Some(c) = self.new_tint(npc) else { return Ok(false) };
        let data = c.iter().flat_map(|v| v.to_le_bytes()).collect();
        let after = |f: &[Field]| f.iter().position(|x| [*b"NAM9", *b"NAMA", *b"TINI"].contains(&x.sig.0)).unwrap_or(f.len());
        self.put_field(pick("Body Color", "Цвет тела"), npc, QNAM, data, after)?;
        Ok(true)
    }

    /// The forms of the active plugin whose bounds are not set: the CK computes only those.
    pub fn bound_targets(&self) -> Vec<GlobalId> {
        let p = self.active;
        let unset = |r: &openck_esp::Record| -> Option<bool> {
            let f = r.fields().ok()?;
            let b: [u8; 12] = find(&f, b"OBND")?.data.get(..12)?.try_into().ok()?;
            Some(ck_recomputes(&std::array::from_fn(|k| i16::from_le_bytes([b[k * 2], b[k * 2 + 1]]))))
        };
        let records = self.set.plugins[p].plugin.records();
        records.into_iter().filter(|r| unset(r) == Some(true)).map(|r| self.set.to_global(p, r.form_id())).collect()
    }

    /// «Update Model Bounds» for one form: its OBND out of its model. `false`: there is nothing to compute.
    pub fn update_bounds(&mut self, g: GlobalId) -> Result<bool> {
        let Some((_, rec)) = self.set.winner(g) else { return other(pick("there is no such form", "такой формы нет")) };
        let (sig, f) = (rec.sig().0, rec.fields()?);
        // On the ground a piece of armour has the male world model.
        let own = find(&f, if sig == *b"ARMO" { b"MOD2" } else { b"MODL" }).map(|m| String::from_utf8_lossy(&m.data).trim_end_matches('\0').to_lowercase()).filter(|m| !m.is_empty());
        let light = find(&f, b"DATA").and_then(|d| d.data.get(12..16)).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        let Some(path) = own.map(|m| format!("meshes\\{}", m.trim_start_matches("meshes\\"))).or_else(|| marker_model(&sig, light).map(String::from)) else { return Ok(false) };
        let read = |path: &str| self.fs.read(path).ok().flatten().and_then(|b| Nif::parse(&b).ok());
        let Some(nif) = read(&path).or_else(|| read(ERROR_MODEL)) else { return other(tr!("model {path} cannot be read",
            "модель {path} не читается")) };
        let new = match &sig {
            b"WEAP" => obnd_weapon(&nif),
            b"AMMO" => obnd_ammo(&nif),
            b"FURN" => {
                let mark = |m: &str| read(&format!(r"meshes\furniture\furnituremarker{m}.nif")).and_then(|n| scene_bounds(&scene_from_root(&n).ok()?));
                match (mark("sit"), mark("lay"), mark("lean")) {
                    (Some(sit), Some(lay), Some(lean)) => obnd_furniture(&nif, &FurnitureMarkers { sit, lay, lean }),
                    _ => obnd_of(&nif),
                }
            }
            _ => obnd_of(&nif),
        };
        let Some(new) = new else { return other(pick("the bounds of the model do not fit in OBND",
            "границы модели не помещаются в OBND")) };
        let data = obnd_bytes(&new).to_vec();
        if find(&f, b"OBND").is_some_and(|b| b.data[..] == data[..]) {
            return Ok(false);
        }
        self.put_field(pick("Model Bounds",
            "Границы модели"), g, OBND, data, |f| f.iter().position(|x| x.sig.0 == *b"EDID").map_or(0, |k| k + 1))?;
        Ok(true)
    }

    /// The forms of the active plugin with a model.
    pub fn texture_targets(&self) -> Vec<GlobalId> {
        let p = self.active;
        let has = |r: &openck_esp::Record| r.fields().is_ok_and(|f| f.iter().any(|x| list_of(&x.sig.0).is_some() && is_nif(&x.data)));
        self.set.plugins[p].plugin.records().into_iter().filter(|r| has(r)).map(|r| self.set.to_global(p, r.form_id())).collect()
    }

    /// «Update Model Texture Lists» for one form: the hashes of the textures after each of its models. `false`: they are
    /// right already.
    pub fn update_textures(&mut self, g: GlobalId) -> Result<bool> {
        let Some(rec) = self.set.record(self.active, g) else { return other(pick("the form is not in the active plugin",
            "формы нет в активном плагине")) };
        let old = rec.fields()?;
        let mut new: Vec<Field> = Vec::with_capacity(old.len());
        let mut fields = old.iter().peekable();
        let mut changed = false;
        while let Some(f) = fields.next() {
            new.push(f.clone());
            let Some(sig) = list_of(&f.sig.0).filter(|_| is_nif(&f.data)) else { continue };
            let have = fields.next_if(|n| n.sig == sig);
            let path = model_path(&f.data);
            let Some(nif) = self.fs.read(&path).ok().flatten().and_then(|b| Nif::parse(&b).ok()) else { return other(tr!("model {path} cannot be read",
                "модель {path} не читается")) };
            let made = Modt::of_nif(&nif);
            // The order of the hashes means nothing: a list with the same ones stays as it is.
            if let Some(h) = have.filter(|h| Modt::decode(&h.data).is_some_and(|m| m.same_set(&made))) {
                new.push(h.clone());
                continue;
            }
            changed = true;
            new.push(Field { sig, data: made.encode().into() });
        }
        if !changed {
            return Ok(false);
        }
        let mut rec = rec.clone();
        rec.set_fields(new);
        self.looks += 1;
        self.placing(pick("Model Texture Lists", "Списки текстур модели"), |s| {
            s.edit_refs(|_, history, plugin| {
                history.replace(plugin, rec.header.form_id, rec)?;
                Ok(Vec::new())
            })
        })?;
        Ok(true)
    }

    /// The cells whose land is in the active plugin.
    pub fn land_targets(&mut self) -> Result<Vec<GlobalId>> {
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        let own = |c: &GlobalId| w.land_of(*c).is_some_and(|l| self.set.record(self.active, l).is_some());
        let mut all: Vec<GlobalId> = w.cells.keys().copied().filter(own).collect();
        all.sort_unstable();
        Ok(all)
    }

    /// «Recalc Land Normals» for one cell. Returns how many landscapes have changed: normals on a side belong to the
    /// neighbour too.
    pub fn update_normals(&mut self, cell: GlobalId) -> Result<usize> {
        self.build_world()?;
        let Some(CellKind::Exterior { world: space, x, y }) = self.world.as_ref().unwrap().cells.get(&cell).map(|c| c.kind) else { return other(pick("a cell of an open world is needed",
            "нужна ячейка открытого мира")) };
        let mut sources = Default::default();
        let mut n = 0;
        let state = self.terrain(self.world.as_ref().unwrap(), space, State::default(), |t| {
            t.cell_normals(x, y)?;
            sources = t.sources();
            n = t.dirty().len();
            Ok(())
        })?;
        if n > 0 {
            self.placing(pick("Landscape Normals", "Нормали ландшафта"), |s| s.store_land(space, state, sources))?;
        }
        Ok(n)
    }
}
