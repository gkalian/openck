//! `openck`: the OpenCK command line, see README.md.
//!
//! Source files are never changed: everything written goes to `-o`, and an existing file is overwritten only with
//! `--force`.

/// Like the standard `println!`, but a closed pipe (`| more`, `| head`) does not panic.
macro_rules! println {
    ($($t:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

mod args;
mod commands;
mod release;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub use args::Args;
use openck_data::DataFs;
use openck_data::mo2::Profile;
use openck_esp::{FormId, Plugin};
use openck_lang::{pick, tr};
use openck_plugins::{GlobalId, LoadOrder, PluginSet, find_file, parse_ccc, parse_plugins_txt};

/// The game and the plugin set around the working plugin.
pub struct Ctx {
    pub set: PluginSet,
    pub fs: DataFs,
    pub language: String,
    /// The working plugin.
    pub p: usize,
    /// Where it was taken from: the MO2 profile and Data may have different versions.
    pub path: PathBuf,
}

pub fn game(a: &Args) -> Result<PathBuf, String> {
    let root = match a.value("--game") {
        Some(s) => PathBuf::from(s),
        None => std::env::var_os("OPENCK_SKYRIM_DIR")
            .map(PathBuf::from)
            .ok_or(pick("the game is not given: --game or OPENCK_SKYRIM_DIR",
                "не указана игра: --game или OPENCK_SKYRIM_DIR"))?,
    };
    match root.join("Data").is_dir() {
        true => Ok(root),
        false => Err(tr!("{}: no Data folder", "{}: нет папки Data", root.display())),
    }
}

pub fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Ctx {
    /// Load the set for plugins `names` (names or paths). The first one is the working plugin.
    pub fn load(a: &Args, names: &[&str]) -> Result<Ctx, String> {
        let root = game(a)?;
        let data = root.join("Data");
        let ccc = parse_ccc(&std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default());
        let profile = match a.value("--mo2") {
            Some(d) => Some(Profile::load(Path::new(d), a.value("--profile").unwrap_or("Default"), &data).map_err(text)?),
            None => None,
        };
        let layers = profile.as_ref().map_or_else(|| vec![data.clone()], |p| p.layers.clone());
        // A plugin given by path replaces (or adds) the file with that name.
        let mut outside: HashMap<String, PathBuf> = HashMap::new();
        let mut list: Vec<String> = Vec::new();
        for n in names {
            let path = Path::new(n);
            let name = path.file_name().ok_or(tr!("{n}: not a file",
                "{n}: не файл"))?.to_string_lossy().into_owned();
            if path.components().count() > 1 {
                if !path.is_file() {
                    return Err(tr!("{n}: no such file", "{n}: нет такого файла"));
                }
                outside.insert(name.to_lowercase(), path.to_path_buf());
            } else if find_file(&layers, &name).is_none() {
                return Err(tr!("{name}: not in Data; give the path for a file elsewhere, or --mo2 for MO2 mods",
                    "{name}: нет в Data; для файла в другом месте укажите путь, для модов MO2 — --mo2"));
            }
            list.push(name);
        }
        let place = |n: &str| outside.get(&n.to_lowercase()).cloned().or_else(|| find_file(&layers, n));
        let mut want: Vec<(String, bool)> = match a.value("--plugins") {
            Some(f) => parse_plugins_txt(&std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?),
            None => Vec::new(),
        };
        // The profile's order: archives and the relative order of plugins come from it.
        let whole = match &profile {
            Some(p) => {
                let (o, dropped) = p.order(&ccc).map_err(text)?;
                dropped.iter().for_each(|d| eprintln!("{}", tr!("not loaded: {d}", "не загружен: {d}")));
                if want.is_empty() {
                    want = o.entries.iter().map(|e| (e.name.clone(), true)).collect();
                }
                Some(o)
            }
            None => None,
        };
        // Masters that are not among the required ones (a mod of a mod) also go into the order, before the plugin
        // itself.
        let mut queue = list.clone();
        let mut need: Vec<String> = Vec::new();
        while let Some(n) = queue.pop() {
            need.retain(|x: &String| !x.eq_ignore_ascii_case(&n));
            need.push(n.clone());
            if let Some(header) = place(&n).and_then(|p| openck_esp::read_header(&p).ok()) {
                queue.extend(Plugin { header, entries: vec![] }.masters());
            }
            if need.len() > 4096 {
                return Err(pick("the masters depend on each other in a circle",
                    "мастера ссылаются друг на друга по кругу").into());
            }
        }
        for n in need.into_iter().rev() {
            match want.iter_mut().find(|w| w.0.eq_ignore_ascii_case(&n)) {
                Some(w) => w.1 = true,
                None => want.push((n, true)),
            }
        }
        let inside: Vec<(String, bool)> =
            want.iter().filter(|w| !outside.contains_key(&w.0.to_lowercase())).cloned().collect();
        let mut base = LoadOrder::build_layers(&layers, &inside, &ccc).map_err(text)?;
        // Files given by path go in reverse list order: each next one may be a master of the previous one.
        let mut add: Vec<&String> = list.iter().filter(|n| outside.contains_key(&n.to_lowercase())).collect();
        while !add.is_empty() {
            let n = add.len();
            let mut last = String::new();
            add.retain(|name| {
                let path = &outside[&name.to_lowercase()];
                let r = openck_esp::read_header(path).map_err(text).and_then(|h| base.with_plugin(name, h).map_err(text));
                match r {
                    Ok(o) => {
                        base = o;
                        false
                    }
                    Err(e) => {
                        last = format!("{}: {e}", path.display());
                        true
                    }
                }
            });
            if add.len() == n {
                return Err(last);
            }
        }
        let order = match a.value("--plugins").is_some() || a.has("--full") {
            true => base,
            false => needed(&base, &list)?,
        };
        let set = PluginSet::load_files(&order, |n| place(n).unwrap_or(data.join(n))).map_err(text)?;
        let (fs, settings) = match (&profile, &whole) {
            (Some(p), Some(o)) => DataFs::for_profile(&root, p, o).map_err(text)?,
            _ => DataFs::for_game(&root, &order).map_err(text)?,
        };
        let p = set.position(&list[0]).ok_or(tr!("{}: not loaded", "{}: не загрузился", list[0]))?;
        Ok(Ctx {
            language: a.value("--language").map_or(settings.language, str::to_string),
            path: place(&list[0]).unwrap_or(data.join(&list[0])),
            set,
            fs,
            p,
        })
    }

    pub fn name(&self) -> &str {
        &self.set.plugins[self.p].entry.name
    }

    pub fn plugin(&self) -> &Plugin {
        &self.set.plugins[self.p].plugin
    }

    /// A form by FormID (as in the plugin) or editor ID.
    pub fn form(&self, s: &str) -> Result<GlobalId, String> {
        if s.len() == 8
            && let Ok(x) = u32::from_str_radix(s, 16)
        {
            return Ok(self.set.to_global(self.p, FormId(x)));
        }
        openck_conditions::EditorIds::build(&self.set)
            .find(s)
            .ok_or(tr!("'{s}': there is no such form, or the name is not unique",
                "«{s}»: нет такой формы, или имя не единственное"))
    }

    pub fn local(&self, s: &str) -> Result<FormId, String> {
        let g = self.form(s)?;
        self.set.to_local(self.p, g).ok_or(tr!("'{s}': the file of the form is not among the masters of the plugin",
            "«{s}»: файла формы нет среди мастеров плагина"))
    }
}

/// Only plugins `names` and their masters.
fn needed(base: &LoadOrder, names: &[String]) -> Result<LoadOrder, String> {
    let mut keep: Vec<String> = Vec::new();
    for n in names {
        for e in base.with_masters_of(n).map_err(text)?.entries {
            if !keep.iter().any(|k| k.eq_ignore_ascii_case(&e.name)) {
                keep.push(e.name);
            }
        }
    }
    base.only(&keep).map_err(text)
}

/// Write a file: a new one right away, an existing one only with `--force` and with a copy of the previous one. The
/// command's source file is not overwritten even with `--force`.
pub fn write_file(a: &Args, path: &Path, data: &[u8]) -> Result<(), String> {
    if path.exists() {
        if !a.has("--force") {
            return Err(tr!("{} already exists; to overwrite it use --force",
                "{} уже есть; чтобы перезаписать — --force", path.display()));
        }
        let me = std::fs::canonicalize(path).map_err(text)?;
        for r in &a.rest {
            let mut there = vec![Some(PathBuf::from(r)), game(a).ok().map(|g| g.join("Data").join(r))];
            if let (Some(d), Ok(g)) = (a.value("--mo2"), game(a)) {
                let p = Profile::load(Path::new(d), a.value("--profile").unwrap_or("Default"), &g.join("Data"));
                there.extend(p.map(|p| p.layers).unwrap_or_default().iter().map(|l| Some(l.join(r))));
            }
            if there.into_iter().flatten().any(|x| std::fs::canonicalize(x).is_ok_and(|x| x == me)) {
                return Err(tr!("{}: this is the source file, it cannot be overwritten",
                    "{}: это исходный файл, перезаписывать его нельзя", path.display()));
            }
        }
    }
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let dir = path.parent().unwrap_or(Path::new(".")).join("openck_backup");
    let b = openck_esp::Backups { dir, keep: 20 };
    let old = openck_esp::save_atomic(path, data, Some(&b)).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{}", tr!("written: {}, {} bytes", "записан {}, байт {}", path.display(), data.len()));
    if let Some(o) = old {
        println!("{}", tr!("the previous file: {}", "прежний файл: {}", o.display()));
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut it = match openck_lang::from_args(std::env::args().skip(1)) {
        Ok(a) => a.into_iter(),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let cmd = match it.next() {
        None => {
            println!("{}", args::usage());
            return ExitCode::from(2);
        }
        Some(c) if matches!(&c[..], "-h" | "--help" | "help") => {
            println!("{}", args::usage());
            return ExitCode::SUCCESS;
        }
        Some(c) => c,
    };
    match Args::parse(it).and_then(|a| commands::run(&cmd, &a)) {
        Ok(true) => ExitCode::SUCCESS,
        // There are findings.
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{}", tr!("error: {e}", "ошибка: {e}"));
            ExitCode::from(2)
        }
    }
}
