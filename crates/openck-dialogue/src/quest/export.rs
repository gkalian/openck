//! Export as in the CK: tab-separated text files, CRLF, docs/formats/quests.md#экспорт.
//!
//! - [`dialogue`]: responses: `FormID`, quest, branch, topic, subtype, response number, text, actor note, `Walk Away`;
//! - [`quests`]: the journal: `FormID`, quest, stage, journal entry, text.
//!
//! The rules were taken from CK 1.7.99 files for Dwarfsphere with masters (2026-11-30).

use std::collections::BTreeMap;

use openck_esp::{Field, FormId, GroupType, RecordFlags, Sig};
use openck_plugins::{GlobalId, PluginSet};

use crate::quest::Result;
use crate::quest::read::{find, u32_at};

/// lstring text: (plugin, record type, subrecord, string ID).
pub type StringLookup<'a> = &'a dyn Fn(usize, Sig, Sig, u32) -> Option<Vec<u8>>;

const WALK_AWAY: u32 = 0x80;

pub fn zstr(d: &[u8]) -> &[u8] {
    d.split(|c| *c == 0).next().unwrap_or(d)
}

/// The CK writes an empty field as a space.
pub fn blank(s: Vec<u8>) -> Vec<u8> {
    if s.is_empty() { b" ".to_vec() } else { s }
}

/// Text in a table, from the CK code: a quote is replaced with `[QUOTE]`, a tab with `[TAB]`, a line end (CRLF, CR or
/// LF) with `[CRLF]`.
pub fn clean(s: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(s.len());
    for (i, &c) in s.iter().enumerate() {
        match c {
            b'"' => o.extend(b"[QUOTE]"),
            b'\t' => o.extend(b"[TAB]"),
            b'\n' if i > 0 && s[i - 1] == b'\r' => {}
            b'\r' | b'\n' => o.extend(b"[CRLF]"),
            c => o.push(c),
        }
    }
    o
}

pub fn text(set: &PluginSet, p: usize, rec: Sig, f: &Field, strings: StringLookup) -> Vec<u8> {
    if !set.plugins[p].plugin.flags().has(RecordFlags::LOCALIZED) {
        return zstr(&f.data).to_vec();
    }
    match u32_at(&f.data, 0) {
        0 => Vec::new(),
        id => zstr(&strings(p, rec, f.sig, id).unwrap_or_default()).to_vec(),
    }
}

pub fn edid(set: &PluginSet, g: Option<GlobalId>) -> Result<Vec<u8>> {
    let Some((_, r)) = g.and_then(|g| set.winner(g)) else {
        return Ok(Vec::new());
    };
    Ok(find(&r.fields()?, b"EDID").map(|f| zstr(&f.data).to_vec()).unwrap_or_default())
}

pub fn line(out: &mut Vec<u8>, cols: &[&[u8]]) {
    out.extend(cols.join(&b'\t'));
    out.extend(b"\r\n");
}

pub fn form(g: GlobalId) -> Vec<u8> {
    format!("FormID: {:08X}", g.0).into_bytes()
}

/// Responses of the quests that `quest` selects (everything is `|_| true`). Topics from last to first, a topic's
/// responses
/// by PNAM, as loading places them. Responses are numbered consecutively from zero. Responses without their own
/// response
/// texts (taking a shared response's) are not output.
pub fn dialogue(set: &PluginSet, strings: StringLookup, quest: impl Fn(GlobalId) -> bool) -> Result<Vec<u8>> {
    let (topics, infos) = topic_order(set);
    let mut out = Vec::new();
    for t in topics.into_iter().rev() {
        let Some((tp, tr)) = set.winner(t) else { continue };
        let f = tr.fields()?;
        let link = |sig: &[u8; 4]| {
            find(&f, sig)
                .map(|x| u32_at(&x.data, 0))
                .filter(|x| *x != 0)
                .map(|x| set.to_global(tp, FormId(x)))
        };
        let q = link(b"QNAM");
        if !q.is_some_and(&quest) {
            continue;
        }
        let quest_name = edid(set, q)?;
        let branch = blank(edid(set, link(b"BNAM"))?);
        let topic = blank(edid(set, Some(t))?);
        let subtype = find(&f, b"SNAM").map(|x| zstr(&x.data).to_vec()).unwrap_or_default();
        for &i in infos.get(&t).map_or(&[][..], Vec::as_slice) {
            let Some((ip, ir)) = set.winner(i) else { continue };
            if ir.header.flags.has(RecordFlags::DELETED) {
                continue;
            }
            let f = ir.fields()?;
            let flags = find(&f, b"ENAM").map_or(0, |x| u32_at(&x.data, 0));
            let walk: &[u8] = if flags & WALK_AWAY != 0 { b"Walk Away" } else { b" " };
            let mut rows: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
            for x in &f {
                match &x.sig.0 {
                    b"TRDT" => rows.push(Default::default()),
                    b"NAM1" => {
                        if let Some(r) = rows.last_mut() {
                            r.0 = text(set, ip, ir.sig(), x, strings);
                        }
                    }
                    b"NAM2" => {
                        if let Some(r) = rows.last_mut() {
                            r.1 = zstr(&x.data).to_vec();
                        }
                    }
                    _ => {}
                }
            }
            for (n, (t, note)) in rows.into_iter().enumerate() {
                let n = n.to_string();
                let (t, note) = (blank(clean(&t)), clean(&note));
                let cols = [&form(i)[..], &quest_name, &branch, &topic, &subtype, n.as_bytes(), &t, &note, walk];
                line(&mut out, &cols);
            }
        }
    }
    Ok(out)
}

/// Topics in order of first appearance (tables go from the last to the first) and the responses of each in the CK's
/// order.
pub fn topic_order(set: &PluginSet) -> (Vec<GlobalId>, BTreeMap<GlobalId, Vec<GlobalId>>) {
    // Topics in order of first appearance, responses by topic; a repeated appearance (override) does not change the
    // place.
    let mut topics: Vec<GlobalId> = Vec::new();
    let mut infos: BTreeMap<GlobalId, Vec<GlobalId>> = BTreeMap::new();
    let mut home: BTreeMap<GlobalId, GlobalId> = BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    for (p, l) in set.plugins.iter().enumerate() {
        l.plugin.visit(|groups, r| {
            let g = set.to_global(p, r.form_id());
            match &r.sig().0 {
                b"DIAL" if seen.insert(g) => topics.push(g),
                b"INFO" => {
                    let t = groups.last().filter(|x| x.group_type == GroupType::TopicChildren);
                    // An override may move a response to another topic.
                    if let Some(t) = t.map(|t| set.to_global(p, t.label_form_id())) {
                        let old = home.insert(g, t);
                        let prev = r.fields().ok().and_then(|f| find(&f, b"PNAM").map(|x| u32_at(&x.data, 0)));
                        place(&mut infos, g, t, old, prev.map(|x| (x != 0).then(|| set.to_global(p, FormId(x)))));
                    }
                }
                _ => {}
            }
        });
    }
    (topics, infos)
}

/// Put a response into a topic as CK loading does: after PNAM; if there is none (0, or the response is not loaded yet),
/// first; a response without a PNAM subrecord goes last. An override is repositioned by the same rule.
fn place(
    infos: &mut BTreeMap<GlobalId, Vec<GlobalId>>,
    g: GlobalId,
    topic: GlobalId,
    old: Option<GlobalId>,
    prev: Option<Option<GlobalId>>,
) {
    let moved = old != Some(topic);
    if moved && let Some(v) = old.and_then(|o| infos.get_mut(&o)) {
        v.retain(|x| *x != g);
    }
    let v = infos.entry(topic).or_default();
    match prev {
        None if moved => v.push(g),
        None => {}
        Some(p) => {
            v.retain(|x| *x != g);
            let at = v.iter().position(|x| Some(*x) == p).map_or(0, |i| i + 1);
            v.insert(at, g);
        }
    }
}

/// Quest journal entries: in file order, stages as in the record.
pub fn quests(set: &PluginSet, strings: StringLookup, quest: impl Fn(GlobalId) -> bool) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (p, l) in set.plugins.iter().enumerate() {
        let Some(top) = l.plugin.top_group(Sig(*b"QUST")) else { continue };
        for e in &top.entries {
            let openck_esp::Entry::Record(r) = e else { continue };
            let g = set.to_global(p, r.form_id());
            if !seen.insert(g) || !quest(g) {
                continue;
            }
            let Some((q, r)) = set.winner(g) else { continue };
            let f = r.fields()?;
            let name = edid(set, Some(g))?;
            let mut rows: Vec<(u16, usize, Vec<u8>)> = Vec::new();
            let (mut stage, mut entry) = (0, 0);
            for x in &f {
                match &x.sig.0 {
                    b"INDX" => {
                        stage = u32_at(&[&x.data[..], &[0; 4]].concat(), 0) as u16;
                        entry = 0;
                    }
                    b"QSDT" => {
                        rows.push((stage, entry, Vec::new()));
                        entry += 1;
                    }
                    b"CNAM" => {
                        if let Some(r) = rows.last_mut() {
                            r.2 = clean(&text(set, q, Sig(*b"QUST"), x, strings));
                        }
                    }
                    b"QOBJ" | b"ALST" | b"ALLS" => break,
                    _ => {}
                }
            }
            for (s, n, t) in rows {
                line(&mut out, &[&form(g), &name, s.to_string().as_bytes(), n.to_string().as_bytes(), &t]);
            }
        }
    }
    Ok(out)
}
