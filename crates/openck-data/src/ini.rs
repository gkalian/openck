//! Bethesda ini: `[Section]`, `key=value`, `;` and `#` comments. Sections and keys are case-insensitive.
//! Several files are layered: a later value overrides an earlier one (`CreationKit.ini` →
//! `CreationKitCustom.ini`).

use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct Ini {
    /// (section, key) in lowercase → value.
    values: HashMap<(String, String), String>,
}

impl Ini {
    /// Parse text and layer it over what has already been read.
    pub fn merge_text(&mut self, text: &str) {
        let mut section = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = s.trim().to_lowercase();
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                self.values.insert(
                    (section.clone(), k.trim().to_lowercase()),
                    v.trim().to_string(),
                );
            }
        }
    }

    /// Layer a file if it exists. Bethesda ini files are cp1252; we do not need non-ASCII in values.
    pub fn merge_file(&mut self, path: &Path) -> bool {
        match std::fs::read(path) {
            Ok(b) => {
                self.merge_text(&String::from_utf8_lossy(&b));
                true
            }
            Err(_) => false,
        }
    }

    pub fn parse(text: &str) -> Ini {
        let mut i = Ini::default();
        i.merge_text(text);
        i
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.values
            .get(&(section.to_lowercase(), key.to_lowercase()))
            .map(String::as_str)
    }

    /// A comma-separated list value (`sResourceArchiveList`); empty items are skipped.
    pub fn list(&self, section: &str, key: &str) -> Vec<String> {
        self.get(section, key)
            .map(|v| {
                v.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_keys_and_override() {
        let mut i = Ini::parse(
            "[Archive]\nbInvalidateOlderFiles=1\nsResourceArchiveList=A.bsa, B.bsa,\n; c\n[General]\nsLanguage=ENGLISH\n",
        );
        assert_eq!(
            i.list("archive", "SRESOURCEARCHIVELIST"),
            ["A.bsa", "B.bsa"]
        );
        assert_eq!(i.get("General", "sLanguage"), Some("ENGLISH"));
        i.merge_text("[GENERAL]\nslanguage = RUSSIAN\n");
        assert_eq!(i.get("general", "sLanguage"), Some("RUSSIAN"));
        assert_eq!(i.get("archive", "missing"), None);
    }
}
