//! Who names which files.

use std::collections::{BTreeMap, HashSet};

use openck_data::{DataFs, Source};
use openck_esp::{FormId, RecordFlags, Sig};
use openck_model::{Item, Value};
use openck_mesh::nif::Nif;
use openck_papyrus::pex::Pex;
use openck_plugins::PluginSet;

use crate::assets::{Result, exists, resolve};

/// Who names a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum User {
    /// A plugin record (index in the set, FormID as in the file).
    Record(usize, FormId, Sig),
    /// A Data file.
    File(String),
}

/// A named file that does not exist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub path: String,
    pub users: Vec<User>,
}

/// Whether a mod file is needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Status {
    /// Named by a record or another file.
    Used,
    /// Overrides a file of another archive or a loose file: replaces someone else's asset.
    Override,
    /// The game finds such files by name (voice, FaceGen, LOD, animations…): references cannot tell.
    ByName,
    /// Nobody names it.
    Unused,
}

/// Files the mod provides: from the archives `archives` and, if `loose`, loose files. In alphabetical order.
pub fn owned(fs: &DataFs, archives: &[&str], loose: bool) -> Vec<String> {
    let own = |s: &Source| match s {
        Source::Loose => loose,
        a => archives.iter().any(|n| n.eq_ignore_ascii_case(fs.describe(*a))),
    };
    let mut out: Vec<String> = fs
        .paths()
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .filter(|p| fs.sources(p).iter().any(own))
        .collect();
    out.sort();
    out
}

#[derive(Debug, Default)]
pub struct Usage {
    users: BTreeMap<String, Vec<User>>,
    /// Files that failed to parse (damaged NIF and PEX): path and reason.
    pub broken: Vec<(String, String)>,
}

fn strings(v: &Value, f: &mut dyn FnMut(&[u8])) {
    match v {
        Value::Str(s) => f(s.split(|c| *c == 0).next().unwrap_or(s)),
        Value::Struct(a) | Value::Array(a) => a.iter().for_each(|x| strings(x, f)),
        Value::Union(_, x) => strings(x, f),
        _ => {}
    }
}

impl Usage {
    /// Collect references from all records of the set and from the files `files` (usually [`owned`]). Game files are
    /// not
    /// scanned: they can reference a mod file only if it overrides their own.
    pub fn build(set: &PluginSet, fs: &DataFs, files: &[String]) -> Result<Usage> {
        let mut u = Usage::default();
        for (p, l) in set.plugins.iter().enumerate() {
            u.plugin(p, &l.plugin)?;
        }
        for f in files {
            u.file(fs, f)?;
        }
        u.users.values_mut().for_each(|v| {
            v.sort();
            v.dedup();
        });
        Ok(u)
    }

    fn add(&mut self, text: &[u8], user: User) {
        if let Some(p) = resolve(&String::from_utf8_lossy(text)) {
            self.users.entry(p).or_default().push(user);
        }
    }

    fn plugin(&mut self, p: usize, plugin: &openck_esp::Plugin) -> Result<()> {
        let localized = plugin.flags().has(RecordFlags::LOCALIZED);
        let mut err = None;
        plugin.visit(|_, r| {
            if err.is_some() || matches!(&r.sig().0, b"LAND" | b"NAVM" | b"NAVI") {
                return;
            }
            if let Err(e) = self.record(p, r, localized) {
                err = Some(e);
            }
        });
        err.map_or(Ok(()), Err)
    }

    fn record(&mut self, p: usize, r: &openck_esp::Record, localized: bool) -> Result<()> {
        let user = User::Record(p, r.form_id(), r.sig());
        // Many records can carry a string with a dot; parse by schema only those that do.
        let body = r.decompressed()?;
        let has_dot = body.windows(4).any(|w| {
            w[0] == b'.' && w[1..].iter().all(|c| c.is_ascii_alphanumeric())
        });
        for f in r.fields()? {
            if f.sig.0 == *b"VMAD"
                && let Ok(v) = openck_papyrus::vmad::Vmad::decode(&f.data, r.sig())
            {
                let mut names: Vec<&[u8]> = v.all_scripts().map(|s| &s.name[..]).collect();
                if let Some(fr) = &v.fragments {
                    names.push(fr.file());
                }
                for n in names.into_iter().filter(|n| !n.is_empty()) {
                    let path = openck_papyrus::vmad::pex_path(&String::from_utf8_lossy(n));
                    self.add(path.as_bytes(), user.clone());
                }
            }
        }
        if !has_dot {
            return Ok(());
        }
        let Ok(Some(v)) = openck_model::decode(r, localized) else {
            return Ok(());
        };
        for it in &v.items {
            if let Item::Sub { value, .. } = it {
                strings(value, &mut |s| self.add(s, user.clone()));
            }
        }
        Ok(())
    }

    fn file(&mut self, fs: &DataFs, path: &str) -> Result<()> {
        let me = || User::File(path.to_string());
        if [".nif", ".btr", ".bto"].iter().any(|e| path.ends_with(e)) {
            let Some(b) = fs.read(path)? else { return Ok(()) };
            match Nif::parse(&b) {
                Ok(n) => {
                    for t in n.texture_refs() {
                        self.add(&t.path, me());
                    }
                    // Node names in the same table often end in `.nif`, but they are not references.
                    for ext in [".hkx", ".tri"] {
                        for s in n.file_strings(ext) {
                            self.add(s, me());
                        }
                    }
                }
                Err(e) => self.broken.push((path.into(), e.to_string())),
            }
        } else if path.ends_with(".pex") {
            let Some(b) = fs.read(path)? else { return Ok(()) };
            match Pex::decode(&b) {
                // The name of every type a script works with is in its string table. Function names go there too,
                // so only strings that have a file are taken.
                Ok(x) => {
                    for s in &x.strings {
                        let p = openck_papyrus::vmad::pex_path(&String::from_utf8_lossy(s)).to_lowercase();
                        if !s.is_empty() && p != path && fs.exists(&p) {
                            self.add(p.as_bytes(), me());
                        }
                    }
                }
                Err(e) => self.broken.push((path.into(), e.to_string())),
            }
        }
        Ok(())
    }

    /// Who names a file.
    pub fn users(&self, path: &str) -> &[User] {
        self.users.get(path).map_or(&[], Vec::as_slice)
    }

    /// All named files.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.users.keys().map(String::as_str)
    }

    /// Named files that do not exist. `user` selects whose references to check (for example, records of the active
    /// plugin).
    pub fn missing(&self, fs: &DataFs, user: impl Fn(&User) -> bool) -> Vec<Missing> {
        self.users
            .iter()
            .filter(|(p, _)| !exists(fs, p))
            .filter_map(|(p, us)| {
                let users: Vec<User> = us.iter().filter(|u| user(u)).cloned().collect();
                (!users.is_empty()).then(|| Missing {
                    path: p.clone(),
                    users,
                })
            })
            .collect()
    }

    /// Whether a mod file is needed.
    pub fn classify(&self, fs: &DataFs, path: &str) -> Status {
        if !self.users(path).is_empty() || self.related(path) {
            Status::Used
        } else if fs.sources(path).len() > 1 {
            Status::Override
        } else if by_name(path) {
            Status::ByName
        } else {
            Status::Unused
        }
    }

    /// A file named through a sibling: the second weight model (`_0`/`_1`), first-person view, `.xwm` sound instead of
    /// `.wav`.
    fn related(&self, path: &str) -> bool {
        let Some((stem, ext)) = path.rsplit_once('.') else { return false };
        let used = |p: String| !self.users(&p).is_empty();
        match ext {
            "nif" => match (stem.strip_suffix("_0"), stem.strip_suffix("_1")) {
                (Some(s), _) => used(format!("{s}_1.nif")),
                (_, Some(s)) => used(format!("{s}_0.nif")),
                _ => false,
            },
            "tri" => {
                // Body and race morphs lie next to the model under its name.
                used(format!("{stem}.nif"))
            }
            "xwm" => used(format!("{stem}.wav")),
            _ => false,
        }
    }

    /// Mod files nobody names.
    pub fn unused(&self, fs: &DataFs, files: &[String]) -> Vec<String> {
        files
            .iter()
            .filter(|f| self.classify(fs, f) == Status::Unused)
            .cloned()
            .collect()
    }

    /// Files named only by unused files: they go away with them. Iterated until stable.
    pub fn unused_deep(&self, fs: &DataFs, files: &[String]) -> Vec<String> {
        let mut dead: HashSet<String> = self.unused(fs, files).into_iter().collect();
        loop {
            let more: Vec<String> = files
                .iter()
                .filter(|f| !dead.contains(*f) && fs.sources(f).len() == 1 && !by_name(f))
                .filter(|f| {
                    let us = self.users(f);
                    !us.is_empty()
                        && us.iter().all(|u| matches!(u, User::File(x) if dead.contains(x) || x == *f))
                })
                .cloned()
                .collect();
            if more.is_empty() {
                break;
            }
            dead.extend(more);
        }
        let mut out: Vec<String> = dead.into_iter().collect();
        out.sort();
        out
    }
}

fn by_name(path: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "sound\\voice\\",
        "seq\\",
        "strings\\",
        "interface\\",
        "lodsettings\\",
        "grass\\",
        "shadersfx\\",
        "source\\",
        "scripts\\source\\",
        "dialogueviews\\",
        "skse\\",
        "video\\",
        "textures\\terrain\\",
        "textures\\lod\\",
        "textures\\landscape\\mountains\\lod\\",
        "meshes\\terrain\\",
        "meshes\\lod\\",
        "textures\\interface\\",
    ];
    PREFIXES.iter().any(|p| path.starts_with(p))
        || path.contains("\\facegendata\\")
        // Animations and behaviors: behavior graphs inside hkx name them.
        || path.ends_with(".hkx")
        // Animation descriptions next to them.
        || path.starts_with("meshes\\animationdata\\")
        || path.starts_with("meshes\\animationsetdata\\")
}

/// Loose files a plugin needs, for its archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needed {
    /// In alphabetical order.
    pub files: Vec<String>,
    /// Loose files that replace a file of someone else's archive: named by the plugin, but most likely another mod's,
    /// so they are only reported.
    pub foreign: Vec<String>,
}

/// Loose files that plugin `p` and the files it names need: models and their textures, scripts, sounds, and what the
/// game finds by the plugin's name (voice, FaceGen, SEQ, strings).
pub fn needed(set: &PluginSet, fs: &DataFs, p: usize) -> Result<Needed> {
    let l = &set.plugins[p];
    let name = l.entry.name.to_lowercase();
    let stem = name.rsplit_once('.').map_or(&name[..], |(s, _)| s);
    let mine = |s: &Source| {
        let a = fs.describe(*s).to_lowercase();
        a == format!("{stem}.bsa") || a == format!("{stem} - textures.bsa")
    };
    let mut u = Usage::default();
    u.plugin(p, &l.plugin)?;
    let mut todo: Vec<String> = u.users.keys().cloned().collect();
    let folders = [
        format!("sound\\voice\\{name}\\"),
        format!("meshes\\actors\\character\\facegendata\\facegeom\\{name}\\"),
        format!("textures\\actors\\character\\facegendata\\facetint\\{name}\\"),
        format!("seq\\{stem}.seq"),
        format!("strings\\{stem}_"),
        format!("interface\\translations\\{stem}_"),
    ];
    todo.extend(
        fs.paths()
            .filter(|k| folders.iter().any(|f| k.starts_with(f.as_bytes())))
            .map(|k| String::from_utf8_lossy(k).into_owned()),
    );
    let (mut out, mut seen) = (Needed::default(), HashSet::new());
    while let Some(f) = todo.pop() {
        if !seen.insert(f.clone()) {
            continue;
        }
        if let Some((s, ext)) = f.rsplit_once('.') {
            match ext {
                "nif" if s.ends_with("_0") || s.ends_with("_1") => {
                    let other = if s.ends_with('0') { '1' } else { '0' };
                    todo.push(format!("{}{other}.nif", &s[..s.len() - 1]));
                }
                "wav" => todo.push(format!("{s}.xwm")),
                _ => {}
            }
        }
        match fs.sources(&f).split_last() {
            Some((Source::Loose, below)) if !below.iter().all(mine) => {
                out.foreign.push(f);
                continue;
            }
            Some((Source::Loose, _)) => out.files.push(f.clone()),
            // Already packed, but what it names may be loose.
            Some((s, _)) if mine(s) => {}
            _ => continue,
        }
        let mut inner = Usage::default();
        inner.file(fs, &f)?;
        todo.extend(inner.users.into_keys());
    }
    out.files.sort();
    out.foreign.sort();
    Ok(out)
}
