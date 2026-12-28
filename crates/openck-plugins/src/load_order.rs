//! Load order (docs/formats/plugin.md#formid-и-esl, docs/environment.md for plugins.txt).

use std::path::{Path, PathBuf};

use openck_esp::{RecordFlags, read_header};

use crate::{Error, Result};

/// Masters the game always loads, and loads first (if the file is in Data).
pub const IMPLICIT_MASTERS: [&str; 5] = [
    "Skyrim.esm",
    "Update.esm",
    "Dawnguard.esm",
    "HearthFires.esm",
    "Dragonborn.esm",
];

/// No more regular (full) plugins fit: indices `0x00..=0xFD`.
pub const MAX_FULL: usize = 0xFE;
/// No more light plugins fit: 12 bits of slot in `0xFE`.
pub const MAX_LIGHT: usize = 0x1000;

/// A plugin's place in the global FormID space.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Slot {
    /// A regular plugin: the top byte of the global FormID.
    Full(u8),
    /// A light plugin: `FE` + 12 bits of slot + 12 bits of object ID.
    Light(u16),
}

impl Slot {
    /// The global FormID of a form with this object ID belonging to the plugin in this slot.
    pub fn global(self, object_id: u32) -> u32 {
        match self {
            Slot::Full(i) => (i as u32) << 24 | (object_id & 0x00FF_FFFF),
            Slot::Light(s) => 0xFE00_0000 | (s as u32) << 12 | (object_id & 0xFFF),
        }
    }

    /// Whose global FormID this is: slot and object ID.
    pub fn of_global(global: u32) -> (Slot, u32) {
        match (global >> 24) as u8 {
            0xFE => (Slot::Light(((global >> 12) & 0xFFF) as u16), global & 0xFFF),
            i => (Slot::Full(i), global & 0x00FF_FFFF),
        }
    }
}

/// A plugin in the load order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LoadEntry {
    /// The file name as written in Data.
    pub name: String,
    /// Loads among the masters: the `.esm`/`.esl` extension or the ESM flag in TES4.
    pub master: bool,
    /// Light: the `.esl` extension or the ESL flag in TES4.
    pub light: bool,
    pub slot: Slot,
    /// MAST from TES4 in file order.
    pub masters: Vec<String>,
}

/// The resulting load order.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LoadOrder {
    pub entries: Vec<LoadEntry>,
}

/// A plugins.txt line: the name and whether it is active (`*` at the start). `#` comments and empty lines
/// are skipped. The file is cp1252/ASCII: bytes are read and non-ASCII is replaced when parsing above.
pub fn parse_plugins_txt(text: &str) -> Vec<(String, bool)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| match l.strip_prefix('*') {
            Some(n) => (n.trim().to_owned(), true),
            None => (l.to_owned(), false),
        })
        .collect()
}

/// Skyrim.ccc: one Creation Club file name per line.
pub fn parse_ccc(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

fn ext_is(name: &str, ext: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// A file in the Data layers: the last folder wins.
pub fn find_file(layers: &[PathBuf], name: &str) -> Option<PathBuf> {
    layers.iter().rev().map(|d| d.join(name)).find(|p| p.is_file())
}

impl LoadOrder {
    /// The order as the game builds it: first [`IMPLICIT_MASTERS`], then Creation Club from
    /// `ccc` (in its order), then the active lines of plugins.txt; files missing from `data_dir`
    /// are not in the result. Then masters (ESM/ESL) are put before the rest, keeping
    /// the order, and each plugin is assigned a slot.
    ///
    /// It is an error if a plugin's master is missing or loads after it, or if slots run out.
    pub fn build(data_dir: &Path, plugins_txt: &[(String, bool)], ccc: &[String]) -> Result<Self> {
        Self::build_layers(&[data_dir.to_path_buf()], plugins_txt, ccc)
    }

    /// The same, but Data is assembled from several folders (in ascending priority), as in Mod Organizer.
    pub fn build_layers(layers: &[PathBuf], plugins_txt: &[(String, bool)], ccc: &[String]) -> Result<Self> {
        let mut names: Vec<String> = Vec::new();
        let mut push = |n: &str| {
            if find_file(layers, n).is_some() && !names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                names.push(n.to_owned());
            }
        };
        IMPLICIT_MASTERS.iter().for_each(|n| push(n));
        ccc.iter().for_each(|n| push(n));
        plugins_txt
            .iter()
            .filter(|(_, active)| *active)
            .for_each(|(n, _)| push(n));
        Self::read(layers, &names)
    }

    /// The order from an explicit list of files (without implicit masters and plugins.txt).
    pub fn from_names(data_dir: &Path, names: &[String]) -> Result<Self> {
        Self::read(&[data_dir.to_path_buf()], names)
    }

    fn read(layers: &[PathBuf], names: &[String]) -> Result<Self> {
        let mut entries = Vec::with_capacity(names.len());
        for name in names {
            // The file is nowhere: reading the path in the first folder will report the error.
            let path = find_file(layers, name).unwrap_or_else(|| layers.first().map_or_else(PathBuf::new, |d| d.join(name)));
            let h = read_header(&path).map_err(|source| Error::Plugin {
                name: name.clone(),
                source,
            })?;
            let flags = h.header.flags;
            let masters = openck_esp::Plugin {
                header: h,
                entries: vec![],
            }
            .masters();
            entries.push(LoadEntry {
                name: name.clone(),
                master: ext_is(name, "esm") || ext_is(name, "esl") || flags.has(RecordFlags::ESM),
                light: ext_is(name, "esl") || flags.has(RecordFlags::ESL),
                slot: Slot::Full(0),
                masters,
            });
        }
        // masters first, order within groups is kept (sort_by_key is stable)
        entries.sort_by_key(|e| !e.master);
        Self::assign(entries)
    }

    fn assign(mut entries: Vec<LoadEntry>) -> Result<Self> {
        let (mut full, mut light) = (0usize, 0usize);
        for e in &mut entries {
            if e.light {
                if light == MAX_LIGHT {
                    return Err(Error::TooManyPlugins { light: true });
                }
                e.slot = Slot::Light(light as u16);
                light += 1;
            } else {
                if full == MAX_FULL {
                    return Err(Error::TooManyPlugins { light: false });
                }
                e.slot = Slot::Full(full as u8);
                full += 1;
            }
        }
        for (i, e) in entries.iter().enumerate() {
            for m in &e.masters {
                match entries.iter().position(|x| x.name.eq_ignore_ascii_case(m)) {
                    Some(j) if j < i => {}
                    Some(_) => {
                        return Err(Error::MasterAfterPlugin {
                            plugin: e.name.clone(),
                            master: m.clone(),
                        });
                    }
                    None => {
                        return Err(Error::MissingMaster {
                            plugin: e.name.clone(),
                            master: m.clone(),
                        });
                    }
                }
            }
        }
        Ok(LoadOrder { entries })
    }

    /// Only `name` and all its masters (transitively), in load order, with slots reassigned:
    /// this is how the CK loads when an active plugin is chosen.
    pub fn with_masters_of(&self, name: &str) -> Result<Self> {
        let mut need = vec![false; self.entries.len()];
        let mut stack = vec![name.to_owned()];
        while let Some(n) = stack.pop() {
            let i = self
                .position(&n)
                .ok_or_else(|| Error::NotInLoadOrder { name: n.clone() })?;
            if !need[i] {
                need[i] = true;
                stack.extend(self.entries[i].masters.iter().cloned());
            }
        }
        let entries = self
            .entries
            .iter()
            .zip(need)
            .filter(|(_, n)| *n)
            .map(|(e, _)| e.clone())
            .collect();
        Self::assign(entries)
    }

    /// Only plugins `names` of this order; slots are reassigned.
    pub fn only(&self, names: &[String]) -> Result<Self> {
        let keep = |e: &&LoadEntry| names.iter().any(|n| n.eq_ignore_ascii_case(&e.name));
        Self::assign(self.entries.iter().filter(keep).cloned().collect())
    }

    /// Add a plugin with header `header` (the file need not be in Data); a previous one with the same name is replaced
    /// in
    /// place.
    pub fn with_plugin(&self, name: &str, header: openck_esp::Record) -> Result<Self> {
        let flags = header.header.flags;
        let masters = openck_esp::Plugin { header, entries: vec![] }.masters();
        let e = LoadEntry {
            name: name.into(),
            master: ext_is(name, "esm") || ext_is(name, "esl") || flags.has(RecordFlags::ESM),
            light: ext_is(name, "esl") || flags.has(RecordFlags::ESL),
            slot: Slot::Full(0),
            masters,
        };
        let mut entries = self.entries.clone();
        match self.position(name) {
            Some(i) => entries[i] = e,
            None => entries.push(e),
        }
        entries.sort_by_key(|e| !e.master);
        Self::assign(entries)
    }

    /// Plugin index by name (case-insensitive).
    pub fn position(&self, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.name.eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, master: bool, light: bool, masters: &[&str]) -> LoadEntry {
        LoadEntry {
            name: name.into(),
            master,
            light,
            slot: Slot::Full(0),
            masters: masters.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn plugins_txt_and_ccc() {
        let t = "# comment\r\n*A.esp\r\nB.esp\r\n\r\n* C.esm \n";
        assert_eq!(
            parse_plugins_txt(t),
            [
                ("A.esp".to_string(), true),
                ("B.esp".to_string(), false),
                ("C.esm".to_string(), true)
            ]
        );
        assert_eq!(parse_ccc("x.esl\r\n\r\ny.esm"), ["x.esl", "y.esm"]);
    }

    #[test]
    fn slots_and_globals() {
        let lo = LoadOrder::assign(vec![
            entry("Skyrim.esm", true, false, &[]),
            entry("a.esl", true, true, &["Skyrim.esm"]),
            entry("b.esm", true, false, &["skyrim.esm"]),
            entry("c.esl", true, true, &[]),
        ])
        .unwrap();
        let slots: Vec<Slot> = lo.entries.iter().map(|e| e.slot).collect();
        assert_eq!(
            slots,
            [Slot::Full(0), Slot::Light(0), Slot::Full(1), Slot::Light(1)]
        );
        assert_eq!(Slot::Light(1).global(0x801), 0xFE00_1801);
        assert_eq!(Slot::of_global(0xFE00_1801), (Slot::Light(1), 0x801));
        assert_eq!(Slot::Full(2).global(0x0123_4567), 0x0223_4567);
    }

    /// Creation Club after the game's own files in its order, whatever plugins.txt says of it; masters before the rest;
    /// what is not in Data is left out.
    #[test]
    fn order_of_files() {
        let dir = std::env::temp_dir().join(format!("openck-order-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let header = openck_esp::RecordHeader::new(openck_esp::Sig(*b"TES4"), openck_esp::FormId(0));
        let empty = openck_esp::Plugin { header: openck_esp::Record::new(header, Vec::new()), entries: Vec::new() }.to_bytes();
        for n in ["Skyrim.esm", "Update.esm", "ccA.esl", "ccB.esm", "Pack.esl", "Lands.esm", "Mod.esp", "Off.esp"] {
            std::fs::write(dir.join(n), &empty).unwrap();
        }
        let txt = parse_plugins_txt("*Mod.esp\n*Pack.esl\n*Lands.esm\n*ccB.esm\nccA.esl\nOff.esp\n*Gone.esp\n");
        let lo = LoadOrder::build(&dir, &txt, &parse_ccc("ccGone.esl\nccA.esl\nccB.esm\n")).unwrap();
        let got: Vec<(&str, Slot)> = lo.entries.iter().map(|e| (e.name.as_str(), e.slot)).collect();
        assert_eq!(
            got,
            [
                ("Skyrim.esm", Slot::Full(0)),
                ("Update.esm", Slot::Full(1)),
                ("ccA.esl", Slot::Light(0)),
                ("ccB.esm", Slot::Full(2)),
                ("Pack.esl", Slot::Light(1)),
                ("Lands.esm", Slot::Full(3)),
                ("Mod.esp", Slot::Full(4)),
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn master_errors() {
        let missing = LoadOrder::assign(vec![entry("a.esp", false, false, &["X.esm"])]);
        assert!(matches!(missing, Err(Error::MissingMaster { .. })));
        let late = LoadOrder::assign(vec![
            entry("a.esp", false, false, &["b.esp"]),
            entry("b.esp", false, false, &[]),
        ]);
        assert!(matches!(late, Err(Error::MasterAfterPlugin { .. })));
    }

    #[test]
    fn masters_closure() {
        let lo = LoadOrder::assign(vec![
            entry("Skyrim.esm", true, false, &[]),
            entry("Other.esm", true, false, &["Skyrim.esm"]),
            entry("Lib.esl", true, true, &["Skyrim.esm"]),
            entry("Mod.esp", false, false, &["Lib.esl"]),
        ])
        .unwrap();
        let sub = lo.with_masters_of("mod.esp").unwrap();
        let names: Vec<&str> = sub.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Skyrim.esm", "Lib.esl", "Mod.esp"]);
        assert_eq!(sub.entries[2].slot, Slot::Full(1));
    }
}
