//! String languages (docs/formats/strings.md#языки-сессии): the session shows and edits lstrings of localized plugins in
//! one language at a time and can switch to any language the loaded plugins have tables in. A string the active plugin
//! gets in one language (a new text, an override copy) is added to all its languages, so no table misses an ID;
//! a changed text stays in the language it was edited in. Saving writes every language whose tables changed.

use openck_data::{DataFs, PluginStrings, StringsKind};
use openck_esp::RecordFlags;
use openck_lang::tr;
use openck_plugins::PluginSet;

use crate::{Encoding, Result, Session, other};

/// String tables of one language.
#[derive(Debug, Default)]
pub(crate) struct Tables {
    /// By set index; `None` for a plugin that is not localized.
    pub plugins: Vec<Option<PluginStrings>>,
    /// The active plugin's tables changed (written on save).
    pub dirty: bool,
}

impl Tables {
    /// The tables of all localized plugins of `set` in `language`; problems go to `warnings`.
    pub fn load(set: &PluginSet, fs: &DataFs, language: &str, warnings: &mut Vec<String>) -> Tables {
        let mut plugins = Vec::with_capacity(set.plugins.len());
        for l in &set.plugins {
            if !l.plugin.flags().has(RecordFlags::LOCALIZED) {
                plugins.push(None);
                continue;
            }
            match PluginStrings::load(fs, &l.entry.name, language) {
                Ok(s) => {
                    warnings.extend(s.missing.iter().map(|m| tr!("no string table {m}",
                        "нет таблицы строк {m}")));
                    plugins.push(Some(s));
                }
                Err(e) => {
                    warnings.push(format!("{}: {e}", l.entry.name));
                    plugins.push(Some(PluginStrings::default()));
                }
            }
        }
        Tables { plugins, dirty: false }
    }
}

/// Bytes of a text written in `from` for a table read in `to`: UTF-8 stays as is, a code page text is converted
/// (kept as is if `to` lacks a character).
fn recode(text: &[u8], from: Encoding, to: Encoding) -> Vec<u8> {
    if from == to || std::str::from_utf8(text).is_ok() {
        return text.to_vec();
    }
    to.encode(&from.decode(text)).unwrap_or_else(|_| text.to_vec())
}

/// Languages of the localized plugins of `set`, sorted.
pub(crate) fn languages_of(set: &PluginSet, fs: &DataFs, only: Option<usize>) -> Vec<String> {
    let mut out: Vec<String> = set
        .plugins
        .iter()
        .enumerate()
        .filter(|(i, l)| only.is_none_or(|p| p == *i) && l.plugin.flags().has(RecordFlags::LOCALIZED))
        .flat_map(|(_, l)| PluginStrings::languages(fs, &l.entry.name))
        .collect();
    out.sort();
    out.dedup();
    out
}

impl Session {
    /// Languages the loaded localized plugins have string tables in, and the current one; sorted.
    pub fn languages(&self) -> &[String] {
        &self.languages
    }

    /// Languages the active plugin has string tables in (empty if it is not localized). A new string goes into
    /// all of them.
    pub fn active_languages(&self) -> &[String] {
        &self.active_languages
    }

    /// Show and edit strings in `language` (`english`, `russian`…, case is ignored). Tables load on the first switch;
    /// edits in other languages are kept until saved. Missing tables are reported in [`Session::warnings`].
    pub fn set_language(&mut self, language: &str) -> Result<()> {
        let language = language.trim().to_lowercase();
        if language.is_empty() || !language.chars().all(|c| c.is_ascii_alphanumeric()) {
            return other(tr!("'{language}': a language is written in Latin letters, for example english",
                "«{language}»: язык пишется латиницей, например english"));
        }
        if language == self.language {
            return Ok(());
        }
        let mut next = match self.others.remove(&language) {
            Some(t) => t,
            None => Tables::load(&self.set, &self.fs, &language, &mut self.warnings),
        };
        // A localized active plugin without tables in this language starts from a copy of the current ones (an
        // untranslated copy, as `openck_translate::tables` makes): an edit must not leave a table with only the edited
        // strings. The language becomes the plugin's with the first edit in it (`adopt_language`); a copy left
        // unedited is dropped on the next switch, so it is never stale.
        let p = self.active;
        if self.localized(p) && !self.active_languages.contains(&language) {
            next.plugins[p] = self.strings[p].clone().map(|mut s| {
                s.missing.clear();
                s
            });
            let prefix = format!("strings\\{}_{language}.", self.active_name().rsplit_once('.').map_or(self.active_name(), |(s, _)| s));
            self.warnings.retain(|w| !w.to_lowercase().contains(&prefix.to_lowercase()));
        }
        let cur = Tables {
            plugins: std::mem::replace(&mut self.strings, next.plugins),
            dirty: std::mem::replace(&mut self.strings_dirty, next.dirty),
        };
        let old = std::mem::replace(&mut self.language, language.clone());
        if !self.localized(p) || self.active_languages.contains(&old) {
            self.others.insert(old, cur);
        }
        self.encoding = Encoding::for_language(&language);
        if let Err(i) = self.languages.binary_search(&language) {
            self.languages.insert(i, language);
        }
        self.touched(None);
        Ok(())
    }

    /// A string of the active plugin changed in the current language: from now on the language is the plugin's.
    pub(crate) fn adopt_language(&mut self) {
        self.strings_dirty = true;
        if let Err(i) = self.active_languages.binary_search(&self.language) {
            self.active_languages.insert(i, self.language.clone());
        }
    }

    /// The tables of `language` other than the current one, loaded if needed.
    fn other_tables(&mut self, language: &str) -> &mut Tables {
        if !self.others.contains_key(language) {
            let t = Tables::load(&self.set, &self.fs, language, &mut self.warnings);
            self.others.insert(language.to_string(), t);
        }
        self.others.get_mut(language).unwrap()
    }

    /// Put new string `id` of table `kind` into the active plugin's tables of the other languages. `text` is the
    /// string in the current language; `from` is the plugin and string ID it was copied from: its text in each
    /// language is taken when that language has it.
    pub(crate) fn spread_new_string(&mut self, kind: StringsKind, id: u32, text: &[u8], from: Option<(usize, u32)>) {
        let p = self.active;
        let langs: Vec<String> = self.active_languages.iter().filter(|l| **l != self.language).cloned().collect();
        let cur = self.encoding;
        for lang in langs {
            let enc = Encoding::for_language(&lang);
            let t = self.other_tables(&lang);
            let own = from.and_then(|(q, sid)| Some(t.plugins.get(q)?.as_ref()?.get(kind, sid)?.to_vec()));
            let text = own.unwrap_or_else(|| recode(text, cur, enc));
            if let Some(slot) = t.plugins.get_mut(p) {
                slot.get_or_insert_with(Default::default).table_mut(kind).set(id, &text);
                t.dirty = true;
            }
        }
    }

    /// Write the changed tables of the active plugin in all languages; the written paths.
    pub(crate) fn write_strings(&mut self) -> Result<Vec<std::path::PathBuf>> {
        let p = self.active;
        let data = self.game.join("Data");
        let name = self.set.plugins[p].entry.name.clone();
        let mut out = Vec::new();
        if self.strings_dirty {
            if let Some(s) = &self.strings[p] {
                out.extend(s.write(&data, &name, &self.language)?);
            }
            self.strings_dirty = false;
        }
        for (lang, t) in &mut self.others {
            if t.dirty {
                if let Some(Some(s)) = t.plugins.get(p) {
                    out.extend(s.write(&data, &name, lang)?);
                }
                t.dirty = false;
            }
        }
        Ok(out)
    }

    /// Whether string tables of any language wait to be saved.
    pub(crate) fn strings_modified(&self) -> bool {
        self.strings_dirty || self.others.values().any(|t| t.dirty)
    }
}
