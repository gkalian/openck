//! Running LOD generators: AnvilLOD (console), xLODGen, TexGen and DynDOLOD (windowed).
//!
//! - AnvilLOD runs by itself and reports the result with its exit code.
//! - xLODGen, TexGen and DynDOLOD cannot run without a window: OpenCK opens them with the right paths, a person
//!   presses the buttons, and the result is seen from the log ([`log_result`]) and the files.
//!
//! A generator gets its own plugins.txt with the OpenCK set ([`write_plugins`]); the output folder is checked
//! ([`check_output`]): nothing is written into Data or the game folder.

use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use openck_lang::tr;
use openck_plugins::{IMPLICIT_MASTERS, LoadOrder};

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("{}", tr!("input/output: {_0}", "ввод-вывод: {_0}"))]
    Io(#[from] std::io::Error),
    #[error("{}", tr!("no file {}", "нет файла {}", _0.display()))]
    Missing(PathBuf),
    #[error("{}", tr!("the output folder {} is inside the game folder: the generators would overwrite its files",
        "папка вывода {} внутри папки игры: генераторы перезапишут её файлы", _0.display()))]
    InsideGame(PathBuf),
    #[error("{}", tr!("the game folder is inside the output folder {}: a generator may clear it",
        "папка игры лежит внутри папки вывода {}: генератор может её очистить", _0.display()))]
    AroundGame(PathBuf),
    #[error("{}", tr!("the output folder {} is the folder of a mod manager or the root of a disk",
        "папка вывода {} — папка менеджера модов или корень диска", _0.display()))]
    Unsafe(PathBuf),
    #[error("{}", tr!("the plugin name {_0} cannot be written to plugins.txt (encoding 1252)",
        "имя плагина {_0} не записать в plugins.txt (кодировка 1252)"))]
    PluginName(String),
    #[error("{}", tr!("the path {} has a quote or is not UTF-8 and cannot be passed",
        "путь {} с кавычкой или не из UTF-8 передать нельзя", _0.display()))]
    BadPath(PathBuf),
    #[error("{}", tr!("the world {_0} cannot be an argument", "мир {_0} не может быть аргументом"))]
    BadWorld(String),
}

type Result<T> = std::result::Result<T, ToolError>;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Tool {
    AnvilLod,
    XLodGen,
    TexGen,
    DynDolod,
}

impl Tool {
    /// Exe names in order of preference.
    pub fn executables(self) -> &'static [&'static str] {
        match self {
            Tool::AnvilLod => &["AnvilLOD.exe"],
            Tool::XLodGen => &[
                "xLODGenx64.exe",
                "SSELODGenx64.exe",
                "xLODGen.exe",
                "SSELODGen.exe",
            ],
            Tool::TexGen => &["TexGenx64.exe", "TexGen.exe"],
            Tool::DynDolod => &["DynDOLODx64.exe", "DynDOLOD.exe"],
        }
    }

    /// Runs by itself, without buttons.
    pub fn headless(self) -> bool {
        self == Tool::AnvilLod
    }

    /// Find the exe in the folder from the settings (or the exe itself, if that is what is given).
    pub fn find(self, path: &Path) -> Option<PathBuf> {
        if path.is_file() {
            let name = path.file_name()?.to_str()?;
            return self
                .executables()
                .iter()
                .any(|e| e.eq_ignore_ascii_case(name))
                .then(|| path.to_owned());
        }
        self.executables()
            .iter()
            .map(|e| path.join(e))
            .find(|p| p.is_file())
    }

    /// The tool's log; `None` means AnvilLOD keeps it in the output folder.
    pub fn log(self, exe: &Path) -> Option<PathBuf> {
        let dir = exe.parent()?;
        Some(match self {
            Tool::AnvilLod => return None,
            Tool::XLodGen => dir.join("SSELODGen_log.txt"),
            Tool::TexGen => dir.join("Logs").join("TexGen_SSE_log.txt"),
            Tool::DynDolod => dir.join("Logs").join("DynDOLOD_SSE_log.txt"),
        })
    }
}

/// What to generate and where.
#[derive(Clone, Debug)]
pub struct Job {
    pub game: PathBuf,
    pub output: PathBuf,
    /// plugins.txt with the set (see [`write_plugins`]).
    pub plugins: PathBuf,
    /// World EDIDs; empty means all. Windowed tools pick worlds in the window.
    pub worlds: Vec<String>,
    /// Extra AnvilLOD arguments (seasons, grass…).
    pub extra: Vec<String>,
}

/// plugins.txt of the set: active lines, without the game masters and Creation Club from `ccc`, which the game and
/// the tools load by themselves.
///
/// ⚠ The tools will add Creation Club plugins from Data even if the set does not have them.
pub fn plugins_text(order: &LoadOrder, ccc: &[String]) -> Result<Vec<u8>> {
    let mut out = b"# OpenCK\r\n".to_vec();
    for e in &order.entries {
        let own = |n: &str| n.eq_ignore_ascii_case(&e.name);
        if IMPLICIT_MASTERS.iter().any(|n| own(n)) || ccc.iter().any(|n| own(n)) {
            continue;
        }
        let (b, _, bad) = encoding_rs::WINDOWS_1252.encode(&e.name);
        if bad {
            return Err(ToolError::PluginName(e.name.clone()));
        }
        out.push(b'*');
        out.extend_from_slice(&b);
        out.extend_from_slice(b"\r\n");
    }
    Ok(out)
}

/// Write the set's plugins.txt into `dir` (an OpenCK temporary folder; the real plugins.txt is not touched).
pub fn write_plugins(dir: &Path, order: &LoadOrder, ccc: &[String]) -> Result<PathBuf> {
    let text = plugins_text(order, ccc)?;
    std::fs::create_dir_all(dir)?;
    let p = dir.join("plugins.txt");
    std::fs::write(&p, text)?;
    Ok(p)
}

/// Path components for comparison: without `.`/`..` and case. An existing path is resolved (links,
/// junctions); for a nonexistent one, the nearest existing folder.
fn parts(p: &Path) -> Result<Vec<String>> {
    let full = std::path::absolute(p)?;
    let mut base = full.as_path();
    let mut rest = Vec::new();
    let real = loop {
        if let Ok(r) = base.canonicalize() {
            break r;
        }
        match (base.parent(), base.file_name()) {
            (Some(up), Some(n)) => {
                rest.push(n.to_owned());
                base = up;
            }
            _ => break full.clone(),
        }
    };
    let mut real = real;
    real.extend(rest.into_iter().rev());
    Ok(real
        .components()
        .filter(|c| !matches!(c, Component::RootDir | Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect())
}

/// Whether a folder can be given to a generator: not inside the game or around it, not a mod manager folder, not a
/// drive
/// root. AnvilLOD clears the output folder before generating if the folder is its own.
pub fn check_output(game: &Path, output: &Path) -> Result<()> {
    let (g, o) = (parts(game)?, parts(output)?);
    if o.starts_with(&g) {
        return Err(ToolError::InsideGame(output.into()));
    }
    if g.starts_with(&o) {
        return Err(ToolError::AroundGame(output.into()));
    }
    let manager = [
        "ModOrganizer.ini",
        "ModOrganizer.exe",
        "SkyrimSE.exe",
        "Skyrim.esm",
    ]
    .iter()
    .any(|f| output.join(f).exists())
        || ["mods", "profiles"].iter().all(|f| output.join(f).is_dir());
    // The mod manager's own mods, profiles, overwrite folders: output goes only into a mod folder inside mods.
    let part = output.file_name().is_some_and(|n| {
        ["mods", "profiles", "overwrite"]
            .iter()
            .any(|x| n.eq_ignore_ascii_case(x))
    }) && output
        .parent()
        .is_some_and(|u| ["mods", "profiles"].iter().all(|f| u.join(f).is_dir()));
    if o.len() < 2 || manager || part {
        return Err(ToolError::Unsafe(output.into()));
    }
    Ok(())
}

/// Command line: an argument as is, or already with quotes inside (`-o:"path\"`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Arg {
    Plain(String),
    Raw(String),
}

fn text(p: &Path) -> Result<String> {
    let p = std::path::absolute(p)?;
    match p.to_str() {
        Some(s) if !s.contains('"') => Ok(s.to_owned()),
        _ => Err(ToolError::BadPath(p)),
    }
}

/// `-x:"path\"`: in xEdit a folder ends with `\`, and the quotes go around the path, not the whole argument.
fn switch(name: &str, p: &Path, dir: bool) -> Result<Arg> {
    let mut s = text(p)?;
    if dir && !s.ends_with('\\') {
        s.push('\\');
    }
    Ok(Arg::Raw(format!("-{name}:\"{s}\"")))
}

/// Tool arguments.
pub fn args(tool: Tool, job: &Job) -> Result<Vec<Arg>> {
    let data = job.game.join("Data");
    if tool == Tool::AnvilLod {
        let mut v: Vec<String> = vec!["generate".into()];
        for (k, p) in [
            ("--data", &data),
            ("--plugins", &job.plugins),
            ("--output", &job.output),
        ] {
            v.extend([k.into(), text(p)?]);
        }
        for w in &job.worlds {
            if w.is_empty() || w.starts_with('-') {
                return Err(ToolError::BadWorld(w.clone()));
            }
            v.extend(["--worldspace".into(), w.clone()]);
        }
        v.extend(job.extra.iter().cloned());
        return Ok(v.into_iter().map(Arg::Plain).collect());
    }
    Ok(vec![
        Arg::Plain("-sse".into()),
        switch("d", &data, true)?,
        switch("p", &job.plugins, false)?,
        switch("o", &job.output, true)?,
    ])
}

/// A line for the OpenCK log.
pub fn command_line(exe: &Path, args: &[Arg]) -> String {
    let mut s = format!("\"{}\"", exe.display());
    for a in args {
        match a {
            Arg::Plain(x) if x.contains([' ', '\t']) || x.is_empty() => {
                s.push_str(&format!(" \"{x}\""))
            }
            Arg::Plain(x) | Arg::Raw(x) => s.push_str(&format!(" {x}")),
        }
    }
    s
}

/// How the run ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Done,
    /// AnvilLOD: finished, but some blocks were not written.
    Incomplete,
    /// Did not start: an invalid option, no set or no folder.
    NotRun,
    /// Another exit code (`None` means the process was killed).
    Failed(Option<i32>),
    Cancelled,
}

/// The result by exit code. For windowed tools it says nothing about success: look at
/// [`log_result`].
pub fn outcome(tool: Tool, code: Option<i32>) -> Outcome {
    match (tool, code) {
        (_, Some(0)) => Outcome::Done,
        (Tool::AnvilLod, Some(1)) => Outcome::Incomplete,
        (Tool::AnvilLod, Some(2)) => Outcome::NotRun,
        (_, c) => Outcome::Failed(c),
    }
}

/// The log of xLODGen, TexGen, DynDOLOD: whether the last run finished and its errors. The log accumulates
/// runs; a new one starts with the line `… starting session …`.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LogResult {
    pub complete: bool,
    pub errors: Vec<String>,
}

pub fn log_result(tool: Tool, log: &str) -> LogResult {
    let mut r = LogResult::default();
    for l in log.lines() {
        if l.contains("starting session") {
            r = LogResult::default();
        }
        let low = l.to_lowercase();
        let done = match tool {
            Tool::AnvilLod => false,
            Tool::XLodGen => low.contains("lod generation complete"),
            Tool::TexGen => low.contains("texgen completed successfully"),
            Tool::DynDolod => low.contains("plugins generated successfully"),
        };
        r.complete |= done;
        // "< Error: Could not be resolved >" inside notes is not a tool error.
        if low.contains("<error:") || low.contains("] error:") || low.contains("exception in") {
            r.errors.push(l.trim().to_owned());
        }
    }
    r
}

/// Run and wait for the end. stdout and stderr lines go to `line` as they appear; `cancel` kills the
/// process. The arguments are already checked by [`args`].
pub fn run(
    tool: Tool,
    exe: &Path,
    job: &Job,
    cancel: &AtomicBool,
    line: &mut dyn FnMut(&str),
) -> Result<Outcome> {
    if !job.plugins.is_file() {
        return Err(ToolError::Missing(job.plugins.clone()));
    }
    check_output(&job.game, &job.output)?;
    let a = args(tool, job)?;
    std::fs::create_dir_all(&job.output)?;
    let code = spawn(exe, &a, tool.headless(), cancel, line)?;
    Ok(match code {
        None => Outcome::Cancelled,
        Some(c) => outcome(tool, c),
    })
}

/// `None` means cancelled, otherwise the exit code.
pub(crate) fn spawn(
    exe: &Path,
    args: &[Arg],
    hidden: bool,
    cancel: &AtomicBool,
    line: &mut dyn FnMut(&str),
) -> Result<Option<Option<i32>>> {
    if !exe.is_file() {
        return Err(ToolError::Missing(exe.into()));
    }
    let mut c = Command::new(exe);
    // xEdit tools look for their files next to themselves.
    if let Some(d) = exe.parent() {
        c.current_dir(d);
    }
    for a in args {
        match a {
            Arg::Plain(s) => {
                c.arg(s);
            }
            #[cfg(windows)]
            Arg::Raw(s) => {
                use std::os::windows::process::CommandExt;
                c.raw_arg(s);
            }
            #[cfg(not(windows))]
            Arg::Raw(s) => {
                c.arg(s.replace('"', ""));
            }
        }
    }
    #[cfg(windows)]
    if hidden {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let _ = hidden;
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn()?;
    let (tx, rx) = mpsc::channel::<String>();
    let pump = |r: Option<Box<dyn Read + Send>>, tx: mpsc::Sender<String>| {
        std::thread::spawn(move || {
            let Some(r) = r else { return };
            let mut r = BufReader::new(r);
            let mut b = Vec::new();
            while r.read_until(b'\n', &mut b).is_ok_and(|n| n > 0) {
                let s = String::from_utf8_lossy(&b).trim_end().to_owned();
                b.clear();
                if tx.send(s).is_err() {
                    break;
                }
            }
        })
    };
    let out = child
        .stdout
        .take()
        .map(|x| Box::new(x) as Box<dyn Read + Send>);
    let err = child
        .stderr
        .take()
        .map(|x| Box::new(x) as Box<dyn Read + Send>);
    pump(out, tx.clone());
    pump(err, tx);
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(s) => line(&s),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // The pipes are closed, the process may still be running.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(20))
            }
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        if let Some(s) = child.try_wait()? {
            // Read the rest; a grandchild process may hold the pipe, so do not wait long.
            while let Ok(l) = rx.recv_timeout(Duration::from_millis(300)) {
                line(&l);
            }
            return Ok(Some(s.code()));
        }
    }
}
