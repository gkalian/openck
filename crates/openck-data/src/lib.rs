//! The Data file system: where to get a resource by path `meshes\clutter\cup.nif`.
//!
//! The order is the game's (docs/formats/bsa.md#правила-для-openck): archives from `sResourceArchiveList` and
//! `sResourceArchiveList2`, then for each plugin in load order `<plugin>.bsa` and
//! `<plugin> - Textures.bsa`. A later archive overrides an earlier one; loose files in `Data\`
//! override all archives (`bInvalidateOlderFiles=1` is the SSE default, so the file date does not matter).
//! Paths are case-insensitive, `/` and `\` are equal. Strings of localized plugins: [`PluginStrings`].

mod ini;
pub mod mo2;
mod strings;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::bsa::{Archive, normalize};
use openck_plugins::LoadOrder;

pub use ini::Ini;
pub use crate::stringtable::Kind as StringsKind;
pub use strings::{PluginStrings, table_for};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Strings {
        path: String,
        #[source]
        source: crate::stringtable::Error,
    },
    #[error("{name}: {source}")]
    Archive {
        name: String,
        #[source]
        source: crate::bsa::Error,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Game/CK settings Data needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Archives from ini in order (`sResourceArchiveList`, then `sResourceArchiveList2`).
    pub archives: Vec<String>,
    /// String language (`sLanguage`), for example `english`.
    pub language: String,
}

impl Settings {
    /// As the CK does: `CreationKit.ini`, with `CreationKitCustom.ini` on top (both in the game root). Whatever is
    /// missing
    /// comes from `Skyrim_Default.ini`. The default language is `english`.
    pub fn from_game(root: &Path) -> Settings {
        let mut ck = Ini::default();
        ck.merge_file(&root.join("CreationKit.ini"));
        ck.merge_file(&root.join("CreationKitCustom.ini"));
        let mut game = Ini::default();
        game.merge_file(&root.join("Skyrim_Default.ini"));
        Settings::from_ini(&ck, &game)
    }

    /// `primary` is the CK ini, `fallback` the game ini.
    pub fn from_ini(primary: &Ini, fallback: &Ini) -> Settings {
        let list = |key: &str| {
            let v = primary.list("Archive", key);
            if v.is_empty() {
                fallback.list("Archive", key)
            } else {
                v
            }
        };
        let mut archives = list("sResourceArchiveList");
        archives.extend(list("sResourceArchiveList2"));
        let language = primary
            .get("General", "sLanguage")
            .or_else(|| fallback.get("General", "sLanguage"))
            .unwrap_or("english")
            .to_lowercase();
        Settings { archives, language }
    }
}

/// Plugin archives in load order: `<name>.bsa`, `<name> - Textures.bsa`.
pub fn plugin_archives(order: &LoadOrder) -> Vec<String> {
    order
        .entries
        .iter()
        .flat_map(|e| {
            let stem = e.name.rsplit_once('.').map_or(e.name.as_str(), |(s, _)| s);
            [format!("{stem}.bsa"), format!("{stem} - Textures.bsa")]
        })
        .collect()
}

/// Where a file comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Loose in Data.
    Loose,
    /// File `file` of archive `archive` (index in [`DataFs::archives`]).
    Archive { archive: u32, file: u32 },
}

pub struct LoadedArchive {
    pub name: String,
    pub archive: Archive,
}

/// The Data file system.
pub struct DataFs {
    pub data_dir: PathBuf,
    /// Folders Data is assembled from, by ascending priority (one without MO2).
    pub layers: Vec<PathBuf>,
    /// Loaded archives in priority order (the last one wins).
    pub archives: Vec<LoadedArchive>,
    /// Archives from the explicit list (ini) that are not in Data. This happens: `Skyrim - Patch.bsa` is in the ini,
    /// but there is no file. Missing plugin archives are normal and do not go here.
    pub missing: Vec<String>,
    /// Path → all sources by ascending priority (the last one is used).
    index: HashMap<Vec<u8>, Vec<Source>>,
    /// Loose path → path on disk (with the real case).
    loose: HashMap<Vec<u8>, PathBuf>,
}

impl DataFs {
    /// The game's Data for a load order: archives from ini, then plugin archives.
    pub fn for_game(game_root: &Path, order: &LoadOrder) -> Result<(DataFs, Settings)> {
        let settings = Settings::from_game(game_root);
        // Archives from ini must exist (otherwise they go to `missing`); plugin archives may be absent.
        let mut names: Vec<(String, bool)> = settings
            .archives
            .iter()
            .map(|n| (n.clone(), true))
            .collect();
        names.extend(plugin_archives(order).into_iter().map(|n| (n, false)));
        let fs = DataFs::open_inner(&[game_root.join("Data")], &names)?;
        Ok((fs, settings))
    }

    /// Data of an MO2 profile: loose files and archives of all layers, the upper one overrides the lower ones.
    pub fn for_profile(game_root: &Path, profile: &mo2::Profile, order: &LoadOrder) -> Result<(DataFs, Settings)> {
        let settings = profile.settings(game_root);
        let mut names: Vec<(String, bool)> = settings.archives.iter().map(|n| (n.clone(), true)).collect();
        names.extend(plugin_archives(order).into_iter().map(|n| (n, false)));
        let fs = DataFs::open_inner(&profile.layers, &names)?;
        Ok((fs, settings))
    }

    /// Open Data with archives `names` (by ascending priority). A repeated name does not load the archive
    /// twice: it keeps its first place. Missing archives go to [`DataFs::missing`]; archives that
    /// cannot be opened (broken, LE) are an error.
    pub fn open(data_dir: &Path, names: &[String]) -> Result<DataFs> {
        let names: Vec<(String, bool)> = names.iter().map(|n| (n.clone(), true)).collect();
        DataFs::open_inner(&[data_dir.to_path_buf()], &names)
    }

    /// `names`: (name, whether the archive must exist).
    fn open_inner(layers: &[PathBuf], names: &[(String, bool)]) -> Result<DataFs> {
        let mut fs = DataFs {
            data_dir: layers.first().cloned().unwrap_or_default(),
            layers: layers.to_vec(),
            archives: Vec::new(),
            missing: Vec::new(),
            index: HashMap::new(),
            loose: HashMap::new(),
        };
        let mut seen = std::collections::HashSet::new();
        for (name, required) in names {
            if !seen.insert(name.to_lowercase()) {
                continue;
            }
            let Some(path) = openck_plugins::find_file(layers, name) else {
                if *required {
                    fs.missing.push(name.clone());
                }
                continue;
            };
            let archive = Archive::open(&path).map_err(|source| Error::Archive {
                name: name.clone(),
                source,
            })?;
            let ai = fs.archives.len() as u32;
            for i in 0..archive.files.len() {
                fs.index
                    .entry(normalize(&archive.path_of(i)))
                    .or_default()
                    .push(Source::Archive {
                        archive: ai,
                        file: i as u32,
                    });
            }
            fs.archives.push(LoadedArchive {
                name: name.clone(),
                archive,
            });
        }
        fs.scan_loose()?;
        Ok(fs)
    }

    /// Re-read loose files (after files in Data changed).
    pub fn rescan_loose(&mut self) -> Result<()> {
        for v in self.index.values_mut() {
            v.retain(|s| *s != Source::Loose);
        }
        self.index.retain(|_, v| !v.is_empty());
        self.loose.clear();
        self.scan_loose()
    }

    /// Loose files are files in Data subfolders (the root holds plugins and archives, which are not resources).
    fn scan_loose(&mut self) -> Result<()> {
        for d in self.layers.clone() {
            self.scan_layer(&d)?;
        }
        Ok(())
    }

    fn scan_layer(&mut self, root: &Path) -> Result<()> {
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| Error::Io { path, source }
        };
        let mut stack = Vec::new();
        for e in std::fs::read_dir(root).map_err(io(root))? {
            let e = e.map_err(io(root))?;
            if e.file_type().map_err(io(&e.path()))?.is_dir() {
                stack.push(e.path());
            }
        }
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).map_err(io(&dir))? {
                let e = e.map_err(io(&dir))?;
                let p = e.path();
                if e.file_type().map_err(io(&p))?.is_dir() {
                    stack.push(p);
                    continue;
                }
                let rel = p.strip_prefix(root).unwrap_or(&p);
                let key = normalize(rel.to_string_lossy().as_bytes());
                // The upper layer replaces the lower layer's file: there is one "loose" source.
                if self.loose.insert(key.clone(), p).is_none() {
                    self.index.entry(key).or_default().push(Source::Loose);
                }
            }
        }
        Ok(())
    }

    /// Where a file comes from (taking overrides into account).
    pub fn source(&self, path: &str) -> Option<Source> {
        self.sources(path).last().copied()
    }

    /// All sources of a file by ascending priority: who overrides whom.
    pub fn sources(&self, path: &str) -> &[Source] {
        self.index
            .get(&normalize(path.as_bytes()))
            .map_or(&[], Vec::as_slice)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.source(path).is_some()
    }

    /// Read a file; `Ok(None)` means there is no such file.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>> {
        let key = normalize(path.as_bytes());
        match self.index.get(&key).and_then(|v| v.last()) {
            None => Ok(None),
            Some(s) => self.read_source(&key, *s).map(Some),
        }
    }

    fn read_source(&self, key: &[u8], s: Source) -> Result<Vec<u8>> {
        match s {
            Source::Loose => {
                let p = &self.loose[key];
                std::fs::read(p).map_err(|source| Error::Io {
                    path: p.clone(),
                    source,
                })
            }
            Source::Archive { archive, file } => {
                let a = &self.archives[archive as usize];
                a.archive
                    .read(file as usize)
                    .map_err(|source| Error::Archive {
                        name: a.name.clone(),
                        source,
                    })
            }
        }
    }

    /// Path of a loose file on disk.
    pub fn loose_path(&self, path: &str) -> Option<&Path> {
        self.loose.get(&normalize(path.as_bytes())).map(PathBuf::as_path)
    }

    /// Where the source lies: `Data` for loose files or the archive name.
    pub fn describe(&self, s: Source) -> &str {
        match s {
            Source::Loose => "Data",
            Source::Archive { archive, .. } => &self.archives[archive as usize].name,
        }
    }

    /// All paths (normalized: lowercase, `\`), unordered.
    pub fn paths(&self) -> impl Iterator<Item = &[u8]> {
        self.index.keys().map(Vec::as_slice)
    }

    /// Paths with a prefix (folder), for example `meshes\clutter\`.
    pub fn paths_under<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a [u8]> + 'a {
        let p = normalize(prefix.as_bytes());
        self.paths().filter(move |k| k.starts_with(&p))
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
}

#[cfg(test)]
mod tests;

pub mod bsa;
pub mod stringtable;
