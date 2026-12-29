//! A folder for git: `plugin.json` (header, TES4 and the group tree with paths instead of records) and a file per
//! record: `WEAP/IronSword.json`. The file name is the editor ID if it fits a file name and is not taken;
//! otherwise the FormID (`Skyrim.esm_012345`).
//!
//! Exporting again into the same folder rewrites only changed files and removes files of records
//! that no longer exist. Only `plugin.json` and `*.json` in type folders are touched: `.git`, README and
//! everything else stay as is. Export does not write into a non-empty folder without `plugin.json`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use openck_esp::{Plugin, Record, Sig, is_nested_type};
use openck_lang::{pick, tr};
use serde_json::Value as Json;

use crate::codec::Codec;
use crate::record::{sig_parse, sig_str};
use crate::tree::{read_doc, record_name, write_doc};
use crate::{Error, ExportOptions, Records, Report, Result};

/// Name of the folder's index file.
pub const INDEX: &str = "plugin.json";

/// Result of exporting into a folder.
#[derive(Debug)]
pub struct DirReport {
    pub report: Report,
    /// Files written (new or changed), including `plugin.json`.
    pub written: usize,
    /// Files without changes.
    pub unchanged: usize,
    /// Removed files of records that no longer exist.
    pub removed: usize,
}

/// Result of importing a folder.
#[derive(Debug)]
pub struct DirImport {
    pub plugin: Plugin,
    /// Record files missing from `plugin.json`: appended to the end of their top groups.
    pub added: Vec<String>,
}

fn err(path: &Path, msg: impl Into<String>) -> Error {
    Error::File {
        path: path.to_path_buf(),
        msg: msg.into(),
    }
}

/// Is the folder a record type (`WEAP`, `0x…`)?
fn is_type_dir(name: &str) -> bool {
    sig_parse(name).is_ok_and(|s| sig_str(s) == name)
}

/// The editor ID fits a file name: Latin letters, digits, `_`, `-`, not a Windows device name.
fn file_safe(s: &str) -> bool {
    const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let up = s.to_ascii_uppercase();
    let device = RESERVED.contains(&up.as_str())
        || ((up.starts_with("COM") || up.starts_with("LPT"))
            && up.len() == 4
            && up.as_bytes()[3].is_ascii_digit());
    !s.is_empty()
        && s.len() <= 100
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        && !device
}

fn edid(rec: &Record) -> Option<String> {
    let fs = rec.fields().ok()?;
    let f = fs.iter().find(|f| f.sig == Sig::new(b"EDID"))?;
    let b = f.data.split(|&c| c == 0).next()?;
    std::str::from_utf8(b).ok().map(str::to_string)
}

fn form_name(codec: &Codec, rec: &Record) -> String {
    match codec.form_to_json(rec.form_id().0) {
        Json::String(s) => s.replace(':', "_"),
        _ => "0x00000000".into(),
    }
}

/// Write the file if the contents differ. Returns whether it was written.
fn write_if_changed(path: &Path, text: &[u8]) -> Result<bool> {
    if std::fs::read(path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, text).map_err(|e| err(path, e.to_string()))?;
    Ok(true)
}

/// Export a plugin into folder `dir`.
pub fn export_dir(plugin: &Plugin, opts: &ExportOptions, dir: &Path) -> Result<DirReport> {
    let index = dir.join(INDEX);
    if dir.is_dir() && !index.is_file() && std::fs::read_dir(dir)?.next().is_some() {
        return Err(err(
            dir,
            tr!("the folder is not empty and has no {INDEX}: it does not look like an exported plugin, nothing is written",
                "папка не пуста и в ней нет {INDEX} — не похоже на экспорт плагина, не пишу"),
        ));
    }
    if index.is_file() {
        let head = std::fs::read(&index)?;
        let head = &head[..head.len().min(200)];
        if !String::from_utf8_lossy(head).contains("\"format\"") {
            return Err(err(&index, pick("this is not the index of an OpenCK export, nothing is written",
                "это не оглавление экспорта OpenCK — не пишу")));
        }
    }
    let recs = Records::new(plugin, opts);
    let mut used: HashSet<String> = HashSet::new();
    let mut keep: HashSet<PathBuf> = HashSet::new();
    let (mut written, mut unchanged) = (0, 0);
    let mut doc = Vec::new();
    let stats = {
        let mut sink = |rec: &Record, j: Json| -> Result<Json> {
            let folder = sig_str(rec.sig().0);
            let form = form_name(recs.codec(), rec);
            let base = edid(rec)
                .filter(|e| file_safe(e))
                .unwrap_or_else(|| form.clone());
            let mut name = base.clone();
            let mut n = 1;
            while used.contains(&format!("{folder}/{name}").to_lowercase()) {
                name = if n == 1 {
                    format!("{base}_{form}")
                } else {
                    format!("{base}_{form}_{n}")
                };
                n += 1;
            }
            let rel = format!("{folder}/{name}.json");
            used.insert(format!("{folder}/{name}").to_lowercase());
            let path = dir.join(&folder).join(format!("{name}.json"));
            let mut text = crate::pretty::pretty(&j, "");
            text.push('\n');
            if write_if_changed(&path, text.as_bytes())? {
                written += 1;
            } else {
                unchanged += 1;
            }
            keep.insert(path);
            Ok(Json::String(rel))
        };
        write_doc(&recs, plugin, &mut doc, &mut sink)?
    };
    std::fs::create_dir_all(dir)?;
    if write_if_changed(&index, &doc)? {
        written += 1;
    } else {
        unchanged += 1;
    }
    let mut removed = 0;
    for d in std::fs::read_dir(dir)? {
        let d = d?;
        let name = d.file_name().to_string_lossy().into_owned();
        if !d.file_type()?.is_dir() || !is_type_dir(&name) {
            continue;
        }
        for f in std::fs::read_dir(d.path())? {
            let p = f?.path();
            if p.extension().is_some_and(|e| e == "json") && !keep.contains(&p) {
                std::fs::remove_file(&p)?;
                removed += 1;
            }
        }
        if std::fs::read_dir(d.path())?.next().is_none() {
            std::fs::remove_dir(d.path())?;
        }
    }
    Ok(DirReport {
        report: Report {
            stats,
            encoding: recs.encoding(),
        },
        written,
        unchanged,
        removed,
    })
}

/// Check a path from `plugin.json`: `TYPE/name.json` inside the folder.
fn check_rel(rel: &str) -> std::result::Result<(), String> {
    let parts: Vec<&str> = rel.split('/').collect();
    match parts.as_slice() {
        [folder, file]
            if is_type_dir(folder)
                && file.ends_with(".json")
                && file.len() > 5
                && !file.contains('\\')
                && !file.starts_with('.') =>
        {
            Ok(())
        }
        _ => Err(tr!(
            "'{rel}': the path of a record is 'TYPE/name.json' inside the export folder",
                "«{rel}»: путь к записи — «ТИП/имя.json» внутри папки экспорта"
        )),
    }
}

fn read_record(path: &Path, codec: &Codec) -> Result<Record> {
    let text = std::fs::read(path).map_err(|e| err(path, e.to_string()))?;
    let j: Json = serde_json::from_slice(&text).map_err(|e| err(path, e.to_string()))?;
    crate::record::record_from_json(codec, &j)
        .map_err(|e| err(path, tr!("record {}: {e}", "запись {}: {e}", record_name(&j))))
}

/// Import a folder. Record files missing from `plugin.json` are appended to the end of their top groups
/// (only types that do not live in nested groups; CELL, references, INFO and the like must be added to the
/// `plugin.json` tree by hand).
pub fn import_dir(dir: &Path) -> Result<DirImport> {
    let index = dir.join(INDEX);
    let file = std::fs::File::open(&index).map_err(|e| err(&index, e.to_string()))?;
    let mut referenced: HashSet<String> = HashSet::new();
    // An error in a record file is passed out as is: the line and column of parsing plugin.json do not apply to it.
    let mut failed: Option<Error> = None;
    let doc = {
        let mut resolve = |rel: &str, codec: &Codec| -> Result<Record> {
            let r = check_rel(rel).map_err(Error::Record).and_then(|()| {
                if !referenced.insert(rel.to_lowercase()) {
                    return Err(Error::Record(tr!("'{rel}' is mentioned twice", "«{rel}» упомянут дважды")));
                }
                let (folder, file) = rel.split_once('/').expect("check_rel");
                read_record(&dir.join(folder).join(file), codec)
            });
            r.map_err(|e| {
                let msg = e.to_string();
                failed.get_or_insert(e);
                Error::Record(msg)
            })
        };
        read_doc(file, Some(&mut resolve))
    };
    let (mut plugin, codec) = match (doc, failed) {
        (Ok(x), _) => x,
        (Err(_), Some(e @ Error::File { .. })) => return Err(e),
        (Err(Error::Json(j)), _) => return Err(err(&index, j.to_string())),
        (Err(e), _) => return Err(e),
    };
    let mut extra = Vec::new();
    for d in std::fs::read_dir(dir)? {
        let d = d?;
        let folder = d.file_name().to_string_lossy().into_owned();
        if !d.file_type()?.is_dir() || !is_type_dir(&folder) {
            continue;
        }
        for f in std::fs::read_dir(d.path())? {
            let f = f?;
            let name = f.file_name().to_string_lossy().into_owned();
            let rel = format!("{folder}/{name}");
            if name.ends_with(".json") && !referenced.contains(&rel.to_lowercase()) {
                extra.push(rel);
            }
        }
    }
    extra.sort();
    for rel in &extra {
        let path = dir.join(rel);
        let rec = read_record(&path, &codec)?;
        if is_nested_type(rec.sig()) {
            return Err(err(
                &path,
                tr!(
                    "{} lies in a nested group: write the path '{rel}' into the tree of {INDEX}",
                        "{} лежит во вложенной группе — впишите путь «{rel}» в дерево {INDEX}",
                    sig_str(rec.sig().0)
                ),
            ));
        }
        plugin
            .insert_record(rec)
            .map_err(|e| err(&path, e.to_string()))?;
    }
    Ok(DirImport {
        plugin,
        added: extra,
    })
}
