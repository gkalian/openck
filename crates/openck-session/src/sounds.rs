//! The sounds of the forms as something that can be played, and two jobs of the World Spaces window: the count of the
//! references by cells and the atlas of the distant trees (docs/ck/form-windows.md#эффекты-и-звук).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use openck_dialogue::voice::{Audio, FUZE, Fuz, RiffKind};
use openck_esp::{FormId, Sig};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;
use openck_world::CellKind;

use crate::folders::{find, u32_at};
use crate::{Error, Form, Result, Session};

fn other<T>(e: impl Into<String>) -> Result<T> {
    Err(Error::Other(e.into()))
}

/// The path in the game's data of a sound as the records have it: `Data\Sound\FX\a.wav`, `Music\b.xwm`, `FX\a.wav`.
fn place(path: &str) -> String {
    let p = path.trim_end_matches('\0').to_lowercase().replace('/', "\\");
    let p = p.trim_start_matches('\\').trim_start_matches("data\\");
    if p.starts_with("sound\\") || p.starts_with("music\\") { p.into() } else { format!("sound\\{p}") }
}

/// xWMA to WAV with the tool of the CK, in a folder of its own.
fn unpack(tool: &Path, xwm: &[u8]) -> Result<Vec<u8>> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if !tool.is_file() {
        return other(tr!("the sound is in xWMA and the CK tool is missing: {}",
            "звук в xWMA, а утилиты CK нет: {}", tool.display()));
    }
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("openck-sound-{}-{n}", std::process::id()));
    let made = (|| {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("a.xwm"), xwm)?;
        let mut c = Command::new(tool);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console window
        c.current_dir(&dir).args(["a.xwm", "a.wav"]).output()?;
        std::fs::read(dir.join("a.wav"))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    made.or_else(|e| other(tr!("xwmaencode did not unpack the sound: {e}", "xwmaencode не раскрыл звук: {e}")))
}

/// A sound that was read.
pub struct SoundFile {
    bytes: Vec<u8>,
    /// What unpacks it, if it is not a WAV file.
    tool: Option<PathBuf>,
}

impl SoundFile {
    pub fn wav(self) -> Result<Vec<u8>> {
        match self.tool {
            Some(t) => unpack(&t, &self.bytes),
            None => Ok(self.bytes),
        }
    }
}

impl Session {
    /// The files of an open form: of a descriptor, of a marker's descriptor, of a track of music.
    pub fn sound_paths(&self, form: &Form) -> Vec<String> {
        match &form.sig.0 {
            b"SOUN" => form.link(b"SDSC").and_then(|g| self.open_form(g).ok()).filter(|f| f.sig.0 == *b"SNDR").map(|f| self.sound_paths(&f)).unwrap_or_default(),
            b"SNDR" => {
                let Some(at) = form.list("Sounds") else { return Vec::new() };
                let n = form.value.element_count(&at) as u16;
                (0..n).map(|i| self.form_text(form, &[&at[..], &[i]].concat())).filter(|t| !t.is_empty()).collect()
            }
            b"MUST" => form.path(b"ANAM").map(|p| self.form_text(form, &p)).filter(|t| !t.is_empty()).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// The sounds with these editor IDs, by them in lowercase: descriptors, then markers.
    pub fn sounds_named(&self, names: &BTreeSet<String>) -> HashMap<String, GlobalId> {
        let mut out = HashMap::new();
        if names.is_empty() {
            return out;
        }
        for (_, g) in self.forms_now(&[Sig(*b"SNDR"), Sig(*b"SOUN")]) {
            let edid = self.editor_id(g).to_lowercase();
            if names.contains(&edid) {
                out.entry(edid).or_insert(g);
            }
        }
        out
    }

    /// The sound at a path of a record as a WAV file. The game takes an `.xwm` where the `.wav` is not there.
    pub fn sound_wav(&self, path: &str) -> Result<Vec<u8>> {
        self.sound_file(path)?.wav()
    }

    /// The same before it is unpacked: that takes a while and can be done in another thread.
    pub fn sound_file(&self, path: &str) -> Result<SoundFile> {
        let path = place(path);
        let stem = path.rsplit_once('.').map_or(&path[..], |x| x.0);
        let names = [path.clone(), format!("{stem}.wav"), format!("{stem}.xwm")];
        let Some(b) = names.iter().find_map(|n| self.fs.read(n).ok().flatten()) else { return other(tr!("no file {path}",
            "нет файла {path}")) };
        let bad = |e: &dyn std::fmt::Display| Error::Other(format!("{path}: {e}"));
        let b = if b.starts_with(&FUZE) { Fuz::decode(&b).map_err(|e| bad(&e))?.audio } else { b };
        match Audio::parse(&b).map_err(|e| bad(&e))?.kind {
            RiffKind::Wave => Ok(SoundFile { bytes: b, tool: None }),
            RiffKind::Xwma => Ok(SoundFile { bytes: b, tool: Some(self.game.join("Tools").join("Audio").join("xwmaencode.exe")) }),
        }
    }

    /// «Output Cell Ref Counts», as the CK writes it: a line for every cell of the world with X, Y and the Editor ID, then
    /// how many references and how many trees are in the cell, in the square of 3 × 3 cells around it and in that of 5 × 5.
    /// From the north to the south; the CK keeps no order.
    pub fn cell_ref_counts(&mut self, world: GlobalId) -> Result<String> {
        const NAMELESS: &str = "Wilderness";
        self.build_world()?;
        let w = self.world().unwrap();
        let mut all: BTreeMap<(i32, i32), (GlobalId, [usize; 2])> = BTreeMap::new();
        for (g, c) in &w.cells {
            if let CellKind::Exterior { world: of, x, y } = c.kind
                && of == world
            {
                let refs = w.refs_in(*g);
                let mut n = [0; 2];
                for r in refs.iter().filter_map(|r| w.refs.get(r)).filter(|r| !r.deleted) {
                    n[0] += 1;
                    n[1] += usize::from(r.base.and_then(|b| self.sig_of(b)) == Some(Sig(*b"TREE")));
                }
                all.insert((-y, x), (*g, n));
            }
        }
        let mut out = String::new();
        for (&(y, x), (g, _)) in &all {
            let name = Some(self.editor_id(*g)).filter(|n| !n.is_empty());
            out += &format!("{x}\t{}\t{}", -y, name.as_deref().unwrap_or(NAMELESS));
            for r in 0..3 {
                let near = (y - r..=y + r).flat_map(|b| all.range((b, x - r)..=(b, x + r)));
                let [refs, trees] = near.fold([0; 2], |a, (_, (_, n))| [a[0] + n[0], a[1] + n[1]]);
                out += &format!("\t{refs}\t{trees}");
            }
            out += "\r\n";
        }
        Ok(out)
    }

    /// How loud a sound goes to the reverb, by its output model. One without a model does not go there: the CK sets the
    /// level to nothing when it makes the voice, and only a model changes it.
    pub fn reverb_send(&self, sound: &Form) -> f32 {
        let model = sound.link(b"ONAM").and_then(|g| self.open_form(g).ok());
        model.and_then(|m| m.bytes(b"NAM1")?.get(3).copied()).map_or(0.0, |p| f32::from(p) / 100.0)
    }

    /// May a sound or a category go into a category: a category not into itself or what lies in it.
    pub fn fits_category(&self, g: GlobalId, to: GlobalId) -> bool {
        let up = |g| {
            let (p, f) = self.shown_fields(g)?;
            u32_at(&find(&f, b"PNAM")?.data, 0).filter(|x| *x != 0).map(|x| self.set.to_global(p, FormId(x)))
        };
        let mut seen = BTreeSet::new();
        let mut at = (self.sig_of(g) == Some(Sig(*b"SNCT"))).then_some(to);
        while let Some(c) = at.filter(|c| seen.insert(*c)) {
            if c == g {
                return false;
            }
            at = up(c);
        }
        true
    }

    /// «Categorize Sounds», «Categorize Categories»: put sounds and categories into a category as one step. How many went.
    pub fn categorize(&mut self, to: GlobalId, all: &[GlobalId]) -> Result<usize> {
        if self.sig_of(to) != Some(Sig(*b"SNCT")) {
            return other(pick("the category is not saved yet", "категория ещё не сохранена"));
        }
        let mut n = 0;
        self.placing("Categorize", |s| {
            for &g in all {
                let link = match s.sig_of(g).map(|x| x.0) {
                    Some([b'S', b'N', b'D', b'R']) => b"GNAM",
                    Some([b'S', b'N', b'C', b'T']) => b"PNAM",
                    _ => continue,
                };
                let mut form = s.open_form(g)?;
                if !form.editable || form.link(link) == Some(to) || !s.fits_category(g, to) {
                    continue;
                }
                form.set_link(link, Some(to))?;
                s.apply_items(&form)?;
                n += 1;
            }
            Ok(())
        })?;
        Ok(n)
    }

    /// Where the game looks for the atlas of the distant trees of a world.
    pub fn tree_atlas(&self, world: GlobalId) -> PathBuf {
        let name = self.editor_id(world);
        self.game.join("Data").join("Textures").join("Terrain").join(&name).join("Trees").join(format!("{name}TreeLOD.dds"))
    }

    /// Give a world another atlas: the file is copied to its place. The one that was there stays beside it as `.bak`.
    pub fn set_tree_atlas(&mut self, world: GlobalId, file: &Path) -> Result<PathBuf> {
        if self.sig_of(world) != Some(Sig(*b"WRLD")) || self.editor_id(world).is_empty() {
            return other(pick("the world has no EditorID", "у мира нет EditorID"));
        }
        let to = self.tree_atlas(world);
        if std::fs::canonicalize(file).ok().is_some_and(|f| std::fs::canonicalize(&to).ok() == Some(f)) {
            return Ok(to);
        }
        let old = to.with_extension("dds.bak");
        std::fs::create_dir_all(to.parent().unwrap()).and_then(|_| if to.is_file() && !old.exists() { std::fs::rename(&to, &old) } else { Ok(()) })?;
        std::fs::copy(file, &to)?;
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        let all = ["Data\\Sound\\FX\\A.wav", "Sound/FX/a.wav\0", "fx\\a.wav"].map(place);
        assert_eq!(all, ["sound\\fx\\a.wav"; 3]);
        assert_eq!(place("Data\\Music\\b.xwm"), "music\\b.xwm");
    }

    /// Reverb Send % is of the output model; a sound without one goes past the reverb.
    #[test]
    fn sent_to_the_reverb() {
        use openck_esp::{Field, FormId, Record, RecordHeader};
        let root = std::env::temp_dir().join(format!("openck-send-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Data")).unwrap();
        let rec = |sig: &[u8; 4], id, f: Vec<(&[u8; 4], Vec<u8>)>| Record::new(RecordHeader::new(Sig(*sig), FormId(id)), f.into_iter().map(|(s, d)| Field::new(Sig(*s), d)).collect());
        let model = rec(b"SOPM", 0x801, vec![(b"NAM1", vec![2, 0, 0, 40])]);
        let dry = rec(b"SNDR", 0x802, vec![(b"CNAM", vec![0; 4])]);
        let wet = rec(b"SNDR", 0x803, vec![(b"CNAM", vec![0; 4]), (b"ONAM", 0x801u32.to_le_bytes().to_vec())]);
        let mut p = openck_esp::Plugin { header: crate::open::new_header(), entries: Vec::new() };
        p.header.header.flags.set(openck_esp::RecordFlags::ESM, true);
        [model, dry, wet].into_iter().for_each(|r| p.insert_record(r).unwrap());
        std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
        let s = Session::open(&crate::OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: crate::Active::New("T.esp".into()) }).unwrap();
        assert_eq!([0x802, 0x803].map(|g| s.reverb_send(&s.open_form(GlobalId(g)).unwrap())), [0.0, 0.4]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn no_tool() {
        let e = unpack(Path::new("no such tool.exe"), b"RIFF").unwrap_err().to_string();
        assert!(e.contains("no such tool.exe"), "{e}");
    }
}
