//! Papyrus scripts of the game for the CK's Papyrus Manager: what is compiled, what has its source, who uses it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use openck_data::Source;
use openck_lang::{pick, tr};
use openck_papyrus::pex::Library;
use openck_papyrus::{Builder, psc, vmad::Vmad};
use openck_plugins::GlobalId;

use crate::{Error, Result, Session, other};

/// Folders with sources, the first one wins: the CK's of SSE lies second, as in [`Builder::for_game`].
pub(crate) const SOURCES: [&str; 2] = ["scripts\\source\\", "source\\scripts\\"];

/// A script of the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// As its source file is written, or as the archive has it.
    pub name: String,
    /// Where the `.pex` in use lies: `Data` or the archive.
    pub compiled: Option<String>,
    /// The `.pex` is a loose file.
    pub loose: bool,
    pub source: Option<PathBuf>,
}

/// What the CK's window «Add Script Property» asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewProperty {
    /// Without `[]`.
    pub ty: String,
    pub array: bool,
    pub name: String,
    pub value: String,
    pub hidden: bool,
    pub conditional: bool,
    pub doc: String,
}

impl Default for NewProperty {
    fn default() -> Self {
        let e = String::new;
        NewProperty { ty: "int".into(), array: false, name: "NewProperty".into(), value: e(), hidden: false, conditional: false, doc: e() }
    }
}

/// What the CK's window «Add New Script» asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewScript {
    pub name: String,
    pub parent: String,
    pub hidden: bool,
    pub conditional: bool,
    pub doc: String,
}

/// Whether the text is a name in Papyrus.
pub(crate) fn is_name(t: &str) -> bool {
    !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn doc_of(t: &str) -> Result<String> {
    let t = t.trim().replace("\r\n", "\n").replace('\n', "\r\n");
    match t.contains('}') {
        true => other(pick("a documentation string cannot have '}'", "в строке документации не может быть «}»")),
        false if t.is_empty() => Ok(t),
        false => Ok(format!("{{{t}}}\r\n")),
    }
}

/// Forms by the lowercase name of the script attached to them, fragments included.
pub type ScriptUses = HashMap<String, Vec<GlobalId>>;

/// Who uses the scripts, brought up to date after an edit by reading the active plugin alone.
#[derive(Clone, Debug, Default)]
pub struct ScriptUseIndex {
    /// The scripts of every form of a plugin, in the order of the file; also of forms another plugin overrides.
    plugins: Vec<Vec<(GlobalId, Vec<String>)>>,
    pub uses: ScriptUses,
}

impl ScriptUseIndex {
    pub fn new(s: &Session) -> ScriptUseIndex {
        let mut out = ScriptUseIndex::default();
        out.refresh(s);
        out
    }

    /// Only the active plugin changes while the set is open; a master may be added to the set.
    pub fn refresh(&mut self, s: &Session) {
        if self.plugins.len() == s.set.plugins.len() {
            self.plugins[s.active] = s.scripted_forms(s.active);
        } else {
            self.plugins = (0..s.set.plugins.len()).map(|p| s.scripted_forms(p)).collect();
        }
        self.uses.clear();
        for (p, forms) in self.plugins.iter().enumerate() {
            for (g, names) in forms.iter().filter(|f| s.set.winner(f.0).is_some_and(|(w, _)| w == p)) {
                for n in names {
                    let users = self.uses.entry(n.clone()).or_default();
                    if users.last() != Some(g) {
                        users.push(*g);
                    }
                }
            }
        }
    }
}

impl Session {
    /// All scripts of the game by name.
    pub fn scripts(&self) -> Vec<Script> {
        let one_level = |p: &[u8], folder: &str, ext: &str| -> Option<String> {
            let s = std::str::from_utf8(p).ok()?.strip_prefix(folder)?.strip_suffix(ext)?;
            (!s.contains('\\')).then(|| s.to_string())
        };
        let mut out: BTreeMap<String, Script> = BTreeMap::new();
        for p in self.fs.paths() {
            if let Some(stem) = one_level(p, "scripts\\", ".pex") {
                let path = String::from_utf8_lossy(p);
                let source = self.fs.source(&path);
                let e = out.entry(stem.clone()).or_insert_with(|| empty(stem));
                e.compiled = source.map(|s| self.fs.describe(s).to_string());
                e.loose = source == Some(Source::Loose);
            }
            for folder in SOURCES {
                let Some(stem) = one_level(p, folder, ".psc") else { continue };
                let Some(disk) = self.fs.loose_path(&format!("{folder}{stem}.psc")) else { continue };
                let e = out.entry(stem.clone()).or_insert_with(|| empty(stem));
                if e.source.is_none() || folder == SOURCES[0] {
                    if let Some(n) = disk.file_stem() {
                        e.name = n.to_string_lossy().into_owned();
                    }
                    e.source = Some(disk.to_path_buf());
                }
            }
        }
        out.into_values().collect()
    }

    /// Which forms have which scripts, by the last version of each form.
    pub fn script_uses(&self) -> ScriptUses {
        ScriptUseIndex::new(self).uses
    }

    /// The forms of a plugin with scripts and the lowercase names of these.
    fn scripted_forms(&self, p: usize) -> Vec<(GlobalId, Vec<String>)> {
        let one = |r: &openck_esp::Record| {
            let body = r.decompressed().ok()?;
            // Most records have no scripts: they are not parsed.
            if !body.windows(4).any(|w| w == b"VMAD") {
                return None;
            }
            let fields = r.fields().ok()?;
            let v = Vmad::decode(&fields.iter().find(|f| f.sig.0 == *b"VMAD")?.data, r.sig()).ok()?;
            let names = v.all_scripts().map(|s| &s.name[..]).chain(v.fragments.as_ref().map(|f| f.file()));
            let names: Vec<String> = names.filter(|n| !n.is_empty()).map(|n| String::from_utf8_lossy(n).to_lowercase()).collect();
            (!names.is_empty()).then(|| (self.set.to_global(p, r.form_id()), names))
        };
        let records = self.set.plugins[p].plugin.records();
        // The game's masters are hundreds of megabytes.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let part = records.len().div_ceil(threads).max(2000);
        std::thread::scope(|t| {
            let all: Vec<_> = records.chunks(part).map(|c| t.spawn(move || c.iter().filter_map(|r| one(r)).collect::<Vec<_>>())).collect();
            all.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
        })
    }

    /// The lowercase names of the compiled scripts marked `hidden`: the CK does not offer them.
    pub fn hidden_scripts(&self, scripts: &[String]) -> HashSet<String> {
        let one = |part: &[String]| {
            let lib = Library::new(&self.fs);
            part.iter().filter(|n| lib.get(n).is_some_and(|i| i.has_flag("hidden"))).map(|n| n.to_lowercase()).collect::<Vec<_>>()
        };
        // Thousands of small files of an archive.
        let part = scripts.len().div_ceil(4).max(1);
        std::thread::scope(|t| {
            let all: Vec<_> = scripts.chunks(part).map(|p| t.spawn(move || one(p))).collect();
            all.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
        })
    }

    /// Whether the script itself is marked `conditional`: only then may its properties be.
    pub fn script_conditional(&self, script: &str) -> bool {
        Library::new(&self.fs).get(script).is_some_and(|i| i.has_flag("conditional"))
    }

    /// The source of a script, if it may be written.
    pub fn script_source(&self, script: &str) -> Option<PathBuf> {
        self.source_of(script).filter(|p| std::fs::metadata(p).is_ok_and(|m| !m.permissions().readonly()))
    }

    /// «Add Property»: declare a property at the end of the source of the script, as the CK does; the old source goes to
    /// the backups. The script is to be compiled.
    pub fn add_property(&self, script: &str, p: &NewProperty) -> Result<PathBuf> {
        let Some(path) = self.script_source(script) else {
            return other(tr!("there is no source {script}.psc or it cannot be edited: there is nowhere to add the property",
                "исходника {script}.psc нет или его нельзя править: свойство добавить некуда"));
        };
        if !is_name(&p.name) {
            return other(tr!("'{}' is not a property name: Latin letters, digits and _ are needed, the first is not a digit",
                "«{}» — не имя свойства: нужны латинские буквы, цифры и _, первой не цифра", p.name));
        }
        let ty = p.ty.trim();
        if !is_name(ty) {
            return other(tr!("'{ty}' is not a type", "«{ty}» — не тип"));
        }
        if self.script_props_all(script).iter().any(|x| x.eq_ignore_ascii_case(&p.name)) {
            return other(tr!("the script already has the property {}", "свойство {} у скрипта уже есть", p.name));
        }
        let mut value = p.value.trim().to_string();
        if !value.is_empty() && ty.eq_ignore_ascii_case("string") && !p.array && !value.starts_with('"') {
            value = format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""));
        }
        let mut line = format!("{ty}{} Property {}", if p.array { "[]" } else { "" }, p.name);
        for (on, t) in [(!value.is_empty(), format!("= {value}")), (true, "Auto".into()), (p.hidden, "Hidden".into()), (p.conditional, "Conditional".into())] {
            if on {
                line = format!("{line} {t}");
            }
        }
        let text = format!("\r\n{line}\r\n{}", doc_of(&p.doc)?);
        let old = std::fs::read(&path).map_err(|e| Error::Other(format!("{}: {e}", path.display())))?;
        let more = self.encoding.encode(&text).map_err(|c| Error::Other(tr!("the code page has no character '{c}'",
            "в кодовой странице нет знака «{c}»")))?;
        let new = [&old[..], &more].concat();
        let (tree, errors) = psc::parse(&new);
        // What was wrong before is not the property's.
        if let Some(e) = errors.iter().find(|e| e.span.to as usize > old.len()) {
            return other(tr!("the property cannot be declared this way: {}",
                "так свойство не объявить: {}", e.text));
        }
        if !tree.properties.iter().any(|x| x.name.text.eq_ignore_ascii_case(&p.name)) {
            return other(pick("the source is not parsed: the property would not get into the script",
                "исходник не разбирается: свойство не попало бы в скрипт"));
        }
        self.write_source(&path, &new)?;
        Ok(path)
    }

    /// «New Script»: a source with the name, the parent and the flags. The script is to be compiled.
    pub fn new_script(&self, n: &NewScript) -> Result<PathBuf> {
        if !is_name(&n.name) {
            return other(tr!("'{}' is not a script name: Latin letters, digits and _ are needed, the first is not a digit",
                "«{}» — не имя скрипта: нужны латинские буквы, цифры и _, первой не цифра", n.name));
        }
        if self.source_of(&n.name).is_some() || self.fs.exists(&format!("scripts\\{}.pex", n.name)) {
            return other(tr!("script {} already exists", "скрипт {} уже есть", n.name));
        }
        let parent = n.parent.trim();
        if !parent.is_empty() && !is_name(parent) {
            return other(tr!("'{parent}' is not a script name", "«{parent}» — не имя скрипта"));
        }
        let mut line = format!("Scriptname {}", n.name);
        for (on, t) in [(!parent.is_empty(), format!("extends {parent}")), (n.hidden, "Hidden".into()), (n.conditional, "Conditional".into())] {
            if on {
                line = format!("{line} {t}");
            }
        }
        let text = format!("{line}\r\n{}", doc_of(&n.doc)?);
        let bytes = self.encoding.encode(&text).map_err(|c| Error::Other(tr!("the code page has no character '{c}'",
            "в кодовой странице нет знака «{c}»")))?;
        let path = self.new_source(&n.name);
        self.write_source(&path, &bytes)?;
        Ok(path)
    }

    fn write_source(&self, path: &std::path::Path, bytes: &[u8]) -> Result<()> {
        self.script_desk().write(path, bytes)
    }

    /// The names of all properties of a script and its parents, compiled or only written.
    fn script_props_all(&self, script: &str) -> Vec<String> {
        let mut out: Vec<String> = Library::new(&self.fs).chain(script).0.iter().flat_map(|c| &c.properties).map(|p| p.name.clone()).collect();
        if let Some(b) = self.source_of(script).and_then(|p| std::fs::read(p).ok()) {
            out.extend(psc::parse(&b).0.properties.into_iter().map(|p| p.name.text));
        }
        out
    }

    /// The game's Papyrus compiler or, without it, our own; the output goes to `Data\Scripts`, as the CK's does.
    pub fn compiler(&self) -> Result<Builder> {
        Builder::for_game(&self.game).map_err(|e| Error::Other(e.to_string()))
    }
}

fn empty(name: String) -> Script {
    Script { name, compiled: None, loose: false, source: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Active, OpenOptions};

    fn write(at: PathBuf, b: &[u8]) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, b).unwrap();
    }

    /// Scripts of our own: the hidden one is known, a property goes to the end of the source, a new script gets a file.
    #[test]
    fn properties_and_scripts_are_written() {
        let root = std::env::temp_dir().join(format!("openck-psc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("Data").join("Source").join("Scripts");
        let was = "Scriptname Based Hidden\r\n\r\nint Property Old Auto\r\n";
        write(folder.join("Based.psc"), was.as_bytes());
        write(folder.join("Child.psc"), b"Scriptname Child extends Based Conditional");
        let lib = psc::Library::new(std::slice::from_ref(&folder));
        let stamp = psc::Stamp { compiled: 0, modified: 0, user: String::new(), machine: String::new() };
        for n in ["Based", "Child"] {
            write(root.join("Data").join("Scripts").join(format!("{n}.pex")), &psc::compile(&lib, n, &stamp).unwrap().encode());
        }
        let s = Session::open(&OpenOptions { game: root.clone(), plugins: vec![], active: Active::New("T.esp".into()) }).unwrap();
        let names: Vec<String> = s.scripts().into_iter().map(|x| x.name).collect();
        assert_eq!(names, ["Based", "Child"]);
        assert_eq!(s.hidden_scripts(&names), HashSet::from(["based".to_string()]));
        assert!(s.script_conditional("Child") && !s.script_conditional("Based"));

        let p = NewProperty { name: "Words".into(), ty: "string".into(), value: "a \"b\"".into(), conditional: true, doc: "Two\nlines".into(), ..NewProperty::default() };
        s.add_property("Child", &p).unwrap();
        let text = std::fs::read_to_string(folder.join("Child.psc")).unwrap();
        assert_eq!(text, "Scriptname Child extends Based Conditional\r\nstring Property Words = \"a \\\"b\\\"\" Auto Conditional\r\n{Two\r\nlines}\r\n");
        s.add_property("Child", &NewProperty { name: "Many".into(), ty: "Form".into(), array: true, hidden: true, ..NewProperty::default() }).unwrap();
        assert!(std::fs::read_to_string(folder.join("Child.psc")).unwrap().ends_with("\r\nForm[] Property Many Auto Hidden\r\n"));
        // Twice, of the parent, with a wrong name, with a wrong value, without a source.
        let bad = |script: &str, name: &str, value: &str| s.add_property(script, &NewProperty { name: name.into(), value: value.into(), ..NewProperty::default() }).is_err();
        assert!(bad("Child", "words", "") && bad("Child", "OLD", "") && bad("Child", "1x", "") && bad("Child", "X", "= 5") && bad("Nobody", "X", ""));
        assert!(s.add_property("Child", &NewProperty { doc: "}".into(), ..NewProperty::default() }).is_err());
        assert_eq!(std::fs::read_to_string(folder.join("Based.psc")).unwrap(), was);
        assert!(std::fs::read_dir(root.join("OpenCK_backup").join("Scripts")).unwrap().count() > 0);

        let n = NewScript { name: "Third".into(), parent: "Child".into(), hidden: true, doc: "Doc".into(), ..NewScript::default() };
        let at = s.new_script(&n).unwrap();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "Scriptname Third extends Child Hidden\r\n{Doc}\r\n");
        assert!(at.starts_with(&folder) && s.new_script(&n).is_err() && s.new_script(&NewScript { name: "a b".into(), ..n }).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
