//! The source of a script open in the editor: its text, the code page it is written in and the way back to the file.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use openck_esp::{Backups, save_atomic};
use openck_lang::{pick, tr};

use crate::papyrus::SOURCES;
use crate::text::Encoding;
use crate::{Error, Result, Session, other};

/// Where the sources of a game lie and how they are written: enough to work on them without the session.
#[derive(Clone, Debug)]
pub struct ScriptDesk {
    /// The first folder wins.
    pub folders: Vec<PathBuf>,
    encoding: Encoding,
    backups: Backups,
}

/// An open source.
#[derive(Clone, Debug)]
pub struct ScriptText {
    /// As the file is named.
    pub name: String,
    pub path: PathBuf,
    /// The text of the file with `\n` at the ends of lines.
    pub text: String,
    /// Why it cannot be edited.
    pub locked: Option<String>,
    /// The file as it was read or written last.
    was: Vec<u8>,
    seen: Option<SystemTime>,
    crlf: bool,
    bom: bool,
    utf8: bool,
}

/// What came of writing a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    Done,
    /// Another program changed the file since it was read; nothing is written.
    Changed,
}

const BOM: &[u8] = b"\xEF\xBB\xBF";

fn plain(t: &str) -> String {
    t.replace("\r\n", "\n").replace('\r', "\n")
}

fn time(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

impl ScriptDesk {
    /// Open the source of a script by its name, in any case.
    pub fn open(&self, script: &str) -> Result<ScriptText> {
        let file = format!("{script}.psc");
        let there = self.folders.iter().find(|d| d.join(&file).is_file());
        // The name as the folder has it.
        let named = |d: &PathBuf| std::fs::read_dir(d).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(&file)));
        match there.and_then(named) {
            Some(p) => self.read(&p),
            None => other(tr!("there is no source {file}", "исходника {file} нет")),
        }
    }

    /// There is a source of the script.
    pub fn has(&self, script: &str) -> bool {
        self.folders.iter().any(|d| d.join(format!("{script}.psc")).is_file())
    }

    pub fn read(&self, path: &Path) -> Result<ScriptText> {
        let fail = |e: std::io::Error| Error::Other(format!("{}: {e}", path.display()));
        // The time first: a change between the two is noticed then.
        let seen = time(path);
        let was = std::fs::read(path).map_err(fail)?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let bom = was.starts_with(BOM);
        let body = if bom { &was[3..] } else { &was[..] };
        let utf8 = bom || !body.is_ascii() && std::str::from_utf8(body).is_ok();
        let text = self.decode(body);
        let mut out = ScriptText { name, path: path.into(), text: plain(&text), locked: None, crlf: !text.contains('\n') || text.contains("\r\n"), bom, utf8, seen, was };
        if std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
            out.locked = Some(pick("the file is read-only", "файл только для чтения").into());
        } else if self.bytes(&out, &text, false).ok().as_deref() != Some(&out.was[..]) {
            out.locked = Some(pick("the file has bytes that are not text: they would be lost", "в файле есть байты, которые не текст: они бы пропали").into());
        }
        Ok(out)
    }

    /// A piece of a source as text.
    pub fn decode(&self, bytes: &[u8]) -> String {
        match std::str::from_utf8(bytes) {
            Ok(t) => t.to_string(),
            Err(_) => self.encoding.inner().decode_without_bom_handling(bytes).0.into_owned(),
        }
    }

    fn bytes(&self, s: &ScriptText, text: &str, ends: bool) -> Result<Vec<u8>> {
        let text = if ends && s.crlf { text.replace('\n', "\r\n") } else { text.to_string() };
        let mut out = if s.bom { BOM.to_vec() } else { Vec::new() };
        if s.utf8 {
            out.extend(text.as_bytes());
        } else {
            out.extend(self.encoding.encode(&text).map_err(|c| Error::Other(tr!("the code page has no character '{c}'", "в кодовой странице нет знака «{c}»")))?);
        }
        Ok(out)
    }

    /// Write the text to the file; the old one goes to the backups. `force`: even if another program changed it.
    pub fn save(&self, s: &mut ScriptText, text: &str, force: bool) -> Result<Written> {
        if let Some(why) = &s.locked {
            return other(format!("{}: {why}", s.path.display()));
        }
        let new = self.bytes(s, &plain(text), true)?;
        if !force && std::fs::read(&s.path).is_ok_and(|now| now != s.was) {
            return Ok(Written::Changed);
        }
        self.write(&s.path, &new)?;
        (s.text, s.was, s.seen) = (plain(text), new, time(&s.path));
        Ok(Written::Done)
    }

    pub(crate) fn write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let fail = |e: String| Error::Other(format!("{}: {e}", path.display()));
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| fail(e.to_string()))?;
        }
        save_atomic(path, bytes, Some(&self.backups)).map_err(|e| fail(e.to_string()))?;
        Ok(())
    }
}

impl ScriptText {
    /// The file is not the one that was read, by its time.
    pub fn stale(&self) -> bool {
        time(&self.path).is_some_and(|t| Some(t) != self.seen)
    }

    /// The byte of [`ScriptText::text`] for a byte of the file: the ends of lines and the letters have other lengths there.
    pub fn place(&self, at: usize) -> usize {
        let mut n = if self.bom { 3 } else { 0 };
        for (i, c) in self.text.char_indices() {
            if n >= at {
                return i;
            }
            n += match c {
                '\n' if self.crlf => 2,
                c if self.utf8 => c.len_utf8(),
                _ => 1,
            };
        }
        self.text.len()
    }
}

impl Session {
    pub fn script_desk(&self) -> ScriptDesk {
        let data = self.game.join("Data");
        ScriptDesk {
            folders: SOURCES.iter().map(|f| data.join(f)).collect(),
            encoding: self.encoding,
            backups: Backups { dir: self.game.join("OpenCK_backup").join("Scripts"), keep: 20 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk(tag: &str, language: &str) -> ScriptDesk {
        let root = std::env::temp_dir().join(format!("openck-desk-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();
        ScriptDesk { folders: vec![root.join("a"), root.join("b")], encoding: Encoding::for_language(language), backups: Backups { dir: root.join("old"), keep: 5 } }
    }

    /// Only what was typed changes: the code page, the mark at the start and the ends of lines stay.
    #[test]
    fn a_source_keeps_its_way_of_writing() {
        let d = desk("keep", "russian");
        let at = d.folders[1].join("One.psc");
        for (was, new) in [
            (&b"a ; \xC7\xEE\r\nb\r\n"[..], &b"a ; \xC7\xEE\r\nb\r\n;\xC7\r\n"[..]),
            ("a ; \u{417}\nb\n".as_bytes(), "a ; \u{417}\nb\n;\u{417}\n".as_bytes()),
            ("\u{FEFF}a\r\n".as_bytes(), "\u{FEFF}a\r\n;\u{417}\r\n".as_bytes()),
            (b"a\n", b"a\n;\xC7\n"),
        ] {
            std::fs::write(&at, was).unwrap();
            let mut s = d.open("ONE").unwrap();
            assert_eq!((&s.name[..], &s.locked, s.stale()), ("One", &None, false));
            let same = s.text.clone();
            // «a» of the second line, or the end.
            let b = was.iter().position(|b| *b == b'b').unwrap_or(was.len());
            assert_eq!(s.place(b), same.find('b').unwrap_or(same.len()));
            assert_eq!(d.save(&mut s, &same, false).unwrap(), Written::Done);
            assert_eq!(std::fs::read(&at).unwrap(), was);
            assert_eq!(d.save(&mut s, &format!("{same};\u{417}\n"), false).unwrap(), Written::Done);
            assert_eq!(std::fs::read(&at).unwrap(), new);
        }
        // The code page has no such letter: the file stays.
        let mut s = d.open("One").unwrap();
        assert!(d.save(&mut s, "\u{4E00}", false).is_err());
        assert_eq!(std::fs::read(&at).unwrap(), b"a\n;\xC7\n");
        std::fs::remove_dir_all(d.folders[0].parent().unwrap()).unwrap();
    }

    #[test]
    fn a_change_from_outside_is_not_lost() {
        let d = desk("outside", "english");
        std::fs::write(d.folders[0].join("Two.psc"), "first").unwrap();
        std::fs::write(d.folders[1].join("Two.psc"), "second").unwrap();
        let mut s = d.open("two").unwrap();
        assert_eq!(s.text, "first");
        std::fs::write(&s.path, "other").unwrap();
        assert_eq!(d.save(&mut s, "mine", false).unwrap(), Written::Changed);
        assert_eq!(std::fs::read_to_string(&s.path).unwrap(), "other");
        assert_eq!(d.save(&mut s, "mine", true).unwrap(), Written::Done);
        assert_eq!(std::fs::read_to_string(&s.path).unwrap(), "mine");
        assert_eq!(std::fs::read_dir(d.backups.dir.clone()).unwrap().count(), 1);
        assert!(d.open("Three").is_err());
        let mut p = std::fs::metadata(&s.path).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&s.path, p.clone()).unwrap();
        let mut s = d.open("Two").unwrap();
        assert!(s.locked.is_some() && d.save(&mut s, "no", true).is_err());
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        std::fs::set_permissions(&s.path, p).unwrap();
        std::fs::remove_dir_all(d.folders[0].parent().unwrap()).unwrap();
    }
}
