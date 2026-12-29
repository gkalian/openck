//! Comparing two plugins record by record: what distinguishes our output from CK+CKPE output
//! (docs/ck/ck-overview.md#что-ck-делает-при-сохранении).
//!
//! Records are matched by FormID, and the FormID is read through master names, so a different master
//! order in the two files gives no false differences. For a pair of records the following are compared: the header
//! (flags, form version, VC fields optionally), the place in the group tree, the body. A body that matches after
//! decompression counts as identical (it is noted separately if only the compressed bytes differ). Otherwise both
//! records
//! are parsed by the `openck-model` schema, and the difference is shown by field: `[DATA] Value: 10 → 12`.
//! Also: the order of records within groups and the order of top groups.
//!
//! The main thing for the "resave in the CK" experiment is [`Report::patterns`]: which changes, and for how many
//! records of each type (for example, "NPC_: form version 43 → 44 — 1200 records").

mod lcs;
mod leaves;
mod report;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use openck_esp::{Body, GroupHeader, GroupType, Plugin, Record, RecordFlags, Sig};

pub use leaves::{Forms, Leaf, SubText, Val, text};
use leaves::{editor_id, flag_changes, record_subs};
use openck_lang::{pick, tr};
pub use report::Render;

/// What to compare.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Compare the version control fields in record headers (vc_stamp, the save date,
    /// vc_info). The CK writes the date there, so by default they are not compared.
    pub vc: bool,
    /// Only records of these types (empty means all). TES4 is always compared.
    pub types: Vec<Sig>,
}

/// One difference in a record.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Line {
    /// The record header or bookkeeping (flags, form version, compression, place in the tree).
    Header(String),
    /// A field value changed.
    Changed {
        sig: Sig,
        key: String,
        a: Val,
        b: Val,
    },
    /// The field or subrecord exists only in A.
    Removed { sig: Sig, key: String, val: Val },
    /// The field or subrecord exists only in B.
    Added { sig: Sig, key: String, val: Val },
    /// The same subrecord, but in a different place.
    Moved { sig: Sig, key: String },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    OnlyA,
    OnlyB,
    Changed,
}

/// A differing record.
#[derive(Clone, Debug)]
pub struct RecordDiff {
    pub sig: Sig,
    /// FormID through the master name (`Skyrim.esm:012E46`, own is `*:000800`).
    pub id: String,
    pub editor_id: Option<String>,
    pub kind: Kind,
    pub lines: Vec<Line>,
}

/// Counters by record type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub a: usize,
    pub b: usize,
    pub same: usize,
    pub changed: usize,
    pub only_a: usize,
    pub only_b: usize,
}

/// The order of records in a group differs.
#[derive(Clone, Debug)]
pub struct OrderDiff {
    pub place: String,
    /// Index of the first mismatching position (among the group's common records) and the records at it in A and B.
    pub at: usize,
    pub a: String,
    pub b: String,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// The files are identical byte for byte.
    pub identical: bool,
    /// Differences in TES4.
    pub header: Vec<Line>,
    /// Differing records: first in A's order, then those only in B.
    pub records: Vec<RecordDiff>,
    pub stats: BTreeMap<Sig, Stats>,
    /// Kind of change → number of records (the key is "type: what changed", array indices removed).
    pub patterns: BTreeMap<String, usize>,
    /// The order of top groups, if it differs.
    pub top_order: Option<(Vec<Sig>, Vec<Sig>)>,
    pub order: Vec<OrderDiff>,
    /// Duplicate FormIDs within files A and B (only the first record is compared).
    pub duplicates: (usize, usize),
}

impl Report {
    pub fn is_same(&self) -> bool {
        self.header.is_empty()
            && self.records.is_empty()
            && self.top_order.is_none()
            && self.order.is_empty()
    }
}

/// A plugin prepared for comparison.
struct Side<'a> {
    masters: Vec<String>,
    localized: bool,
    /// Records in file order: key, record, place.
    recs: Vec<(String, &'a Record, u32)>,
    by_key: HashMap<String, usize>,
    places: Vec<String>,
    duplicates: usize,
    /// The type of an own record by local FormID: for the model's callbacks (COED).
    own: HashMap<u32, [u8; 4]>,
}

impl<'a> Side<'a> {
    fn new(plugin: &'a Plugin) -> Self {
        let masters = plugin.masters();
        let forms = Forms { masters: &masters };
        let mut place_ids: HashMap<String, u32> = HashMap::new();
        let mut places = Vec::new();
        let mut recs = Vec::new();
        let mut by_key = HashMap::new();
        let mut own = HashMap::new();
        let mut duplicates = 0;
        plugin.visit(|groups, r| {
            let p = place(groups, &forms);
            let pid = *place_ids.entry(p.clone()).or_insert_with(|| {
                places.push(p);
                places.len() as u32 - 1
            });
            let key = forms.show(r.form_id().0);
            own.insert(r.form_id().0, r.sig().0);
            if by_key.contains_key(&key) {
                duplicates += 1;
            } else {
                by_key.insert(key.clone(), recs.len());
                recs.push((key, r, pid));
            }
        });
        Side {
            localized: plugin.flags().has(RecordFlags::LOCALIZED),
            masters,
            recs,
            by_key,
            places,
            duplicates,
            own,
        }
    }

    fn subs(&self, r: &Record) -> Vec<SubText> {
        let own = &self.own;
        let lookup = move |id: u32| own.get(&id).copied();
        record_subs(
            r,
            self.localized,
            Some(&lookup),
            &Forms {
                masters: &self.masters,
            },
        )
    }
}

/// Compare plugin A (usually our output or the source) with B (usually saved by the CK).
pub fn diff(a: &Plugin, b: &Plugin, opts: &Options) -> Report {
    let sa = Side::new(a);
    let sb = Side::new(b);
    let wanted = |s: Sig| opts.types.is_empty() || opts.types.contains(&s);
    let mut rep = Report {
        identical: a.to_bytes() == b.to_bytes(),
        duplicates: (sa.duplicates, sb.duplicates),
        ..Default::default()
    };

    rep.header = compare(&sa, &sb, &a.header, &b.header, None, opts);
    note_patterns(&mut rep.patterns, Sig::TES4, &rep.header);

    for (key, ra, pa) in &sa.recs {
        let sig = ra.sig();
        if !wanted(sig) {
            continue;
        }
        let st = rep.stats.entry(sig).or_default();
        st.a += 1;
        let Some(&j) = sb.by_key.get(key) else {
            st.only_a += 1;
            rep.records.push(RecordDiff {
                sig,
                id: key.clone(),
                editor_id: editor_id(ra),
                kind: Kind::OnlyA,
                lines: vec![Line::Header(tr!("place: {}", "место: {}", sa.places[*pa as usize]))],
            });
            *rep.patterns
                .entry(tr!("{sig}: only in A", "{sig}: только в A"))
                .or_default() += 1;
            continue;
        };
        let (_, rb, pb) = &sb.recs[j];
        let places = (&sa.places[*pa as usize], &sb.places[*pb as usize]);
        let lines = compare(&sa, &sb, ra, rb, Some(places), opts);
        if lines.is_empty() {
            st.same += 1;
        } else {
            st.changed += 1;
            note_patterns(
                &mut rep.patterns,
                if rb.sig() == sig { sig } else { rb.sig() },
                &lines,
            );
            rep.records.push(RecordDiff {
                sig,
                id: key.clone(),
                editor_id: editor_id(ra).or_else(|| editor_id(rb)),
                kind: Kind::Changed,
                lines,
            });
        }
    }
    for (key, rb, pb) in &sb.recs {
        let sig = rb.sig();
        if !wanted(sig) {
            continue;
        }
        let st = rep.stats.entry(sig).or_default();
        st.b += 1;
        if !sa.by_key.contains_key(key) {
            st.only_b += 1;
            rep.records.push(RecordDiff {
                sig,
                id: key.clone(),
                editor_id: editor_id(rb),
                kind: Kind::OnlyB,
                lines: vec![Line::Header(tr!("place: {}", "место: {}", sb.places[*pb as usize]))],
            });
            *rep.patterns
                .entry(tr!("{sig}: only in B", "{sig}: только в B"))
                .or_default() += 1;
        }
    }

    let tops = |p: &Plugin| -> Vec<Sig> {
        p.entries
            .iter()
            .filter_map(|e| match e {
                openck_esp::Entry::Group(g) if g.header.group_type == GroupType::Top => {
                    Some(g.header.label_sig())
                }
                _ => None,
            })
            .collect()
    };
    let (ta, tb) = (tops(a), tops(b));
    if ta != tb {
        rep.top_order = Some((ta, tb));
    }
    rep.order = order_diffs(&sa, &sb, &wanted);
    rep
}

/// Differences of a pair of records; empty means identical.
fn compare(
    sa: &Side,
    sb: &Side,
    a: &Record,
    b: &Record,
    places: Option<(&String, &String)>,
    opts: &Options,
) -> Vec<Line> {
    let mut out = Vec::new();
    let (ha, hb) = (&a.header, &b.header);
    if ha.sig != hb.sig {
        out.push(Line::Header(tr!("type {} → {}", "тип {} → {}", ha.sig, hb.sig)));
        return out;
    }
    let def = openck_model::defs::record(ha.sig.0);
    let flags = flag_changes(def, ha.flags, hb.flags);
    if !flags.is_empty() {
        out.push(Line::Header(tr!("flags {}", "флаги {}", flags.join(" "))));
    }
    if ha.form_version != hb.form_version {
        out.push(Line::Header(format!(
            "form version {} → {}",
            ha.form_version, hb.form_version
        )));
    }
    if ha.unknown != hb.unknown {
        out.push(Line::Header(format!(
            "unknown {} → {}",
            ha.unknown, hb.unknown
        )));
    }
    if opts.vc && (ha.vc_stamp, ha.vc_info) != (hb.vc_stamp, hb.vc_info) {
        out.push(Line::Header(format!(
            "VC {:04X}/{:04X} → {:04X}/{:04X}",
            ha.vc_stamp, ha.vc_info, hb.vc_stamp, hb.vc_info
        )));
    }
    if let Some((pa, pb)) = places
        && pa != pb
    {
        out.push(Line::Header(tr!("place: {pa} → {pb}", "место: {pa} → {pb}")));
    }
    if let (Body::Raw(x), Body::Raw(y)) = (a.body(), b.body())
        && x == y
    {
        return out;
    }
    match (a.decompressed(), b.decompressed()) {
        (Ok(x), Ok(y)) if x == y => {
            if a.is_compressed() && b.is_compressed() && disk_body(a) != disk_body(b) {
                out.push(Line::Header(
                    pick("compression: other bytes with the same contents",
                        "сжатие: другие байты при том же содержимом").into(),
                ));
            }
            return out;
        }
        (Ok(_), Ok(_)) => {}
        (x, y) => {
            out.push(Line::Header(tr!(
                "cannot be unpacked: A {}, B {}", "не распаковывается: A {}, B {}",
                x.err().map_or(pick("ok", "ок").into(), |e| e.to_string()),
                y.err().map_or(pick("ok", "ок").into(), |e| e.to_string())
            )));
            return out;
        }
    }
    let (xa, xb) = (sa.subs(a), sb.subs(b));
    fields_diff(&xa, &xb, &mut out);
    out
}

/// The record body as on disk (for one given by subrecords, compressed the way we will write it).
fn disk_body(r: &Record) -> Vec<u8> {
    let mut v = Vec::with_capacity(r.encoded_len());
    r.write(&mut v);
    v.split_off(openck_esp::HEADER_LEN)
}

/// Subrecord differences: first by whole subrecords, then within pairs of the same type by field.
fn fields_diff(xa: &[SubText], xb: &[SubText], out: &mut Vec<Line>) {
    let ops = lcs::script(xa, xb);
    // Runs of consecutive deletions/insertions.
    let mut hunks: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    let mut open = false;
    for op in &ops {
        match *op {
            lcs::Op::Same(..) => open = false,
            lcs::Op::Del(i) | lcs::Op::Ins(i) => {
                if !open {
                    hunks.push(Default::default());
                    open = true;
                }
                let h = hunks.last_mut().unwrap();
                if matches!(op, lcs::Op::Del(_)) {
                    h.0.push(i)
                } else {
                    h.1.push(i)
                }
            }
        }
    }
    // A subrecord that left one place and appeared exactly the same in another is a move.
    let mut moved_b = vec![false; xb.len()];
    let mut inserted = vec![false; xb.len()];
    for h in &hunks {
        for &j in &h.1 {
            inserted[j] = true;
        }
    }
    for h in &mut hunks {
        h.0.retain(|&i| {
            let twin = (0..xb.len()).find(|&j| inserted[j] && !moved_b[j] && xb[j] == xa[i]);
            match twin {
                Some(j) => {
                    moved_b[j] = true;
                    out.push(Line::Moved {
                        sig: xa[i].sig,
                        key: xa[i]
                            .leaves
                            .first()
                            .map(|l| l.key.clone())
                            .unwrap_or_default(),
                    });
                    false
                }
                None => true,
            }
        });
    }
    for h in &mut hunks {
        h.1.retain(|&j| !moved_b[j]);
    }
    for (dels, ins) in hunks {
        let mut used = vec![false; ins.len()];
        for &i in &dels {
            let pair = ins
                .iter()
                .enumerate()
                .position(|(n, &j)| !used[n] && xb[j].sig == xa[i].sig);
            match pair {
                Some(n) => {
                    used[n] = true;
                    leaves_diff(&xa[i], &xb[ins[n]], out);
                }
                None => {
                    for l in &xa[i].leaves {
                        out.push(Line::Removed {
                            sig: xa[i].sig,
                            key: l.key.clone(),
                            val: l.val.clone(),
                        });
                    }
                }
            }
        }
        for (n, &j) in ins.iter().enumerate() {
            if !used[n] {
                for l in &xb[j].leaves {
                    out.push(Line::Added {
                        sig: xb[j].sig,
                        key: l.key.clone(),
                        val: l.val.clone(),
                    });
                }
            }
        }
    }
}

fn leaves_diff(a: &SubText, b: &SubText, out: &mut Vec<Line>) {
    let sig = a.sig;
    if a.leaves == b.leaves {
        out.push(Line::Moved {
            sig,
            key: a.leaves.first().map(|l| l.key.clone()).unwrap_or_default(),
        });
        return;
    }
    let ops = lcs::script(&a.leaves, &b.leaves);
    let mut k = 0;
    while k < ops.len() {
        if matches!(ops[k], lcs::Op::Same(..)) {
            k += 1;
            continue;
        }
        let (mut dels, mut ins) = (Vec::new(), Vec::new());
        while k < ops.len() {
            match ops[k] {
                lcs::Op::Del(i) => dels.push(&a.leaves[i]),
                lcs::Op::Ins(j) => ins.push(&b.leaves[j]),
                lcs::Op::Same(..) => break,
            }
            k += 1;
        }
        let mut used = vec![false; ins.len()];
        for d in dels {
            match ins
                .iter()
                .enumerate()
                .position(|(n, l)| !used[n] && l.key == d.key)
            {
                Some(n) => {
                    used[n] = true;
                    out.push(Line::Changed {
                        sig,
                        key: d.key.clone(),
                        a: d.val.clone(),
                        b: ins[n].val.clone(),
                    });
                }
                None => out.push(Line::Removed {
                    sig,
                    key: d.key.clone(),
                    val: d.val.clone(),
                }),
            }
        }
        for (n, l) in ins.iter().enumerate() {
            if !used[n] {
                out.push(Line::Added {
                    sig,
                    key: l.key.clone(),
                    val: l.val.clone(),
                });
            }
        }
    }
}

/// Account for the record's kinds of change (each kind once per record).
fn note_patterns(p: &mut BTreeMap<String, usize>, sig: Sig, lines: &[Line]) {
    let mut kinds = BTreeSet::new();
    for l in lines {
        kinds.insert(match l {
            Line::Header(h) if h.starts_with(pick("place:", "место:")) => pick("place in the group tree",
                "место в дереве групп").to_string(),
            Line::Header(h) if h.starts_with("VC ") => pick("VC fields", "поля VC").to_string(),
            Line::Header(h) => h.clone(),
            Line::Changed { sig, key, .. } => tr!("[{sig}] {}: changed",
                "[{sig}] {} — изменено", strip_index(key)),
            Line::Removed { sig, key, .. } => tr!("[{sig}] {}: only in A",
                "[{sig}] {} — только в A", strip_index(key)),
            Line::Added { sig, key, .. } => tr!("[{sig}] {}: only in B",
                "[{sig}] {} — только в B", strip_index(key)),
            Line::Moved { sig, .. } => tr!("[{sig}]: moved", "[{sig}] — переставлена"),
        });
    }
    for k in kinds {
        *p.entry(format!("{sig}: {k}")).or_default() += 1;
    }
}

/// `Items [3] \ Count` → `Items [] \ Count`.
pub fn strip_index(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut chars = key.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '[' {
            let mut digits = String::new();
            while let Some(&d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                digits.push(d);
                chars.next();
            }
            if chars.peek() != Some(&']') {
                out.push_str(&digits);
            }
        }
    }
    out
}

/// The order of common records within each group.
fn order_diffs(sa: &Side, sb: &Side, wanted: &dyn Fn(Sig) -> bool) -> Vec<OrderDiff> {
    let mut seq_a: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut seq_b: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let same_place = |key: &str, pa: u32, from: &Side, other: &Side| -> Option<()> {
        let &j = other.by_key.get(key)?;
        (other.places[other.recs[j].2 as usize] == from.places[pa as usize]).then_some(())
    };
    for (key, r, p) in &sa.recs {
        if wanted(r.sig()) && same_place(key, *p, sa, sb).is_some() {
            seq_a.entry(&sa.places[*p as usize]).or_default().push(key);
        }
    }
    for (key, r, p) in &sb.recs {
        if wanted(r.sig()) && same_place(key, *p, sb, sa).is_some() {
            seq_b.entry(&sb.places[*p as usize]).or_default().push(key);
        }
    }
    let mut out = Vec::new();
    for (place, xa) in &seq_a {
        let Some(xb) = seq_b.get(place) else { continue };
        if let Some(at) = xa.iter().zip(xb).position(|(x, y)| x != y) {
            out.push(OrderDiff {
                place: place.to_string(),
                at,
                a: xa[at].to_string(),
                b: xb[at].to_string(),
            });
        }
    }
    out
}

/// A record's place in the group tree, for example `CELL / block 0 / sub-block 3 / cell *:000D63 / temporary`.
fn place(groups: &[&GroupHeader], forms: &Forms) -> String {
    let parts: Vec<String> = groups
        .iter()
        .map(|g| {
            let n = i32::from_le_bytes(g.label);
            let id = || forms.show(g.label_form_id().0);
            let (x, y) = g.label_grid();
            match g.group_type {
                GroupType::Top => g.label_sig().to_string(),
                GroupType::WorldChildren => tr!("world {}", "мир {}", id()),
                GroupType::InteriorBlock => tr!("block {n}", "блок {n}"),
                GroupType::InteriorSubBlock => tr!("sub-block {n}", "подблок {n}"),
                GroupType::ExteriorBlock => tr!("block {x},{y}", "блок {x},{y}"),
                GroupType::ExteriorSubBlock => tr!("sub-block {x},{y}", "подблок {x},{y}"),
                GroupType::CellChildren => tr!("cell {}", "ячейка {}", id()),
                GroupType::TopicChildren => tr!("topic {}", "тема {}", id()),
                GroupType::CellPersistent => "persistent".into(),
                GroupType::CellTemporary => "temporary".into(),
                GroupType::CellVisibleDistant => "visible distant".into(),
                GroupType::Unknown(t) => tr!("group {t} {:08X}", "группа {t} {:08X}", n as u32),
            }
        })
        .collect();
    parts.join(" / ")
}

#[cfg(test)]
mod tests;
