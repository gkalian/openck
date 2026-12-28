//! A Mod Organizer 2 profile: which folders are layered over Data and which plugins are enabled.
//!
//! MO2 gives the game a virtual Data folder: the real Data, enabled mods on top, and `overwrite` above everything.
//! The same is assembled here without MO2 itself: files are only read.

use std::path::{Path, PathBuf};

use openck_plugins::{LoadOrder, parse_plugins_txt};

use crate::{Error, Ini, Result, Settings};

/// Profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// Enabled mods from the lowest priority to the highest.
    pub mods: Vec<String>,
    /// Folders by ascending priority: Data, mods, `overwrite`.
    pub layers: Vec<PathBuf>,
    /// Enabled mods whose folders do not exist.
    pub missing: Vec<String>,
    /// The profile's plugins.txt.
    pub plugins: Vec<(String, bool)>,
    pub dir: PathBuf,
}

/// modlist.txt: the top line has the highest priority; `+` enabled, `-` disabled, `*` the game's own files.
fn parse_modlist(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|l| l.trim_end().strip_prefix('+'))
        .filter(|n| !n.is_empty() && !n.ends_with("_separator"))
        .map(str::to_string)
        .collect();
    v.reverse();
    v
}

impl Profile {
    /// `root` is the MO2 folder (it contains `mods`, `profiles`, `overwrite`).
    pub fn load(root: &Path, name: &str, data: &Path) -> Result<Profile> {
        let dir = root.join("profiles").join(name);
        let read = |f: &str| {
            let path = dir.join(f);
            std::fs::read_to_string(&path).map_err(|source| Error::Io { path, source })
        };
        let mods = parse_modlist(&read("modlist.txt")?);
        let plugins = parse_plugins_txt(&read("plugins.txt")?);
        let mut layers = vec![data.to_path_buf()];
        let mut missing = Vec::new();
        for m in &mods {
            let p = root.join("mods").join(m);
            match p.is_dir() {
                true => layers.push(p),
                false => missing.push(m.clone()),
            }
        }
        let over = root.join("overwrite");
        if over.is_dir() {
            layers.push(over);
        }
        Ok(Profile {
            name: name.into(),
            mods,
            layers,
            missing,
            plugins,
            dir,
        })
    }

    /// Settings: CK ini from the game root; whatever is missing comes from the profile ini if it keeps its own,
    /// otherwise the game's.
    pub fn settings(&self, game: &Path) -> Settings {
        let mut ck = Ini::default();
        ck.merge_file(&game.join("CreationKit.ini"));
        ck.merge_file(&game.join("CreationKitCustom.ini"));
        let mut base = Ini::default();
        base.merge_file(&game.join("Skyrim_Default.ini"));
        let mut own = Ini::default();
        own.merge_file(&self.dir.join("settings.ini"));
        if own.get("General", "LocalSettings").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1") {
            base.merge_file(&self.dir.join("skyrim.ini"));
            base.merge_file(&self.dir.join("skyrimcustom.ini"));
        }
        Settings::from_ini(&ck, &base)
    }

    /// The profile's load order. Plugins missing masters are dropped and returned as the second value, with a reason.
    pub fn order(&self, ccc: &[String]) -> Result<(LoadOrder, Vec<String>), openck_plugins::Error> {
        let mut list = self.plugins.clone();
        let mut dropped = Vec::new();
        loop {
            match LoadOrder::build_layers(&self.layers, &list, ccc) {
                Ok(o) => return Ok((o, dropped)),
                Err(e) => {
                    let name = match &e {
                        openck_plugins::Error::MissingMaster { plugin, .. }
                        | openck_plugins::Error::MasterAfterPlugin { plugin, .. } => plugin.clone(),
                        _ => return Err(e),
                    };
                    let before = list.len();
                    list.retain(|x| !x.0.eq_ignore_ascii_case(&name));
                    // A plugin not from plugins.txt cannot be dropped.
                    if list.len() == before {
                        return Err(e);
                    }
                    dropped.push(e.to_string());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modlist() {
        let s = "# x\r\n-Off\r\n+Top\r\n+A_separator\r\n*DLC: Dawnguard\r\n+Low\r\n";
        assert_eq!(parse_modlist(s), ["Low", "Top"]);
    }
}
