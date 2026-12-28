//! Lossless plugin ↔ JSON (docs/decisions/0013-json-format.md).
//!
//! Two layouts on top of one "record ↔ JSON" core:
//! - a single file: [`export`] / [`import`] — the header, TES4 and the whole group tree with records;
//! - a folder for git: [`export_dir`] / [`import_dir`] — `plugin.json` with the tree and a file per record.
//!
//! Invariant: importing an export gives the same file byte for byte. A record that cannot be shown as fields
//! losslessly is written as bytes (`"$body"`), a subrecord as `"$raw"`; [`Stats`] tells how many there are.
//! Fields are named per the xEdit schema (`openck-defs`), FormIDs as `"File.esm:01ABCD"`, strings as text in
//! the plugin's encoding (the document's `"encoding"` field).

mod codec;
mod migrate;
mod pretty;
mod record;
mod split;
mod text;
mod tree;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;

use encoding_rs::Encoding;
use openck_esp::{Plugin, Record, RecordFlags};
use serde_json::Value as Json;

pub use codec::LStrings;
pub use record::Stats;
pub use split::{DirImport, DirReport, INDEX, export_dir, import_dir};

/// Document format version (the `"format"` field).
pub const FORMAT: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(serde_json::Error),
    #[error("{}: {msg}", path.display())]
    File { path: PathBuf, msg: String },
    #[error("{0}")]
    Record(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Export settings.
#[derive(Clone, Copy)]
pub struct ExportOptions<'a> {
    /// The plugin file name with extension: own FormIDs are labelled with it (`Mod.esp:000D62`).
    pub plugin_name: &'a str,
    /// String encoding; `None` means guess from the plugin's strings.
    pub encoding: Option<&'static Encoding>,
    /// lstring text of a localized plugin: written next to the ID for reading (`"$text"`), not needed
    /// on import.
    pub lstrings: Option<LStrings<'a>>,
}

impl<'a> ExportOptions<'a> {
    pub fn new(plugin_name: &'a str) -> Self {
        ExportOptions {
            plugin_name,
            encoding: None,
            lstrings: None,
        }
    }
}

/// Export result.
#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub stats: Stats,
    /// The string encoding written into the document.
    pub encoding: &'static Encoding,
}

/// Converting individual records of one plugin (documents and UI are built on it).
pub struct Records<'a> {
    codec: codec::Codec<'a>,
    /// Record type by plugin FormID, for parsing callbacks (COED).
    own: HashMap<u32, [u8; 4]>,
}

impl<'a> Records<'a> {
    pub fn new(plugin: &Plugin, opts: &ExportOptions<'a>) -> Self {
        let own: HashMap<u32, [u8; 4]> = plugin
            .records()
            .iter()
            .map(|r| (r.form_id().0, r.sig().0))
            .collect();
        let encoding = opts.encoding.unwrap_or_else(|| {
            let lookup = |id: u32| own.get(&id).copied();
            text::detect(plugin, Some(&lookup))
        });
        let mut codec = codec::Codec::new(
            plugin.masters(),
            opts.plugin_name,
            encoding,
            plugin.flags().has(RecordFlags::LOCALIZED),
        );
        codec.lstrings = opts.lstrings;
        Records { codec, own }
    }

    /// Record → JSON (always lossless) and what was left as bytes.
    pub fn to_json(&self, rec: &Record) -> (Json, Stats) {
        let lookup = |id: u32| self.own.get(&id).copied();
        record::record_to_json(&self.codec, rec, Some(&lookup))
    }

    /// Why a record is written as bytes (`"$body"`), for debugging; `None` means it is written as fields.
    pub fn why_raw_body(&self, rec: &Record) -> Option<String> {
        let lookup = |id: u32| self.own.get(&id).copied();
        record::why_raw_body(&self.codec, rec, Some(&lookup))
    }

    /// JSON → record.
    pub fn from_json(&self, j: &Json) -> Result<Record> {
        record::record_from_json(&self.codec, j)
            .map_err(|e| Error::Record(format!("{}: {e}", tree::record_name(j))))
    }

    pub fn encoding(&self) -> &'static Encoding {
        self.codec.encoding
    }

    pub fn plugin_name(&self) -> &str {
        self.codec.own()
    }

    pub(crate) fn codec(&self) -> &codec::Codec<'a> {
        &self.codec
    }
}

/// Export into a single document.
pub fn export(plugin: &Plugin, opts: &ExportOptions, out: &mut dyn Write) -> Result<Report> {
    let recs = Records::new(plugin, opts);
    let mut out = std::io::BufWriter::new(out);
    let stats = tree::write_doc(&recs, plugin, &mut out, &mut |_, j| Ok(j))?;
    out.flush()?;
    Ok(Report {
        stats,
        encoding: recs.encoding(),
    })
}

/// Import a single document.
pub fn import(r: impl Read) -> Result<Plugin> {
    Ok(tree::read_doc(r, None)?.0)
}

#[cfg(test)]
mod tests;
