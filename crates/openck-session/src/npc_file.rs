//! A face from a `.npc` file, the text the CK's Import of the actor's window reads
//! (docs/ck/form-windows.md#импорт-лица-из-npc).

use openck_esp::FormId;
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;

use crate::folders::{find, u32_at};
use crate::person::race_and_sex;
use crate::{Form, Result, Session, other};

/// 19 numbers: the sliders and one that is not a slider.
const MORPHS: usize = 76;
const FEATURES: usize = 16;
const EXTRA_PART: u8 = 8;
/// The kind of parts there may be several of.
const MISC: u32 = 0;

fn hex(x: &str) -> Option<u32> {
    let x = x.trim();
    u32::from_str_radix(x.strip_prefix("0x").or(x.strip_prefix("0X")).unwrap_or(x), 16).ok()
}

impl Session {
    /// Put the face of a `.npc` file into the actor: its own head parts and tint layers go first, as in the CK. Returns
    /// the lines that did not suit; the CK warns of them and goes on.
    pub fn import_face(&mut self, form: &mut Form, text: &str) -> Result<Vec<String>> {
        if form.sig.0 != *b"NPC_" {
            return other(tr!("{}: not an NPC", "{}: не NPC", form.sig));
        }
        // Another file with `:` in it must not cost the actor their face.
        const KEYS: [&str; 10] = ["Sex", "Race", "Slider", "Preset", "Weight", "Height", "HairColor", "Complexion", "HeadPart", "TintMask"];
        if !text.lines().any(|l| l.contains(':') && KEYS.iter().any(|k| l.trim_start().starts_with(k))) {
            return other(pick("the file has no line that describes a face",
                "в файле нет ни одной строки описания лица").to_string());
        }
        for name in ["Head Parts", "Tint Layers"] {
            while form.list_len(name) > 0 {
                form.list_remove(name, 0)?;
            }
        }
        for (sig, n, fill) in [(b"NAM9", MORPHS, 0), (b"NAMA", FEATURES, 0xFF)] {
            if form.bytes(sig).is_none_or(|b| b.len() < n) {
                form.set_bytes(sig, Some(&vec![fill; n]))?;
            }
        }
        let mut skipped = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| l.contains(':')) {
            if self.face_line(form, line)?.is_none() {
                skipped.push(line.to_string());
            }
        }
        Ok(skipped)
    }

    /// Numbers of forms in the file count the masters of the plugin the actor is in.
    fn face_form(&self, form: &Form, x: &str, sig: &[u8; 4]) -> Option<GlobalId> {
        let id = hex(x).filter(|&x| x != 0)?;
        let g = if id < 0x800 { GlobalId(id) } else { self.set.to_global(self.shown(form.form)?.0, FormId(id)) };
        self.sig_of(g).filter(|s| s.0 == *sig).map(|_| g)
    }

    /// The default of a face for the sex: a link of the race.
    /// A form a race names in a subrecord: the one that begins at byte `at`.
    pub fn race_link(&self, race: GlobalId, sig: &[u8; 4], at: usize) -> Option<GlobalId> {
        let (p, f) = self.shown_fields(race)?;
        u32_at(&find(&f, sig)?.data, at).filter(|&x| x != 0).map(|x| self.set.to_global(p, FormId(x)))
    }

    /// `None` if the line does not suit the actor.
    fn face_line(&mut self, form: &mut Form, line: &str) -> Result<Option<()>> {
        let mut parts = line.split(':');
        let (key, x) = (parts.next().unwrap_or(""), parts.next().unwrap_or("").trim());
        let number = |name: &str| key.strip_prefix(name).and_then(|n| n.trim().parse::<usize>().ok());
        let real = |x: &str| x.trim().parse::<f32>().ok().filter(|x| x.is_finite());
        let (race, female) = race_and_sex(form);
        let face = |s: &mut Session| race.map(|r| s.race_face(r, female)).unwrap_or_default();
        macro_rules! need {
            ($x:expr) => {
                match $x {
                    Some(x) => x,
                    None => return Ok(None),
                }
            };
        }
        if key.starts_with("Sex") {
            let on = need!(match x {
                "F" => Some(1),
                "M" => Some(0),
                _ => None,
            });
            let mut b = need!(form.bytes(b"ACBS"));
            b[0] = b[0] & !1 | on;
            form.set_bytes(b"ACBS", Some(&b))?;
        } else if key.starts_with("Race") {
            let g = need!(self.face_form(form, x, b"RACE"));
            form.set_link(b"RNAM", Some(g))?;
        } else if key.starts_with("Slider") {
            let (i, v) = need!(number("Slider").zip(real(x)));
            need!(put(form, b"NAM9", i, v.to_le_bytes())?);
        } else if key.starts_with("Preset") {
            let (i, v) = need!(number("Preset").zip(x.parse::<i64>().ok()));
            need!(put(form, b"NAMA", i, (v as u32).to_le_bytes())?);
        } else if key.starts_with("Weight") {
            form.set_bytes(b"NAM7", Some(&need!(real(x)).to_le_bytes()))?;
        } else if key.starts_with("Height") {
            form.set_bytes(b"NAM6", Some(&need!(real(x)).to_le_bytes()))?;
        } else if key.starts_with("HairColor") {
            let g = need!(self.face_form(form, x, b"CLFM"));
            need!(face(self).hair_colors.iter().find(|c| c.0 == g));
            let own = race.and_then(|r| self.race_link(r, b"HCLF", if female { 4 } else { 0 })) != Some(g);
            form.set_link(b"HCLF", own.then_some(g))?;
        } else if key.starts_with("Complexion") {
            let g = need!(self.face_form(form, x, b"TXST"));
            need!(face(self).complexions.iter().find(|c| c.0 == g));
            let own = race.and_then(|r| self.race_link(r, if female { b"DFTF" } else { b"DFTM" }, 0)) != Some(g);
            form.set_link(b"FTST", own.then_some(g))?;
        } else if key.starts_with("HeadPart") {
            let g = need!(self.face_form(form, x, b"HDPT"));
            let flags = self.shown_fields(g).and_then(|(_, f)| find(&f, b"DATA")?.data.first().copied()).unwrap_or(0);
            let face = face(self);
            // An extra part comes with the part it belongs to.
            if flags & EXTRA_PART != 0 || face.parts.iter().any(|p| p.0 == g) {
                return Ok(Some(()));
            }
            let kind = need!(face.fitting.iter().find(|p| p.0 == g)).1;
            let own = form.links("Head Parts");
            if let Some(i) = own.iter().position(|&o| o == g || kind != MISC && self.head_part(o).0 == kind) {
                form.list_remove("Head Parts", i)?;
            }
            form.add_link("Head Parts", g)?;
        } else if key.starts_with("TintMask") {
            let color = need!(hex(x));
            let value = need!(parts.next().and_then(real));
            let i = need!(number("TintMask"));
            let index = need!(face(self).tints.get(i)).index;
            let at = form.list_add("Tint Layers")?;
            let (index, color, value) = (index.to_le_bytes(), color.to_le_bytes(), ((value * 100.0) as i32).to_le_bytes());
            // No preset of the race.
            let all: [(u16, &[u8]); 4] = [(0, &index), (1, &color), (2, &value), (3, &[0xFF, 0xFF])];
            for (k, data) in all {
                form.set_bytes_at(&[&at[..], &[k]].concat(), data)?;
            }
        } else {
            return Ok(None);
        }
        Ok(Some(()))
    }
}

/// Write the number `i` of a field of numbers; `None` if it has no such number.
fn put(form: &mut Form, sig: &'static [u8; 4], i: usize, x: [u8; 4]) -> Result<Option<()>> {
    let mut b = form.bytes(sig).unwrap_or_default();
    let Some(to) = b.get_mut(i * 4..i * 4 + 4) else { return Ok(None) };
    to.copy_from_slice(&x);
    form.set_bytes(sig, Some(&b))?;
    Ok(Some(()))
}
