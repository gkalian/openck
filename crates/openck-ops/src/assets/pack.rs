//! Packing a mod folder into archives: `<plugin>.bsa` and `<plugin> - Textures.bsa`, the only ones the game loads by
//! itself.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use openck_data::DataFs;
use openck_data::bsa::{Archive, ArchiveBuilder, presets};
use openck_lang::pick;

use crate::assets::{Error, Result};

/// Why a file did not go into an archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// Lies in the root: plugins, archives, ini, readme.
    Root,
    /// A source or work file (`.psc`, `.psd`, `.blend`…): the game does not need it.
    Source,
    /// A folder the game does not read from archives (SKSE, DialogueViews, Source…).
    LooseOnly,
    /// A name with non-ASCII characters: its encoding in an archive is ambiguous.
    NonAscii,
}

/// What goes where.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// Archive name → (path inside, file on disk), paths in alphabetical order.
    pub archives: BTreeMap<String, BTreeMap<String, PathBuf>>,
    pub skipped: Vec<(PathBuf, Skip)>,
}

/// Folders the game reads from archives.
const PACKED: &[&str] = &[
    "meshes", "textures", "sound", "music", "scripts", "seq", "interface", "strings", "lodsettings", "grass",
    "shadersfx", "facegen",
];
const SOURCES: &[&str] = &[
    "psc", "psd", "xcf", "tga", "blend", "max", "fla", "bak", "tmp", "txt~", "db", "7z", "zip", "rar",
];

/// Maximum archive size in bytes: some game code treats BSA offsets as signed 32-bit.
pub const MAX_ARCHIVE: u64 = 0x7FFF_FFFF;

/// Distribute the files of folder `root` (laid out like Data) into the archives of plugin `plugin`.
pub fn plan(root: &Path, plugin: &str) -> Result<Plan> {
    let stem = plugin.rsplit_once('.').map_or(plugin, |(s, _)| s);
    let mut out = Plan::default();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let io = |e| Error::Io(dir.display().to_string(), e);
        for e in fs::read_dir(&dir).map_err(io)? {
            let e = e.map_err(io)?;
            let path = e.path();
            let kind = e.file_type().map_err(io)?;
            // Links are not followed: they can lead outside the mod folder or into an endless loop.
            if kind.is_dir() {
                stack.push(path);
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let rel = path.strip_prefix(root).unwrap_or(&path);
            let rel = rel.to_string_lossy().replace('/', "\\").to_lowercase();
            match place(&rel) {
                Ok(textures) => {
                    let name = match textures {
                        true => format!("{stem} - Textures.bsa"),
                        false => format!("{stem}.bsa"),
                    };
                    out.archives.entry(name).or_default().insert(rel, path);
                }
                Err(s) => out.skipped.push((path, s)),
            }
        }
    }
    // The game picks up the textures archive even without the main one, and a plugin without either needs no archives.
    out.skipped.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Distribute loose files `files` of Data (paths inside it) into the archives named after `plugin`. A file that is not
/// loose any more is an error: packing around it would lose it silently.
pub fn plan_files<'a>(fs: &DataFs, plugin: &str, files: impl IntoIterator<Item = &'a str>) -> Result<Plan> {
    let stem = plugin.rsplit_once('.').map_or(plugin, |(s, _)| s);
    let mut out = Plan::default();
    for f in files {
        let rel = f.replace('/', "\\").to_lowercase();
        let disk = fs.loose_path(&rel).ok_or_else(|| {
            Error::Io(rel.clone(), std::io::Error::from(std::io::ErrorKind::NotFound))
        })?;
        match place(&rel) {
            Ok(textures) => {
                let name = if textures { format!("{stem} - Textures.bsa") } else { format!("{stem}.bsa") };
                out.archives.entry(name).or_default().insert(rel, disk.to_path_buf());
            }
            Err(s) => out.skipped.push((disk.to_path_buf(), s)),
        }
    }
    Ok(out)
}

/// Whether a file of Data may go into an archive.
pub fn accepts(rel: &str) -> std::result::Result<(), Skip> {
    place(&rel.replace('/', "\\").to_lowercase()).map(|_| ())
}

/// Read the CK's file list (`.achlist`): a JSON array of paths starting with `Data\`. Returns the paths inside Data and
/// how many entries were not such paths.
pub fn read_list(path: &Path) -> Result<(Vec<String>, usize)> {
    let bad = || Error::BadList(path.display().to_string());
    let text = String::from_utf8(read(path)?).map_err(|_| bad())?;
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| bad())?;
    let items = v.as_array().ok_or_else(bad)?;
    let mut out = Vec::new();
    for i in items {
        let Some(s) = i.as_str() else { continue };
        let s = s.replace('/', "\\").to_lowercase();
        // The CK takes what follows `Data\` wherever it stands, so full paths work too.
        if let Some(at) = s.find("data\\").filter(|&a| a == 0 || s.as_bytes()[a - 1] == b'\\') {
            out.push(s[at + 5..].to_string());
        }
    }
    let skipped = items.len() - out.len();
    Ok((out, skipped))
}

/// Write the CK's file list.
pub fn write_list<'a>(path: &Path, files: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let v: Vec<String> = files.into_iter().map(|f| format!("Data\\{f}")).collect();
    let text = serde_json::to_string_pretty(&v).expect("strings always serialize");
    fs::write(path, text).map_err(|e| Error::Io(path.display().to_string(), e))
}

/// `Ok(true)` means the textures archive.
fn place(rel: &str) -> std::result::Result<bool, Skip> {
    let Some((top, rest)) = rel.split_once('\\') else {
        return Err(Skip::Root);
    };
    let ext = rel.rsplit_once('.').map_or("", |(_, e)| e);
    if SOURCES.contains(&ext) || (top == "scripts" && rest.starts_with("source\\")) {
        return Err(Skip::Source);
    }
    if !PACKED.contains(&top) {
        return Err(Skip::LooseOnly);
    }
    if !rel.is_ascii() {
        return Err(Skip::NonAscii);
    }
    Ok(top == "textures")
}

/// Content kinds (file flags). The game ignores them, but Archive.exe writes them.
fn file_flags<'a>(paths: impl Iterator<Item = &'a String>) -> u32 {
    paths.fold(0, |f, p| {
        f | match p.split('\\').next().unwrap_or("") {
            "meshes" => 0x1,
            "textures" => 0x2,
            "interface" => 0x4,
            "sound" if p.starts_with("sound\\voice\\") => 0x10,
            "sound" | "music" => 0x8,
            "shadersfx" => 0x20,
            _ => 0x100,
        }
    })
}

/// What was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

/// Write the archives of the plan into folder `out`. An existing archive is not overwritten unless `overwrite` is set.
/// An
/// archive is written to a temporary file, read back, compared with the source files and only then gets its name.
pub fn write(plan: &Plan, out: &Path, overwrite: bool) -> Result<Vec<Written>> {
    for name in plan.archives.keys() {
        if !overwrite && out.join(name).exists() {
            return Err(Error::Exists(out.join(name).display().to_string()));
        }
    }
    let mut done = Vec::new();
    for (name, files) in &plan.archives {
        let target = out.join(name);
        let tmp = out.join(format!("{name}.openck-tmp"));
        let res = write_one(name, files, &tmp).and_then(|bytes| {
            fs::rename(&tmp, &target).map_err(|e| Error::Io(target.display().to_string(), e))?;
            Ok(bytes)
        });
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        done.push(Written {
            path: target,
            files: files.len(),
            bytes: res?,
        });
    }
    Ok(done)
}

fn read(p: &Path) -> Result<Vec<u8>> {
    fs::read(p).map_err(|e| Error::Io(p.display().to_string(), e))
}

fn write_one(name: &str, files: &BTreeMap<String, PathBuf>, tmp: &Path) -> Result<u64> {
    let textures = files.keys().all(|p| p.starts_with("textures\\"));
    let flags = match textures {
        true => presets::TEXTURES,
        false => presets::MESHES,
    };
    let mut b = ArchiveBuilder::new(flags, file_flags(files.keys()));
    for (p, disk) in files {
        b.add(p.as_bytes(), read(disk)?)?;
    }
    let io = |e| Error::Io(tmp.display().to_string(), e);
    let mut w = BufWriter::new(fs::File::create(tmp).map_err(io)?);
    b.write(&mut w)?;
    w.flush().map_err(io)?;
    w.get_ref().sync_all().map_err(io)?;
    drop(w);
    drop(b);
    let size = fs::metadata(tmp).map_err(io)?.len();
    if size > MAX_ARCHIVE {
        return Err(Error::TooLarge {
            name: name.into(),
            size,
        });
    }
    let a = Archive::open(tmp)?;
    let bad = |p: &str| Error::Verify(name.into(), p.into());
    if a.files.len() != files.len() {
        return Err(bad(pick("the number of files", "число файлов")));
    }
    for i in 0..a.files.len() {
        let p = String::from_utf8_lossy(&a.path_of(i)).to_lowercase();
        let disk = files.get(&p).ok_or_else(|| bad(&p))?;
        if a.read(i)? != read(disk)? {
            return Err(bad(&p));
        }
    }
    Ok(size)
}
