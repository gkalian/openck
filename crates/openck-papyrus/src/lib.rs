//! PapyrusCompiler as a process: default paths for the game installation, running it, parsing the output.
//!
//! The compiler is `<game>\Papyrus Compiler\PapyrusCompiler.exe` (.NET Framework, ships with the CK). How it
//! behaves and what it writes: docs/formats/papyrus.md#компиляция.

mod output;
mod own;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use openck_lang::tr;
pub use output::{Diagnostic, Kind, Output, parse};
pub use own::{Builder, Own};

/// Skyrim's flags file name; the compiler looks for it in the import folders.
pub const FLAGS_FILE: &str = "TESV_Papyrus_Flags.flg";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("no compiler: {}", "нет компилятора: {}", _0.display()))]
    NoCompiler(PathBuf),
    #[error("{}", tr!("no script sources (Data\\Source\\Scripts or Data\\Scripts\\Source) in {}",
        "нет исходников скриптов (Data\\Source\\Scripts или Data\\Scripts\\Source) в {}", _0.display()))]
    NoSources(PathBuf),
    #[error("{}", tr!("cannot start the compiler: {_0}", "не удалось запустить компилятор: {_0}"))]
    Spawn(#[source] std::io::Error),
    #[error("{}: {_1}", _0.display())]
    Write(PathBuf, String),
}

/// The folders of `Data` with script sources, in the order the compiler looks through them.
fn sources(data: &Path) -> Result<Vec<PathBuf>, Error> {
    let has_psc = |p: &Path| std::fs::read_dir(p).is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("psc")))));
    let found: Vec<PathBuf> = [data.join("Scripts").join("Source"), data.join("Source").join("Scripts")].into_iter().filter(|p| has_psc(p)).collect();
    match found.is_empty() {
        true => Err(Error::NoSources(data.into())),
        false => Ok(found),
    }
}

/// What to compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// One `.psc` by path.
    File(PathBuf),
    /// A script by name: the compiler looks for `<name>.psc` in the import folders.
    Name(String),
    /// All `.psc` of a folder (`-all`), in parallel.
    Folder(PathBuf),
}

/// Run settings. The order of `imports` matters: the first folder where the script is found wins,
/// so the mod's and SKSE sources come before vanilla ones.
#[derive(Clone, Debug)]
pub struct Compiler {
    pub exe: PathBuf,
    /// Name or path of the flags file.
    pub flags: String,
    pub imports: Vec<PathBuf>,
    /// Where to put `.pex`; the compiler creates the folder itself.
    pub output: PathBuf,
    /// `-optimize`.
    pub optimize: bool,
    /// `-debug` ⚠ (what exactly it changes was not checked).
    pub debug: bool,
}

/// The run result.
#[derive(Clone, Debug)]
pub struct Run {
    /// Exit code: 0 means everything compiled, −1 means at least one file has an error.
    pub exit_code: Option<i32>,
    pub output: Output,
    pub elapsed: Duration,
    /// Output as is.
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    pub fn ok(&self) -> bool {
        self.exit_code == Some(0) && self.output.errors().next().is_none()
    }
}

impl Compiler {
    /// Settings for a game installation: the compiler from `Papyrus Compiler`, output into `Data\Scripts`.
    /// Import folders in order: `extra_imports`, `Data\Scripts\Source` (the LE path; SKSE puts its
    /// sources there, and they must override vanilla ones), `Data\Source\Scripts` (SSE vanilla).
    /// Only those that contain `.psc` are taken.
    pub fn for_game(game_root: &Path, extra_imports: &[PathBuf]) -> Result<Compiler, Error> {
        let exe = game_root
            .join("Papyrus Compiler")
            .join("PapyrusCompiler.exe");
        if !exe.is_file() {
            return Err(Error::NoCompiler(exe));
        }
        let data = game_root.join("Data");
        let mut imports = extra_imports.to_vec();
        imports.extend(sources(&data)?);
        Ok(Compiler {
            exe,
            flags: FLAGS_FILE.into(),
            imports,
            output: data.join("Scripts"),
            optimize: false,
            debug: false,
        })
    }

    /// The compiler's command line arguments.
    pub fn args(&self, target: &Target) -> Vec<String> {
        let mut a = vec![match target {
            Target::File(p) | Target::Folder(p) => p.display().to_string(),
            Target::Name(n) => n.clone(),
        }];
        if matches!(target, Target::Folder(_)) {
            a.push("-all".into());
        }
        a.push(format!("-f={}", self.flags));
        let imports: Vec<String> = self
            .imports
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        a.push(format!("-i={}", imports.join(";")));
        a.push(format!("-o={}", self.output.display()));
        if self.optimize {
            a.push("-op".into());
        }
        if self.debug {
            a.push("-d".into());
        }
        a
    }

    /// Run and wait. No console window appears.
    pub fn run(&self, target: &Target) -> Result<Run, Error> {
        let args = self.args(target);
        let start = Instant::now();
        let o = command(&self.exe, &args).output().map_err(Error::Spawn)?;
        let stdout = decode(&o.stdout);
        let stderr = decode(&o.stderr);
        Ok(Run {
            exit_code: o.status.code(),
            output: parse(&stdout, &stderr),
            elapsed: start.elapsed(),
            stdout,
            stderr,
        })
    }
}

/// .NET console output is in its code page. With `chcp 65001` it is UTF-8; if it is not UTF-8, it is
/// read as Windows-1252 (for ASCII it matches OEM 437).
fn decode(b: &[u8]) -> String {
    let s = match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(b).0.into_owned(),
    };
    s.replace("\r\n", "\n")
}

/// The launch command. The compiler writes in the console code page; for the hidden console of a windowless process
/// that is OEM (437 on English Windows), and Cyrillic in paths turns into `?`. So we
/// launch through `cmd /c chcp 65001`. cmd would expand `%` as a variable, so with it we launch
/// directly (non-ASCII in paths then arrives as `?`).
#[cfg(windows)]
fn command(exe: &Path, args: &[String]) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe_s = exe.display().to_string();
    let mut c = if args.iter().chain([&exe_s]).any(|a| a.contains(['%', '"'])) {
        let mut c = Command::new(exe);
        c.args(args);
        c
    } else {
        let mut line = format!("/d /s /c \"chcp 65001 >nul && \"{exe_s}\"");
        for a in args {
            line.push_str(" \"");
            line.push_str(a);
            line.push('"');
        }
        line.push('"');
        let mut c = Command::new("cmd.exe");
        c.raw_arg(line);
        c
    };
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

#[cfg(not(windows))]
fn command(exe: &Path, args: &[String]) -> Command {
    let mut c = Command::new(exe);
    c.args(args);
    c
}

pub mod psc;
pub mod pex;
pub mod vmad;
pub mod fragments;
