//! Papyrus fragments of a form: the code of a slot (a quest stage, a phase of a scene, an event of a package) is read
//! from the source of the fragment script and written there as the CK does (docs/formats/papyrus.md).

use std::path::PathBuf;

use openck_esp::{FormId, Sig};
use openck_lang::{pick, tr};
use openck_model::defs::MemberDef;
use openck_model::{Path, Value as Field, member_at};
use openck_papyrus::fragments::{AliasProperty, Autocast, Slot, Source, bind, script_name_n, unbind};
use openck_plugins::GlobalId;
use openck_papyrus::vmad::{Object, Property, Value, Vmad, property_flag, show};

use crate::{Form, Result, Session, other};

/// Folders of sources in `Data`; a new script goes to the first that is there, as in the CK of SSE.
const FOLDERS: [&str; 2] = ["Source\\Scripts", "Scripts\\Source"];

/// The fragment in a slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fragment {
    pub script: String,
    pub function: String,
    pub code: String,
    /// The script `kmyQuest` is cast to; quests only.
    pub cast: String,
    /// Where the source lies; `None` if it is not there.
    pub source: Option<PathBuf>,
}

/// An alias of a quest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestAlias {
    pub id: i32,
    pub name: String,
    pub location: bool,
}

impl Form {
    /// The kind of element `i` of a list of several kinds, with its path.
    fn kind_of(&self, list: &[u16], i: u16) -> Option<Path> {
        let el = [list, &[i]].concat();
        matches!(member_at(self.value.def, &el), Some(MemberDef::Union(_))).then_some(())?;
        self.value.items.iter().filter_map(|it| it.path()).find(|p| p.len() > el.len() && p.starts_with(&el)).map(|p| p[..=el.len()].to_vec())
    }
}

impl Session {
    /// The aliases of an open quest, in the order of the record.
    pub fn aliases_of(&self, form: &Form) -> Vec<QuestAlias> {
        let Some(list) = form.list("Aliases").filter(|_| form.sig.0 == *b"QUST") else { return Vec::new() };
        (0..form.value.element_count(&list) as u16)
            .filter_map(|i| {
                let el = form.kind_of(&list, i)?;
                let id = match form.value.get_path(&[&el[..], &[0]].concat())? {
                    Field::Int(x) => *x as i32,
                    _ => return None,
                };
                Some(QuestAlias { id, name: self.form_text(form, &[&el[..], &[1]].concat()), location: el.last() == Some(&1) })
            })
            .collect()
    }

    /// The aliases of a quest as it is saved, in the order of the record.
    pub fn quest_aliases(&self, quest: GlobalId) -> Vec<QuestAlias> {
        let Some((_, f)) = self.shown_fields(quest).filter(|_| self.sig_of(quest) == Some(Sig(*b"QUST"))) else { return Vec::new() };
        openck_conditions::aliases(&f).into_iter().map(|(id, name, location)| QuestAlias { id, name: self.encoding.decode(name), location }).collect()
    }

    pub(crate) fn source_of(&self, script: &str) -> Option<PathBuf> {
        let data = self.game.join("Data");
        // The compiler looks into the other folder first.
        FOLDERS.iter().rev().map(|f| data.join(f).join(format!("{script}.psc"))).find(|p| p.is_file())
    }

    /// Where the source of a new script goes.
    pub(crate) fn new_source(&self, script: &str) -> PathBuf {
        let data = self.game.join("Data");
        let dir = FOLDERS.iter().map(|f| data.join(f)).find(|d| d.is_dir()).unwrap_or_else(|| data.join(FOLDERS[0]));
        dir.join(format!("{script}.psc"))
    }

    /// The fragment bound to a slot of the form.
    pub fn fragment(&self, form: &Form, slot: Slot) -> Result<Option<Fragment>> {
        let v = form.vmad()?;
        let Some(file) = v.fragments.as_ref().map(|f| show(f.file())) else { return Ok(None) };
        let Some(function) = unbind(&mut v.clone(), slot) else { return Ok(None) };
        let mut out = Fragment { script: file, function, ..Fragment::default() };
        out.source = self.source_of(&out.script);
        if let Some(p) = &out.source {
            let src = read(p)?;
            if let Some(f) = src.fragment(&out.function) {
                let code: Vec<String> = f.code.iter().map(|l| self.encoding.decode(&latin(l))).collect();
                out.code = code.join("\n");
                out.cast = f.autocast.as_ref().map_or(String::new(), |a| a.type_name.clone());
            }
        }
        Ok(Some(out))
    }

    /// Write the code of a slot into the source of the fragment script and bind it in the form. The form still has to be
    /// applied and the script compiled; returns its name.
    pub fn set_fragment(&self, form: &mut Form, slot: Slot, code: &str, cast: &str) -> Result<String> {
        let mut v = form.vmad()?;
        let kind = slot.kind();
        let named = v.fragments.as_ref().map(|f| show(f.file())).filter(|f| !f.is_empty());
        let edid = form.path(b"EDID").map_or(String::new(), |p| self.form_text(form, &p));
        // The number by the masters of the plugin, as in the CK, where nothing else is loaded.
        let id = self.local_id(self.active, form.form);
        let script = named.clone().unwrap_or_else(|| {
            let name = |n| script_name_n(kind, "", &edid, id, n);
            let taken = |x: &String| self.source_of(x).is_some() || self.fs.exists(&format!("scripts\\{x}.pex"));
            (0..=u8::MAX).map(name).find(|x| !taken(x)).unwrap_or_else(|| name(0))
        });
        let at = self.source_of(&script);
        let mut src = match &at {
            Some(p) => read(p)?,
            None if named.is_some() && v.fragments.as_ref().is_some_and(|f| !f.functions().is_empty()) => {
                return other(tr!("no source {script}.psc: the other fragments would be lost",
                    "нет исходника {script}.psc: остальные фрагменты пропали бы"));
            }
            None => Source::new(kind, &script),
        };
        let mut lines = Vec::new();
        for l in code.replace("\r\n", "\n").split('\n') {
            // These would end the fragment before its time.
            if l.trim_start().get(..5).is_some_and(|x| x.eq_ignore_ascii_case(";END ")) {
                return other(tr!("the line '{l}' is a service one and cannot be in the code",
                    "строка «{l}» — служебная, в коде её быть не может"));
            }
            match self.encoding.encode(l) {
                Ok(b) => lines.push(b.iter().map(|&c| c as char).collect::<String>()),
                Err(c) => return other(tr!("the code page has no character '{c}'",
                    "в кодовой странице нет знака «{c}»")),
            }
        }
        let cast = (!cast.is_empty()).then(|| Autocast::quest(cast));
        let old = unbind(&mut v.clone(), slot).filter(|f| src.fragment(f).is_some());
        let function = match old {
            Some(name) => {
                if let Some(f) = src.fragment_mut(&name) {
                    f.code = lines;
                    f.autocast = cast;
                }
                name
            }
            None => {
                let l: Vec<&str> = lines.iter().map(String::as_str).collect();
                src.add_fragment(kind, &l, cast)
            }
        };
        bind(&mut v, slot, &script, &function).map_err(|e| crate::Error::Other(e.to_string()))?;
        self.alias_properties(form, &mut v, &mut src);
        let path = at.unwrap_or_else(|| self.new_source(&script));
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| crate::Error::Other(format!("{}: {e}", d.display())))?;
        }
        std::fs::write(&path, src.to_bytes()).map_err(|e| crate::Error::Other(format!("{}: {e}", path.display())))?;
        form.set_vmad(&v)?;
        Ok(script)
    }

    /// Give the script of the fragments another name: its source is written under it, the old file stays. Returns the
    /// name; the script is to be compiled.
    pub fn rename_fragments(&self, form: &mut Form, name: &str) -> Result<String> {
        let mut v = form.vmad()?;
        let Some(old) = v.fragments.as_ref().map(|f| show(f.file())).filter(|f| !f.is_empty()) else { return other(pick("the form has no fragment script",
            "у формы нет скрипта фрагментов")) };
        if !crate::papyrus::is_name(name) {
            return other(tr!("'{name}' is not a script name: Latin letters, digits and _ are needed, the first is not a digit",
                "«{name}» — не имя скрипта: нужны латинские буквы, цифры и _, первой не цифра"));
        }
        if name.eq_ignore_ascii_case(&old) {
            return Ok(old);
        }
        if self.source_of(name).is_some() || self.fs.exists(&format!("scripts\\{name}.pex")) {
            return other(tr!("script {name} already exists", "скрипт {name} уже есть"));
        }
        let Some(at) = self.source_of(&old) else { return other(tr!("no source {old}.psc",
            "нет исходника {old}.psc")) };
        let mut src = read(&at)?;
        src.script = name.into();
        let path = at.with_file_name(format!("{name}.psc"));
        std::fs::write(&path, src.to_bytes()).map_err(|e| crate::Error::Other(format!("{}: {e}", path.display())))?;
        for x in v.scripts.iter_mut().filter(|x| x.name.eq_ignore_ascii_case(old.as_bytes())) {
            x.name = name.into();
        }
        if let Some(f) = &mut v.fragments {
            f.rename(name.as_bytes());
        }
        form.set_vmad(&v)?;
        Ok(name.into())
    }

    /// Regenerate: the code of the slot goes to a new function; the old one stays in the source, where nothing calls it.
    pub fn renew_fragment(&self, form: &mut Form, slot: Slot) -> Result<String> {
        let Some(f) = self.fragment(form, slot)?.filter(|f| f.source.is_some()) else { return other(pick("the fragment has no source",
            "исходника фрагмента нет")) };
        self.drop_fragment(form, slot)?;
        self.set_fragment(form, slot, &f.code, &f.cast)
    }

    /// Take the fragment out of the slot. The function stays in the source, where nothing calls it.
    pub fn drop_fragment(&self, form: &mut Form, slot: Slot) -> Result<()> {
        let mut v = form.vmad()?;
        if unbind(&mut v, slot).is_some() {
            form.set_vmad(&v)?;
        }
        Ok(())
    }

    /// `Alias_<name>` in the script of a quest: every alias has one, set to the alias. What is there stays.
    fn alias_properties(&self, form: &Form, v: &mut Vmad, src: &mut Source) {
        let all = self.aliases_of(form);
        if all.is_empty() {
            return;
        }
        let mut list: Vec<AliasProperty> = src.aliases().cloned().collect();
        let script = src.script.clone();
        for a in &all {
            if a.name.is_empty() || !a.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            if !list.iter().any(|x| x.alias.eq_ignore_ascii_case(&a.name)) {
                let ty = if a.location { "LocationAlias" } else { "ReferenceAlias" };
                list.push(AliasProperty { alias: a.name.clone(), type_name: ty.into() });
            }
            let Some(s) = v.scripts.iter_mut().find(|s| s.name.eq_ignore_ascii_case(script.as_bytes())) else { continue };
            let name = format!("Alias_{}", a.name);
            if s.property(&name).is_none() {
                let value = Value::Object(Object { form: form.form.0, alias: a.id as i16, unused: 0 });
                s.properties.push(Property { name: name.into_bytes(), flags: property_flag::EDITED, value });
            }
        }
        src.set_aliases(&list);
    }

    /// The scenes of a quest with their editor IDs.
    pub fn scenes_of(&mut self, quest: openck_plugins::GlobalId) -> Vec<(openck_plugins::GlobalId, String)> {
        let mut out = Vec::new();
        for g in self.forms_of(Sig(*b"SCEN")) {
            let Some((p, r)) = self.set.winner(g) else { continue };
            let f = r.fields().unwrap_or_default();
            // The packages of actions come before it under the same signature.
            let owner = f.iter().rfind(|x| x.sig.0 == *b"PNAM").and_then(|x| crate::folders::u32_at(&x.data, 0));
            if owner.is_some_and(|x| self.set.to_global(p, FormId(x)) == quest) {
                out.push((g, self.editor_id(g)));
            }
        }
        out.sort_by_cached_key(|x| x.1.to_lowercase());
        out
    }
}

/// The bytes behind a line of a source, which is read as Latin-1.
fn latin(l: &str) -> Vec<u8> {
    l.chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')).collect()
}

fn read(p: &std::path::Path) -> Result<Source> {
    let b = std::fs::read(p).map_err(|e| crate::Error::Other(format!("{}: {e}", p.display())))?;
    Source::parse_bytes(&b).map_err(|e| crate::Error::Other(format!("{}: {e}", p.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Active, OpenOptions};

    /// Fragments of quest stages of the game; writing goes to a folder of its own, not to Data.
    #[test]
    fn stage_fragments() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-fragment-test.esp".into()),
        })
        .unwrap();
        let slots = |v: &Vmad| -> Vec<Slot> {
            let hit = |stage| {
                let slot = Slot::Stage { stage, log_entry: 0 };
                unbind(&mut v.clone(), slot).map(|_| slot)
            };
            (0..=300).filter_map(hit).collect()
        };
        let (mut bound, mut read, mut sample) = (0, 0, None);
        for g in s.forms_of(Sig(*b"QUST")).into_iter().step_by(5) {
            let form = s.open_form(g).unwrap();
            let Ok(v) = form.vmad() else { continue };
            let slots = slots(&v);
            for &slot in &slots {
                let f = s.fragment(&form, slot).unwrap().unwrap();
                bound += 1;
                read += usize::from(!f.code.trim().is_empty());
            }
            if sample.is_none() && slots.len() > 2 && !s.aliases_of(&form).is_empty() {
                let all: Vec<Fragment> = slots.iter().map(|&x| s.fragment(&form, x).unwrap().unwrap()).collect();
                if all.iter().all(|f| f.source.is_some()) {
                    sample = Some((g, slots, all));
                }
            }
        }
        eprintln!("фрагментов стадий {bound}, с кодом {read}");
        assert!(bound > 100, "{bound}");
        let Some((g, slots, all)) = sample else { return eprintln!("исходников нет: запись не проверена") };

        let tmp = std::env::temp_dir().join(format!("openck-fragment-{}", std::process::id()));
        let dir = tmp.join("Data\\Source\\Scripts");
        std::fs::create_dir_all(&dir).unwrap();
        let from = all[0].source.clone().unwrap();
        std::fs::copy(&from, dir.join(from.file_name().unwrap())).unwrap();
        let original = std::fs::read(&from).unwrap();
        s.game = tmp.clone();

        let mut form = s.open_form(g).unwrap();
        // A stage without a fragment gets one, a bound one gets new code, the others stay.
        let new = Slot::Stage { stage: 9999, log_entry: 0 };
        assert_eq!(s.set_fragment(&mut form, new, "SetObjectiveDisplayed(10)\n; done", "").unwrap(), all[0].script);
        s.set_fragment(&mut form, slots[0], "Stop()", "").unwrap();
        assert!(s.set_fragment(&mut form, new, ";END CODE", "").is_err());
        assert!(s.apply(&form).unwrap());
        let mut form = s.open_form(g).unwrap();
        assert_eq!(s.fragment(&form, new).unwrap().unwrap().code, "SetObjectiveDisplayed(10)\n; done");
        assert_eq!(s.fragment(&form, slots[0]).unwrap().unwrap().code, "Stop()");
        for (slot, was) in slots.iter().zip(&all).skip(1) {
            let now = s.fragment(&form, *slot).unwrap().unwrap();
            assert_eq!((&now.function, &now.code, &now.cast), (&was.function, &was.code, &was.cast));
        }
        // Every alias has its property in the script of the quest.
        let v = form.vmad().unwrap();
        let script = v.scripts.iter().find(|x| show(&x.name).eq_ignore_ascii_case(&all[0].script)).unwrap();
        for a in s.aliases_of(&form).iter().filter(|a| a.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
            assert!(a.name.is_empty() || script.property(&format!("Alias_{}", a.name)).is_some(), "{a:?}");
        }
        // Another function with the same code, then another script.
        let was = s.fragment(&form, new).unwrap().unwrap();
        s.renew_fragment(&mut form, new).unwrap();
        let now = s.fragment(&form, new).unwrap().unwrap();
        assert!(now.function != was.function && now.code == was.code && now.script == was.script);
        let mut other = form.clone();
        assert!(s.rename_fragments(&mut other, "1bad").is_err() && s.rename_fragments(&mut other, "a b").is_err());
        s.rename_fragments(&mut other, "OpenCKRenamed").unwrap();
        let f = s.fragment(&other, new).unwrap().unwrap();
        assert!(f.script == "OpenCKRenamed" && f.code == was.code && f.source.unwrap().ends_with("OpenCKRenamed.psc"));
        assert!(other.vmad().unwrap().scripts.iter().any(|x| x.name == b"OpenCKRenamed"));
        assert!(dir.join(from.file_name().unwrap()).is_file());
        s.drop_fragment(&mut form, new).unwrap();
        assert_eq!(s.fragment(&form, new).unwrap(), None);
        s.undo().unwrap();
        assert_eq!(s.fragment(&s.open_form(g).unwrap(), new).unwrap(), None);

        assert_eq!(std::fs::read(&from).unwrap(), original, "исходник игры не тронут");
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
