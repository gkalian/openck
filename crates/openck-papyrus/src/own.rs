//! Compiling scripts for a game installation: by PapyrusCompiler or, where it is not installed, by our own compiler
//! ([`crate::psc::compile`]), with the same output.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use openck_lang::pick;

use crate::psc::{self, Library, Stamp, line_col};
use crate::{Compiler, Error, Run, Target, parse, sources};

/// Our own compiler with the sources of an installation. Scripts read once are kept: several threads may build at once.
#[derive(Debug)]
pub struct Own {
    lib: Library,
    pub output: PathBuf,
}

/// Who builds the scripts.
#[derive(Debug)]
pub enum Builder {
    Game(Compiler),
    Own(Own),
}

fn seconds(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Own {
    /// The folders of the sources and of the output are those of [`Compiler::for_game`].
    pub fn for_game(game_root: &Path) -> Result<Own, Error> {
        let data = game_root.join("Data");
        Ok(Own { lib: Library::new(&sources(&data)?), output: data.join("Scripts") })
    }

    /// Build one script by name. What is said is worded as PapyrusCompiler does it, for [`parse`].
    pub fn run(&self, name: &str) -> Result<Run, Error> {
        let start = Instant::now();
        let mut stdout = format!("Compiling \"{name}\"...\n");
        let mut stderr = String::new();
        let src = self.lib.get(name);
        let now = seconds(SystemTime::now());
        let modified = src.as_ref().and_then(|s| std::fs::metadata(&s.path).ok()?.modified().ok()).map_or(now, seconds);
        // User and computer names are not written into the PEX.
        match psc::compile(&self.lib, name, &Stamp { compiled: now, modified, ..Stamp::default() }) {
            Ok(pex) => {
                let name = src.as_ref().map_or(name, |s| &s.script.name.text);
                let path = self.output.join(format!("{name}.pex"));
                let fail = |e: String| Error::Write(path.clone(), e);
                let bytes = pex.encode();
                if crate::pex::Pex::decode(&bytes).map(|p| p.encode()).as_ref() != Ok(&bytes) {
                    return Err(fail(pick("the built PEX cannot be read back", "собранный PEX не читается обратно").into()));
                }
                std::fs::create_dir_all(&self.output).map_err(|e| fail(e.to_string()))?;
                openck_esp::save_atomic(&path, &bytes, None).map_err(|e| fail(e.to_string()))?;
                stdout.push_str(&format!("Starting assembly of {name}\nAssembly succeeded\n"));
            }
            Err(errors) => {
                for e in errors {
                    let (file, (line, col)) = match &src {
                        Some(s) => (s.path.display().to_string(), line_col(&s.text, e.span.from)),
                        None => ("<unknown>".into(), (0, 0)),
                    };
                    stderr.push_str(&format!("{file}({line},{col}): {}\n", e.text));
                }
                stdout.push_str(&format!("Failed on {name}\n"));
            }
        }
        let exit_code = Some(if stderr.is_empty() { 0 } else { -1 });
        Ok(Run { exit_code, output: parse(&stdout, &stderr), elapsed: start.elapsed(), stdout, stderr })
    }
}

impl Builder {
    /// PapyrusCompiler if the installation has it, else our own compiler.
    pub fn for_game(game_root: &Path) -> Result<Builder, Error> {
        match Compiler::for_game(game_root, &[]) {
            Ok(c) => Ok(Builder::Game(c)),
            Err(Error::NoCompiler(_)) => Own::for_game(game_root).map(Builder::Own),
            Err(e) => Err(e),
        }
    }

    /// Build one script by name.
    pub fn run(&self, name: &str) -> Result<Run, Error> {
        match self {
            Builder::Game(c) => c.run(&Target::Name(name.into())),
            Builder::Own(c) => c.run(name),
        }
    }

    pub fn is_own(&self) -> bool {
        matches!(self, Builder::Own(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An installation without PapyrusCompiler: a good script is built, a bad and a missing one tell what is wrong.
    #[test]
    fn builds_without_the_compiler() {
        let root = std::env::temp_dir().join(format!("openck-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(matches!(Builder::for_game(&root), Err(Error::NoSources(_))));
        let src = root.join("Data").join("Source").join("Scripts");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("OckGood.psc"), "Scriptname OckGood\nInt Function F()\n\treturn 1\nEndFunction\n").unwrap();
        std::fs::write(src.join("OckBad.psc"), "Scriptname OckBad extends OckGood\nFunction G()\n\tInt x = \"a\"\nEndFunction\n").unwrap();
        let b = Builder::for_game(&root).unwrap();
        assert!(b.is_own());

        let r = b.run("ockgood").unwrap();
        assert!(r.ok(), "{r:?}");
        assert_eq!(r.output.succeeded, ["OckGood"]);
        let pex = crate::pex::Pex::decode(&std::fs::read(root.join("Data").join("Scripts").join("OckGood.pex")).unwrap()).unwrap();
        assert_eq!((&pex.user[..], &pex.machine[..]), (&b""[..], &b""[..]));

        let r = b.run("OckBad").unwrap();
        assert!(!r.ok());
        let d = r.output.for_script("OckBad");
        assert_eq!((d.len(), d[0].line, d[0].column), (1, 3, 2));
        assert!(!root.join("Data").join("Scripts").join("OckBad.pex").exists());
        let r = b.run("OckNobody").unwrap();
        assert!(!r.ok() && r.stderr.contains("ocknobody"), "{r:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
