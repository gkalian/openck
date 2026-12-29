//! Mod assets, docs/formats/assets.md.
//!
//! - [`Usage`] — which files the records of the set and the mod files name (NIF → textures, PEX → PEX), and which are
//!   missing;
//! - [`Usage::classify`] — whether a mod file is needed: named, overrides another file, loaded by name, or unused;
//! - [`duplicates`] — files with identical contents;
//! - [`fix::fix_textures`] — texture paths in NIF;
//! - [`needed`] — the loose files a plugin needs in its archive;
//! - [`pack`] — packing a mod folder or a list of files into archives.

pub mod fix;
pub mod pack;
mod usage;

use openck_lang::tr;
pub use usage::{Missing, Needed, Status, Usage, User, needed, owned};

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use openck_data::DataFs;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Data(#[from] openck_data::Error),
    #[error(transparent)]
    Bsa(#[from] openck_data::bsa::Error),
    #[error(transparent)]
    Nif(#[from] openck_mesh::nif::Error),
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error("{0}: {1}")]
    Io(String, std::io::Error),
    #[error("{}", tr!("file {_0} already exists", "файл {_0} уже есть"))]
    Exists(String),
    #[error("{}", tr!("archive {name}: {size} bytes is over 2 GB, the game cannot read it",
        "архив {name}: {size} байт — больше 2 ГБ, игра такой не прочтёт"))]
    TooLarge { name: String, size: u64 },
    #[error("{}", tr!("{_0}: the list of files is damaged, a JSON array is expected",
        "{_0}: список файлов повреждён, ожидается массив JSON"))]
    BadList(String),
    #[error("{}", tr!("archive {_0}: file '{_1}' reads back differently after writing, the archive is deleted",
        "архив {_0}: после записи файл «{_1}» читается иначе, архив удалён"))]
    Verify(String, String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Data folders a path can start with.
const ROOTS: &[&str] = &[
    "meshes\\", "textures\\", "sound\\", "music\\", "scripts\\", "seq\\", "interface\\", "video\\", "strings\\",
    "lodsettings\\", "grass\\", "shadersfx\\", "source\\", "facegen\\", "dialogueviews\\", "skse\\",
];

/// The path of a file in Data as a record or NIF names it: lowercase, `\`, without `Data\`, with the folder added by
/// extension if missing. `None` means it does not look like a file.
pub fn resolve(text: &str) -> Option<String> {
    let t = text.trim_end_matches('\0').trim().to_lowercase().replace('/', "\\");
    let t = t.trim_start_matches('\\');
    let t = t.strip_prefix("data\\").unwrap_or(t);
    let (stem, ext) = t.rsplit_once('.')?;
    if stem.is_empty() || t.contains(['"', '<', '>', '|', '\n', '\t', '*', '?']) {
        return None;
    }
    let root = match ext {
        "nif" | "hkx" | "tri" | "btr" | "bto" | "btt" => "meshes\\",
        "dds" => "textures\\",
        "wav" | "xwm" | "fuz" | "lip" => "sound\\",
        "pex" => "scripts\\",
        "bik" => "video\\",
        "swf" => "interface\\",
        _ => return None,
    };
    // Records sometimes repeat the separator; the game does not mind.
    let mut t = t.to_string();
    while t.contains("\\\\") {
        t = t.replace("\\\\", "\\");
    }
    // Models and textures are always relative to their own folder: `Interface\x.nif` is `Meshes\Interface\x.nif`.
    let rooted = match root {
        "meshes\\" | "textures\\" => t.starts_with(root),
        _ => ROOTS.iter().any(|r| t.starts_with(r)),
    };
    Some(match rooted {
        true => t,
        false => format!("{root}{t}"),
    })
}

/// Whether the file exists. A record names a sound `.wav`, but the disk may hold `.xwm`.
pub fn exists(fs: &DataFs, path: &str) -> bool {
    fs.exists(path)
        || path
            .strip_suffix(".wav")
            .is_some_and(|s| fs.exists(&format!("{s}.xwm")))
}

/// Groups of files with identical contents (empty files are not counted), paths in alphabetical order.
pub fn duplicates(fs: &DataFs, paths: &[String]) -> Result<Vec<Vec<String>>> {
    let mut by_hash: HashMap<(usize, u64), Vec<&String>> = HashMap::new();
    for p in paths {
        let Some(b) = fs.read(p)? else { continue };
        if b.is_empty() {
            continue;
        }
        let mut h = DefaultHasher::new();
        b.hash(&mut h);
        by_hash.entry((b.len(), h.finish())).or_default().push(p);
    }
    let mut out = Vec::new();
    for group in by_hash.into_values().filter(|g| g.len() > 1) {
        // The hash may match by accident: compare the bytes themselves.
        let mut exact: BTreeMap<Vec<u8>, Vec<String>> = BTreeMap::new();
        for p in group {
            if let Some(b) = fs.read(p)? {
                exact.entry(b).or_default().push(p.clone());
            }
        }
        out.extend(exact.into_values().filter(|g| g.len() > 1));
    }
    out.iter_mut().for_each(|g| g.sort());
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests;
