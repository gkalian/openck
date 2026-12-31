//! File → Export of the CK: text tables of the loaded forms (docs/ck/export.md). Responses and journal entries are in
//! [`openck_dialogue::quest::export`]; here are the rest. Columns are separated by tabs, lines end in CRLF, there is no
//! header; every form is written once, with the data of its last override.
//!
//! The formats are read from the CK 1.7.99 code; the order of the lines is ours where the CK follows its hash map.

use std::collections::HashSet;

use openck_dialogue::quest::Result;
use openck_dialogue::quest::export::{StringLookup, blank, clean, edid, form, line, text, topic_order, zstr};
use openck_esp::{Field, FormId, Record, RecordFlags, Sig};
use openck_plugins::{GlobalId, PluginSet};

/// The tables, by the CK's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    QuestObjectives,
    Names,
    Topics,
    GameSettings,
    Descriptions,
    FactionRanks,
    ActorValues,
    Ammo,
    BodyParts,
    /// Actors/Voice Types.
    Actors,
}

/// Texts written one file per form, and all together in one more file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Texts {
    Books,
    Messages,
}

impl Texts {
    /// The CK's name: the folder is `<name>`, the common file `<name> - Full Text.txt`.
    pub fn name(self) -> &'static str {
        match self {
            Texts::Books => "BookExport",
            Texts::Messages => "MessageExport",
        }
    }
}

/// Files of a text export: name without extension → contents.
#[derive(Clone, Debug, Default)]
pub struct TextFiles {
    pub files: Vec<(String, Vec<u8>)>,
    pub full: Vec<u8>,
}

/// The base of map markers.
const MAP_MARKER: GlobalId = GlobalId(0x10);
/// NPC template flag "Use Traits": the voice comes from the template.
const USE_TRAITS: u16 = 1;

fn find<'a>(f: &'a [Field], sig: &[u8; 4]) -> Option<&'a Field> {
    f.iter().find(|x| x.sig.0 == *sig)
}

fn u32_of(f: &Field) -> u32 {
    f.data.get(..4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn link(set: &PluginSet, p: usize, f: Option<&Field>) -> Option<GlobalId> {
    f.map(u32_of).filter(|x| *x != 0).map(|x| set.to_global(p, FormId(x)))
}

/// Every form of the set whose type passes `want`: in file order, once, the last override, without deleted ones.
fn each(set: &PluginSet, want: impl Fn(Sig) -> bool, mut f: impl FnMut(GlobalId, usize, &Record) -> Result<()>) -> Result<()> {
    let mut seen = HashSet::new();
    let mut err = Ok(());
    for (p, l) in set.plugins.iter().enumerate() {
        l.plugin.visit(|_, r| {
            if err.is_err() || !want(r.sig()) {
                return;
            }
            let g = set.to_global(p, r.form_id());
            if !seen.insert(g) {
                return;
            }
            if let Some((w, r)) = set.winner(g).filter(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)) {
                err = f(g, w, r);
            }
        });
    }
    err
}

/// Actor values with the inner flag of the CK: they are not in its file (2026-12-31).
const INNER_VALUES: [&[u8]; 8] = [
    b"AVPerceptionCondition",
    b"AVEnduranceCondition",
    b"AVLeftAttackCondition",
    b"AVRightAttackCondition",
    b"AVLeftMobilityCondition",
    b"AVRightMobilityCondition",
    b"AVBrainCondition",
    b"AVIgnoreCrippledLimbs",
];

/// One of the tab-separated tables.
pub fn table(set: &PluginSet, strings: StringLookup, what: Table) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let only = |s: &'static [u8; 4]| move |x: Sig| x.0 == *s;
    let name = |f: &[Field]| blank(find(f, b"EDID").map(|x| zstr(&x.data).to_vec()).unwrap_or_default());
    let get = |p: usize, r: &Record, f: &Field| text(set, p, r.sig(), f, strings);
    match what {
        Table::Names => names(set, strings, &mut out)?,
        Table::Topics => topics(set, strings, &mut out)?,
        Table::QuestObjectives => each(set, only(b"QUST"), |g, p, r| {
            let f = r.fields()?;
            let mut index = 0;
            for x in &f {
                match &x.sig.0 {
                    b"QOBJ" => index = x.data.get(..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]])),
                    b"NNAM" => line(&mut out, &[&form(g), &name(&f), index.to_string().as_bytes(), &clean(&get(p, r, x))]),
                    // Aliases follow the objectives.
                    b"ANAM" | b"ALST" | b"ALLS" => break,
                    _ => {}
                }
            }
            Ok(())
        })?,
        Table::GameSettings => each(set, only(b"GMST"), |_, p, r| {
            let f = r.fields()?;
            let id = name(&f);
            if id.first().is_some_and(|c| c.eq_ignore_ascii_case(&b's'))
                && let Some(d) = find(&f, b"DATA")
            {
                line(&mut out, &[&id, &clean(&get(p, r, d))]);
            }
            Ok(())
        })?,
        // Books and messages have exports of their own.
        Table::Descriptions => each(set, |s| !matches!(&s.0, b"BOOK" | b"MESG" | b"REFR" | b"INFO"), |g, p, r| {
            let f = r.fields()?;
            if let Some(d) = find(&f, b"DESC") {
                line(&mut out, &[&form(g), &name(&f), b"0", &clean(&get(p, r, d))]);
            }
            Ok(())
        })?,
        Table::FactionRanks => each(set, only(b"FACT"), |g, p, r| {
            let f = r.fields()?;
            let mut ranks = 0;
            for x in &f {
                // The CK counts the ranks itself, the number in RNAM is not used.
                let sex: &[u8] = match &x.sig.0 {
                    b"RNAM" => {
                        ranks += 1;
                        continue;
                    }
                    b"MNAM" => b"0",
                    b"FNAM" => b"1",
                    _ => continue,
                };
                let t = get(p, r, x);
                if ranks > 0 && !t.is_empty() {
                    line(&mut out, &[&form(g), &name(&f), (ranks - 1).to_string().as_bytes(), sex, &clean(&t)]);
                }
            }
            Ok(())
        })?,
        Table::ActorValues => each(set, only(b"AVIF"), |g, _, r| {
            let f = r.fields()?;
            if INNER_VALUES.contains(&zstr(find(&f, b"EDID").map_or(&[][..], |x| &x.data))) {
                return Ok(());
            }
            let short = find(&f, b"ANAM").map(|x| clean(zstr(&x.data))).unwrap_or_default();
            line(&mut out, &[&form(g), &name(&f), &blank(short)]);
            Ok(())
        })?,
        Table::Ammo => each(set, only(b"AMMO"), |g, p, r| {
            let f = r.fields()?;
            // Unlike the actor values: nothing, not a space.
            let short = find(&f, b"ONAM").map(|x| clean(&get(p, r, x))).unwrap_or_default();
            line(&mut out, &[&form(g), &name(&f), &short]);
            Ok(())
        })?,
        Table::BodyParts => each(set, only(b"BPTD"), |g, p, r| {
            let f = r.fields()?;
            line(&mut out, &[&form(g), &name(&f)]);
            for x in f.iter().filter(|x| x.sig.0 == *b"BPTN") {
                // The CK writes the zero at the end of a name too.
                line(&mut out, &[&[&get(p, r, x)[..], &[0]].concat()]);
            }
            Ok(())
        })?,
        Table::Actors => each(set, only(b"NPC_"), |g, p, r| {
            let f = r.fields()?;
            let traits = find(&f, b"ACBS").and_then(|x| x.data.get(18..20)).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            if traits & USE_TRAITS != 0 {
                return Ok(());
            }
            let of = |sig| -> Result<Vec<u8>> {
                let e = edid(set, link(set, p, find(&f, sig)))?;
                Ok(if e.is_empty() { b"--".to_vec() } else { e })
            };
            line(&mut out, &[&form(g), &name(&f), &of(b"VTCK")?, &of(b"RNAM")?]);
            Ok(())
        })?,
    }
    Ok(out)
}

/// Names of everything that has one, of map markers (type `MAPM`) and of regions' maps. Topics are apart.
fn names(set: &PluginSet, strings: StringLookup, out: &mut Vec<u8>) -> Result<()> {
    each(set, |s| !matches!(&s.0, b"DIAL" | b"INFO" | b"LAND" | b"NAVM" | b"NAVI"), |g, p, r| {
        let f = r.fields()?;
        let (sub, kind) = match &r.sig().0 {
            b"REFR" if link(set, p, find(&f, b"NAME")) == Some(MAP_MARKER) => (b"FULL", *b"MAPM"),
            b"REFR" => return Ok(()),
            b"REGN" => (b"RDMP", *b"REGN"),
            s => (b"FULL", *s),
        };
        let from = if r.sig().0 == *b"NPC_" { named_by(set, g, 0) } else { None };
        let t = match from.and_then(|b| set.winner(b)) {
            Some((q, b)) => find(&b.fields()?, sub).map(|x| text(set, q, b.sig(), x, strings)),
            None => find(&f, sub).map(|x| text(set, p, r.sig(), x, strings)),
        };
        if let Some(t) = t.filter(|t| !t.is_empty()) {
            line(out, &[&form(g), &blank(edid(set, Some(g))?), &kind, b" ", &clean(&t)]);
        }
        Ok(())
    })
}

/// The actor an actor takes its name from: that of the template with Use Base Data on. A levelled list gives none.
fn named_by(set: &PluginSet, npc: GlobalId, depth: u8) -> Option<GlobalId> {
    const USE_BASE_DATA: u16 = 0x80;
    let (p, r) = set.winner(npc).filter(|(_, r)| r.sig().0 == *b"NPC_" && depth < 32)?;
    let f = r.fields().ok()?;
    let flags = find(&f, b"ACBS").and_then(|x| x.data.get(18..20)).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    match link(set, p, find(&f, b"TPLT")).filter(|_| flags & USE_BASE_DATA != 0) {
        Some(t) => named_by(set, t, depth + 1),
        None => Some(npc),
    }
}

/// Topic names, each followed by the prompts of its responses.
fn topics(set: &PluginSet, strings: StringLookup, out: &mut Vec<u8>) -> Result<()> {
    let (topics, infos) = topic_order(set);
    let get = |g: GlobalId, sub: &[u8; 4]| -> Result<Option<Vec<u8>>> {
        let Some((p, r)) = set.winner(g).filter(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)) else { return Ok(None) };
        let f = r.fields()?;
        Ok(Some(find(&f, sub).map(|x| clean(&text(set, p, r.sig(), x, strings))).unwrap_or_default()))
    };
    for t in topics.into_iter().rev() {
        let Some(name) = get(t, b"FULL")? else { continue };
        let id = blank(edid(set, Some(t))?);
        line(out, &[&form(t), &id, b"InfoID: --------", &blank(name)]);
        for &i in infos.get(&t).map_or(&[][..], Vec::as_slice) {
            if let Some(prompt) = get(i, b"RNAM")?.filter(|x| !x.is_empty()) {
                line(out, &[&form(t), &id, format!("InfoID: {:08X}", i.0).as_bytes(), &prompt]);
            }
        }
    }
    Ok(())
}

/// Books or messages: the text of each form as it is, with no replacements.
pub fn texts(set: &PluginSet, strings: StringLookup, what: Texts) -> Result<TextFiles> {
    let mut out = TextFiles::default();
    let sig = match what {
        Texts::Books => *b"BOOK",
        Texts::Messages => *b"MESG",
    };
    each(set, |s| s.0 == sig, |g, p, r| {
        let f = r.fields()?;
        let get = |x: &Field| text(set, p, r.sig(), x, strings);
        let mut body = find(&f, b"DESC").map(get).unwrap_or_default();
        if what == Texts::Messages {
            body.extend(b"\r\n---\r\n");
            for x in f.iter().filter(|x| x.sig.0 == *b"ITXT") {
                body.extend(get(x));
                body.extend(b"\r\n");
            }
        } else if body.is_empty() {
            return Ok(());
        }
        let name = String::from_utf8_lossy(&edid(set, Some(g))?).into_owned();
        // An editor ID is a file name here: one that cannot be goes by its FormID.
        let good = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || "_- ".contains(c));
        out.full.extend(&body);
        out.full.extend(b"\r\n\r\n");
        out.files.push((if good { name } else { format!("{:08X}", g.0) }, body));
        Ok(())
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests;
