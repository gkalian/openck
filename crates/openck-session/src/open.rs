//! The Data dialog: which plugins there are, and loading the chosen ones with an active plugin.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use openck_data::DataFs;
use openck_esp::{Field, FormId, Hedr, Plugin, Record, RecordFlags, RecordHeader, Sig};
use openck_history::History;
use openck_lang::tr;
use openck_plugins::{IMPLICIT_MASTERS, LoadOrder, PluginSet, parse_ccc, parse_plugins_txt};

use crate::{Encoding, Result, Session, other};

/// A plugin file in Data, as the Data dialog lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Available {
    pub name: String,
    /// Loads among the masters (`.esm`/`.esl` or the ESM flag).
    pub master: bool,
    pub light: bool,
    /// Active in the game: an implicit master, Creation Club or a `*` line of plugins.txt.
    pub active: bool,
    pub masters: Vec<String>,
    /// The TES4 description (SNAM).
    pub description: String,
    /// The TES4 author (CNAM).
    pub author: String,
}

fn ext_is(name: &str, ext: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn is_plugin(name: &str) -> bool {
    ["esm", "esp", "esl"].iter().any(|e| ext_is(name, e))
}

/// The game's plugins.txt (`%LOCALAPPDATA%\Skyrim Special Edition\plugins.txt`).
pub fn plugins_txt() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Skyrim Special Edition").join("plugins.txt"))
}

fn zstring(f: Option<&Field>, enc: Encoding) -> String {
    f.map(|f| enc.decode(&f.data)).unwrap_or_default()
}

/// All plugin files of `<game>\Data` in the game's order: implicit masters, Creation Club, plugins.txt, the
/// rest by name; masters before the others. Files whose header does not read are skipped.
pub fn available(game: &Path) -> Result<Vec<Available>> {
    let data = game.join("Data");
    let ccc = parse_ccc(&std::fs::read_to_string(game.join("Skyrim.ccc")).unwrap_or_default());
    let txt = plugins_txt()
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| parse_plugins_txt(&String::from_utf8_lossy(&b)))
        .unwrap_or_default();
    let mut files: Vec<String> = std::fs::read_dir(&data)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| is_plugin(n))
        .collect();
    files.sort_by_key(|n| n.to_lowercase());
    let rank = |n: &str| -> (usize, usize) {
        let eq = |x: &str| x.eq_ignore_ascii_case(n);
        if let Some(i) = IMPLICIT_MASTERS.iter().position(|x| eq(x)) {
            return (0, i);
        }
        if let Some(i) = ccc.iter().position(|x| eq(x)) {
            return (1, i);
        }
        if let Some(i) = txt.iter().position(|(x, _)| eq(x)) {
            return (2, i);
        }
        (3, 0)
    };
    let enc = Encoding::for_language("english");
    let mut out = Vec::new();
    for name in files {
        let Ok(header) = openck_esp::read_header(data.join(&name)) else { continue };
        let flags = header.header.flags;
        let fields = header.fields().unwrap_or_default();
        let find = |s: &[u8; 4]| fields.iter().find(|f| f.sig == Sig(*s));
        let r = rank(&name);
        let active = r.0 < 2 || txt.iter().any(|(x, on)| *on && x.eq_ignore_ascii_case(&name));
        out.push(Available {
            master: ext_is(&name, "esm") || ext_is(&name, "esl") || flags.has(RecordFlags::ESM),
            light: ext_is(&name, "esl") || flags.has(RecordFlags::ESL),
            active,
            description: zstring(find(b"SNAM"), enc),
            author: zstring(find(b"CNAM"), enc),
            masters: Plugin { header, entries: Vec::new() }.masters(),
            name,
        });
    }
    out.sort_by_key(|a| (!a.master, rank(&a.name)));
    Ok(out)
}

/// The plugin edits go into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Active {
    /// A plugin among the loaded ones.
    Existing(String),
    /// A new plugin with this file name, written on the first save.
    New(String),
}

#[derive(Clone, Debug)]
pub struct OpenOptions {
    /// The game folder (with `Data` inside).
    pub game: PathBuf,
    /// The checked plugins; their masters are loaded too.
    pub plugins: Vec<String>,
    pub active: Active,
}

/// TES4 of a new plugin as the CK writes it: HEDR 1.71 with next object ID 0x800, author `DEFAULT`, INTV 1
/// (docs/formats/plugin.md#tes4). ⚠ The CK author comes from the ini user name; `DEFAULT` is what a CK without
/// one writes.
pub fn new_header() -> Record {
    let mut hedr = Vec::with_capacity(12);
    hedr.extend_from_slice(&Hedr::VERSION_171.to_le_bytes());
    hedr.extend_from_slice(&0u32.to_le_bytes());
    hedr.extend_from_slice(&0x800u32.to_le_bytes());
    let fields = vec![
        Field::new(Sig(*b"HEDR"), hedr),
        Field::new(Sig(*b"CNAM"), b"DEFAULT\0".to_vec()),
        Field::new(Sig(*b"INTV"), 1u32.to_le_bytes().to_vec()),
    ];
    Record::new(RecordHeader::new(Sig(*b"TES4"), FormId(0)), fields)
}

impl Session {
    /// Load the checked plugins and their masters, and make one plugin active.
    pub fn open(opts: &OpenOptions) -> Result<Session> {
        let data = opts.game.join("Data");
        let ccc = parse_ccc(&std::fs::read_to_string(opts.game.join("Skyrim.ccc")).unwrap_or_default());
        let (active_name, new) = match &opts.active {
            Active::Existing(n) => (n.clone(), false),
            Active::New(n) => (n.clone(), true),
        };
        if new {
            if !is_plugin(&active_name) || Path::new(&active_name).components().count() != 1 {
                return other(tr!("'{active_name}': the name of an .esp, .esm or .esl file is needed",
                    "«{active_name}»: нужно имя файла .esp, .esm или .esl"));
            }
            if data.join(&active_name).exists() {
                return other(tr!("{active_name} is already in Data", "{active_name} уже есть в Data"));
            }
        }
        let mut checked: Vec<String> = opts.plugins.clone();
        if !new && !checked.iter().any(|n| n.eq_ignore_ascii_case(&active_name)) {
            checked.push(active_name.clone());
        }
        checked.retain(|n| !(new && n.eq_ignore_ascii_case(&active_name)));
        // The checked plugins with all their masters (by the headers), in the Data dialog order.
        let files = available(&opts.game)?;
        let mut on: Vec<String> = Vec::new();
        let mut queue = checked.clone();
        while let Some(n) = queue.pop() {
            if on.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                continue;
            }
            match files.iter().find(|a| a.name.eq_ignore_ascii_case(&n)) {
                Some(a) => queue.extend(a.masters.iter().cloned()),
                None => return other(tr!("{n}: not in Data or its header cannot be read",
                    "{n}: нет в Data или заголовок не читается")),
            }
            on.push(n);
        }
        let want: Vec<(String, bool)> = files
            .iter()
            .map(|a| (a.name.clone(), on.iter().any(|x| x.eq_ignore_ascii_case(&a.name))))
            .collect();
        let full = LoadOrder::build(&data, &want, &ccc)?;
        let mut names: Vec<String> = Vec::new();
        for n in &checked {
            for e in full.with_masters_of(n)?.entries {
                if !names.iter().any(|x| x.eq_ignore_ascii_case(&e.name)) {
                    names.push(e.name);
                }
            }
        }
        let disk = full.only(&names)?;
        let mut set = PluginSet::load(&data, &disk)?;
        if new {
            let order = disk.with_plugin(&active_name, new_header())?;
            let mut by_name: HashMap<String, Plugin> =
                set.plugins.into_iter().map(|l| (l.entry.name.to_lowercase(), l.plugin)).collect();
            let mut list = Vec::new();
            for e in order.entries {
                let plugin = match by_name.remove(&e.name.to_lowercase()) {
                    Some(p) => p,
                    None => Plugin { header: new_header(), entries: Vec::new() },
                };
                list.push((e, plugin));
            }
            set = PluginSet::from_plugins(list)?;
        }
        let active = set.position(&active_name).ok_or_else(|| crate::Error::Other(tr!("{active_name} is not loaded",
            "{active_name} не загружен")))?;
        let order = LoadOrder { entries: set.plugins.iter().map(|l| l.entry.clone()).collect() };
        let (fs, settings) = DataFs::for_game(&opts.game, &order)?;
        let encoding = Encoding::for_language(&settings.language);
        let mut warnings = Vec::new();
        let tables = crate::lang::Tables::load(&set, &fs, &settings.language, &mut warnings);
        let mut languages = crate::lang::languages_of(&set, &fs, None);
        if let Err(i) = languages.binary_search(&settings.language) {
            languages.insert(i, settings.language.clone());
        }
        let active_languages = crate::lang::languages_of(&set, &fs, Some(active));
        let views = crate::views::Views::new(set.plugins[active].masters.clone());
        Ok(Session {
            game: opts.game.clone(),
            set,
            fs: std::sync::Arc::new(fs),
            language: settings.language,
            encoding,
            active,
            history: History::new(),
            unsaved_new: new,
            strings: tables.plugins,
            strings_dirty: false,
            others: Default::default(),
            languages,
            active_languages,
            world: None,
            catalog: None,
            rows: HashMap::new(),
            magic: std::sync::OnceLock::new(),
            flows: Default::default(),
            views,
            uses: Default::default(),
            looks: 0,
            warnings,
        })
    }
}
