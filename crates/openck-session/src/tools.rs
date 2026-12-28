//! Whole-plugin tools of the first version (docs/ROADMAP.md, stage 1): Clean Plugin, ESL, Text Finder, JSON
//! export and the game launch. The work is done by `openck_ops`, `openck_edit::find` and `openck_json`; here they
//! are applied to the active plugin, a change to it being one undo step.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use openck_data::DataFs;
use openck_edit::find::TextIndex;
use openck_esp::Plugin;
use openck_ops::assets::Needed;
use openck_dialogue::quest::export as quest_export;
use openck_ops::export::{self, Table, Texts};
use openck_ops::{check, clean, esl};
use openck_plugins::LoadOrder;

use crate::{Error, Result, Session};

/// What starts the game: the SKSE loader if it is in the game folder, otherwise the game itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub exe: PathBuf,
    pub skse: bool,
    /// Whether the active plugin is on in the game's load order (plugins.txt); `None` if the order is not read.
    pub enabled: Option<bool>,
}

/// What File → Export writes; all of it is over the whole set, as in the CK.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Export {
    Dialogue,
    QuestStages,
    Table(Table),
    /// A folder of files, one per form, and one file with all the texts.
    Texts(Texts),
}

impl Session {
    /// Write an export of the CK's kind and return the number of lines (of files for books and messages). `path` is
    /// the file, and for [`Export::Texts`] the folder in which the CK's folder and common file are made.
    pub fn export(&self, what: Export, path: &Path) -> Result<usize> {
        let text = |e: openck_dialogue::quest::Error| Error::Other(e.to_string());
        let look = |p: usize, r: openck_esp::Sig, f: openck_esp::Sig, id: u32| {
            self.strings.get(p)?.as_ref()?.lookup(r.0, f.0, id).map(<[u8]>::to_vec)
        };
        let bytes = match what {
            Export::Dialogue => quest_export::dialogue(&self.set, &look, |_| true).map_err(text)?,
            Export::QuestStages => quest_export::quests(&self.set, &look, |_| true).map_err(text)?,
            Export::Table(t) => export::table(&self.set, &look, t).map_err(text)?,
            Export::Texts(t) => {
                let r = export::texts(&self.set, &look, t).map_err(text)?;
                let dir = path.join(t.name());
                std::fs::create_dir_all(&dir)?;
                for (name, body) in &r.files {
                    std::fs::write(dir.join(format!("{name}.txt")), body)?;
                }
                std::fs::write(path.join(format!("{} - Full Text.txt", t.name())), r.full)?;
                return Ok(r.files.len());
            }
        };
        std::fs::write(path, &bytes)?;
        Ok(bytes.iter().filter(|b| **b == b'\n').count())
    }

    /// Write the dialogue of one quest, as [`Export::Dialogue`] does for all; the number of lines.
    pub fn export_talk(&self, quest: openck_plugins::GlobalId, path: &Path) -> Result<usize> {
        let look = |p: usize, r: openck_esp::Sig, f: openck_esp::Sig, id: u32| {
            self.strings.get(p)?.as_ref()?.lookup(r.0, f.0, id).map(<[u8]>::to_vec)
        };
        let bytes = quest_export::dialogue(&self.set, &look, |q| q == quest).map_err(|e| Error::Other(e.to_string()))?;
        std::fs::write(path, &bytes)?;
        Ok(bytes.iter().filter(|b| **b == b'\n').count())
    }

    /// ITM, UDR and deleted records of the active plugin.
    pub fn clean_report(&self) -> clean::Report {
        clean::analyze(&self.set, self.active)
    }

    /// Remove the report's ITMs and fix its UDRs in the active plugin, as one undo step.
    pub fn clean(&mut self, report: &clean::Report) -> Result<clean::Cleaned> {
        let (plugin, done) = clean::clean(&self.set, report).map_err(|e| Error::Other(e.to_string()))?;
        if done != clean::Cleaned::default() {
            self.replace_plugin("Clean Plugin", plugin)?;
        }
        Ok(done)
    }

    /// Whether the active plugin can be light and what flagging it breaks.
    pub fn esl_check(&self) -> esl::EslCheck {
        esl::check(&self.set, self.active)
    }

    /// Flag the active plugin ESL, renumbering its own forms out of the light range, as one undo step. Returns the
    /// renumbered FormIDs (old global → new global). The set keeps the plugin's place until it is opened again.
    pub fn esl_convert(&mut self) -> Result<Vec<(openck_plugins::GlobalId, openck_plugins::GlobalId)>> {
        let p = self.active;
        let c = esl::convert(&self.set.plugins[p].plugin).map_err(|e| Error::Other(e.to_string()))?;
        let moved = c
            .renumbered
            .iter()
            .map(|(&old, &new)| (self.set.to_global(p, old), self.set.to_global(p, new)))
            .collect();
        self.replace_plugin("ESL", c.plugin)?;
        Ok(moved)
    }

    /// The whole active plugin replaced with `new` (records and header) as one undo step.
    fn replace_plugin(&mut self, label: &str, new: Plugin) -> Result<()> {
        let p = self.active;
        let plugin = &mut self.set.plugins[p].plugin;
        self.history.begin(label);
        self.history.replace_entries(plugin, new.entries);
        self.history.set_header(plugin, new.header);
        self.history.commit();
        self.set.reindex(p)?;
        self.touched(None);
        Ok(())
    }

    /// The Text Finder index of the whole set as it is now, strings in the session's language.
    pub fn text_index(&self) -> Result<TextIndex> {
        TextIndex::build(&self.set, Some(&self.fs), &self.language).map_err(|e| Error::Other(e.to_string()))
    }

    /// Write the active plugin as one JSON document (docs/decisions/0013-json-format.md); lstrings of a
    /// localized plugin are written next to their IDs in the session's language.
    pub fn export_json(&self, path: &Path) -> Result<openck_json::Report> {
        let p = self.active;
        let lookup = |rec: [u8; 4], sub: [u8; 4], id: u32| {
            self.lstring(p, openck_esp::Sig(rec), openck_esp::Sig(sub), id)
        };
        let mut opts = openck_json::ExportOptions::new(self.active_name());
        opts.encoding = Some(self.encoding.inner());
        if self.localized(p) {
            opts.lstrings = Some(&lookup);
        }
        let mut file = std::fs::File::create(path)?;
        openck_json::export(&self.set.plugins[p].plugin, &opts, &mut file).map_err(|e| Error::Other(e.to_string()))
    }

    /// Check plugin `p` of the set for what breaks saving or the game, with taken editor IDs.
    pub fn check(&self, p: usize) -> check::Report {
        let opts = check::Options { strings: self.strings[p].as_ref(), editor_ids: true };
        check::check(&self.set, p, &opts)
    }

    /// The loose files the active plugin needs in its archive.
    pub fn needed_files(&self) -> Result<Needed> {
        openck_ops::assets::needed(&self.set, &self.fs, self.active).map_err(|e| Error::Other(e.to_string()))
    }

    /// Read the list of the game's files again: archives were written or files in Data changed.
    pub fn reload_files(&mut self) -> Result<()> {
        let order = LoadOrder { entries: self.set.plugins.iter().map(|l| l.entry.clone()).collect() };
        self.fs = Arc::new(DataFs::for_game(&self.game, &order)?.0);
        Ok(())
    }

    /// How to start the game, and whether it will load the active plugin.
    pub fn launch(&self) -> Launch {
        let skse = self.game.join("skse64_loader.exe");
        let (exe, skse) = if skse.is_file() { (skse, true) } else { (self.game.join("SkyrimSE.exe"), false) };
        let enabled = crate::available(&self.game)
            .ok()
            .map(|all| all.iter().any(|a| a.active && a.name.eq_ignore_ascii_case(self.active_name())));
        Launch { exe, skse, enabled }
    }
}
