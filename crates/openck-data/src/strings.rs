//! Strings of localized plugins (TES4 flag 0x80): an lstring field stores an ID, the text is in the tables
//! `strings\<plugin>_<language>.strings|dlstrings|ilstrings`, which are taken through [`DataFs`] (loose files
//! override archives). Format: docs/formats/strings.md.

use crate::stringtable::{Kind, StringTable};

use crate::{DataFs, Error, Result};

/// Which table to look up the ID of field `sub` of record `record` in. The rule is as in xEdit
/// (`TwbLocalizationHandler.LocalizedValueDecider`): DESC is long strings (except LSCR), quest and book CNAM
/// are long, everything in INFO except RNAM is responses, the rest are regular.
pub fn table_for(record: [u8; 4], sub: [u8; 4]) -> Kind {
    match (&record, &sub) {
        (r, b"DESC") if r != b"LSCR" => Kind::DlStrings,
        (b"QUST" | b"BOOK", b"CNAM") => Kind::DlStrings,
        (b"INFO", s) if s != b"RNAM" => Kind::IlStrings,
        _ => Kind::Strings,
    }
}

/// String tables of one plugin.
#[derive(Clone, Debug, Default)]
pub struct PluginStrings {
    strings: Option<StringTable>,
    dl: Option<StringTable>,
    il: Option<StringTable>,
    /// Tables missing from Data (paths).
    pub missing: Vec<String>,
}

impl PluginStrings {
    /// Load the tables of plugin `plugin` (file name with extension) in language `language`.
    pub fn load(fs: &DataFs, plugin: &str, language: &str) -> Result<PluginStrings> {
        let stem = plugin.rsplit_once('.').map_or(plugin, |(s, _)| s);
        let mut out = PluginStrings::default();
        for (kind, ext) in [
            (Kind::Strings, "strings"),
            (Kind::DlStrings, "dlstrings"),
            (Kind::IlStrings, "ilstrings"),
        ] {
            let path = format!("strings\\{stem}_{language}.{ext}");
            let table = match fs.read(&path)? {
                Some(b) => Some(StringTable::parse(kind, &b).map_err(|e| Error::Strings {
                    path: path.clone(),
                    source: e,
                })?),
                None => {
                    out.missing.push(path);
                    None
                }
            };
            match kind {
                Kind::Strings => out.strings = table,
                Kind::DlStrings => out.dl = table,
                Kind::IlStrings => out.il = table,
            }
        }
        Ok(out)
    }

    /// Languages plugin `plugin` has tables in (any of the three), lowercase and sorted: the `<language>` part of
    /// `strings\<plugin stem>_<language>.<ext>` among loose files and archives.
    pub fn languages(fs: &DataFs, plugin: &str) -> Vec<String> {
        let stem = plugin.rsplit_once('.').map_or(plugin, |(s, _)| s).to_lowercase();
        let prefix = format!("strings\\{stem}_");
        let mut out: Vec<String> = fs
            .paths_under(&prefix)
            .filter_map(|p| {
                let rest = std::str::from_utf8(&p[prefix.len()..]).ok()?;
                let (lang, ext) = rest.rsplit_once('.')?;
                let known = ["strings", "dlstrings", "ilstrings"].contains(&ext);
                (known && !lang.is_empty() && !lang.contains(['\\', '_'])).then(|| lang.to_string())
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    pub fn table(&self, kind: Kind) -> Option<&StringTable> {
        match kind {
            Kind::Strings => self.strings.as_ref(),
            Kind::DlStrings => self.dl.as_ref(),
            Kind::IlStrings => self.il.as_ref(),
        }
    }

    /// Text (bytes in the plugin's encoding) by ID from table `kind`.
    pub fn get(&self, kind: Kind, id: u32) -> Option<&[u8]> {
        self.table(kind)?.get(id)
    }

    /// Text of field `sub` of record `record` with ID `id`. ID 0 is the empty string.
    pub fn lookup(&self, record: [u8; 4], sub: [u8; 4], id: u32) -> Option<&[u8]> {
        if id == 0 {
            return Some(b"");
        }
        self.get(table_for(record, sub), id)
    }

    /// Table `kind` for editing; a missing one is created empty.
    pub fn table_mut(&mut self, kind: Kind) -> &mut StringTable {
        let t = match kind {
            Kind::Strings => &mut self.strings,
            Kind::DlStrings => &mut self.dl,
            Kind::IlStrings => &mut self.il,
        };
        t.get_or_insert_with(|| StringTable::new(kind))
    }

    /// Write the present tables as loose files `<data>\Strings\<plugin stem>_<language>.<ext>`. Returns the paths.
    pub fn write(&self, data: &std::path::Path, plugin: &str, language: &str) -> std::io::Result<Vec<std::path::PathBuf>> {
        let stem = plugin.rsplit_once('.').map_or(plugin, |(s, _)| s);
        let dir = data.join("Strings");
        std::fs::create_dir_all(&dir)?;
        let mut out = Vec::new();
        for (kind, ext) in [
            (Kind::Strings, "STRINGS"),
            (Kind::DlStrings, "DLSTRINGS"),
            (Kind::IlStrings, "ILSTRINGS"),
        ] {
            if let Some(t) = self.table(kind) {
                let p = dir.join(format!("{stem}_{language}.{ext}"));
                std::fs::write(&p, t.to_bytes())?;
                out.push(p);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_like_xedit() {
        assert_eq!(table_for(*b"WEAP", *b"FULL"), Kind::Strings);
        assert_eq!(table_for(*b"WEAP", *b"DESC"), Kind::DlStrings);
        assert_eq!(table_for(*b"LSCR", *b"DESC"), Kind::Strings);
        assert_eq!(table_for(*b"BOOK", *b"CNAM"), Kind::DlStrings);
        assert_eq!(table_for(*b"QUST", *b"CNAM"), Kind::DlStrings);
        assert_eq!(table_for(*b"INFO", *b"NAM1"), Kind::IlStrings);
        assert_eq!(table_for(*b"INFO", *b"RNAM"), Kind::Strings);
    }
}
