use openck_esp::{
    Entry, Field, FormId, Group, GroupHeader, GroupType, Plugin, Record, RecordHeader, Sig,
};

use super::*;

fn glob(id: u32, edid: &str, value: f32) -> Record {
    let mut name = edid.as_bytes().to_vec();
    name.push(0);
    Record::new(
        RecordHeader::new(Sig(*b"GLOB"), FormId(id)),
        vec![
            Field::new(Sig(*b"EDID"), name),
            Field::new(Sig(*b"FNAM"), vec![b'f']),
            Field::new(Sig(*b"FLTV"), value.to_le_bytes().to_vec()),
        ],
    )
}

fn plugin(masters: &[&str], recs: Vec<Record>) -> Plugin {
    let mut fields = vec![Field::new(Sig(*b"HEDR"), {
        let mut v = 1.71f32.to_le_bytes().to_vec();
        v.extend_from_slice(&(recs.len() as u32).to_le_bytes());
        v.extend_from_slice(&0x800u32.to_le_bytes());
        v
    })];
    for m in masters {
        let mut n = m.as_bytes().to_vec();
        n.push(0);
        fields.push(Field::new(Sig(*b"MAST"), n));
        fields.push(Field::new(Sig(*b"DATA"), vec![0; 8]));
    }
    let mut g = Group::new(GroupHeader::new(*b"GLOB", GroupType::Top));
    g.entries = recs.into_iter().map(Entry::Record).collect();
    Plugin {
        header: Record::new(RecordHeader::new(Sig::TES4, FormId(0)), fields),
        entries: vec![Entry::Group(g)],
    }
}

#[test]
fn same_plugin_has_no_diffs() {
    let p = plugin(
        &["Skyrim.esm"],
        vec![glob(0x0100_0800, "A", 1.0), glob(0x0000_0010, "B", 2.0)],
    );
    let r = diff(&p, &p.clone(), &Options::default());
    assert!(r.identical && r.is_same());
    assert_eq!(r.stats[&Sig(*b"GLOB")].same, 2);
}

#[test]
fn field_change_is_named_by_schema() {
    let a = plugin(&[], vec![glob(0x800, "A", 1.0)]);
    let b = plugin(&[], vec![glob(0x800, "A", 2.5)]);
    let r = diff(&a, &b, &Options::default());
    assert_eq!(r.records.len(), 1);
    let lines = &r.records[0].lines;
    assert!(
        matches!(&lines[..], [Line::Changed { sig, a: Val::Text(x), b: Val::Text(y), .. }]
            if *sig == Sig(*b"FLTV") && x == "1" && y == "2.5"),
        "{lines:?}"
    );
    assert_eq!(r.records[0].editor_id.as_deref(), Some("A"));
    assert_eq!(r.patterns.len(), 1);
}

#[test]
fn header_presence_and_order() {
    let mut x = glob(0x801, "X", 0.0);
    x.header.form_version = 43;
    let a = plugin(
        &[],
        vec![glob(0x800, "A", 1.0), x.clone(), glob(0x802, "Gone", 0.0)],
    );
    let mut y = x.clone();
    y.header.form_version = 44;
    y.header.vc_stamp = 0x1234;
    let b = plugin(&[], vec![y, glob(0x800, "A", 1.0), glob(0x803, "New", 0.0)]);
    let r = diff(&a, &b, &Options::default());
    let s = r.stats[&Sig(*b"GLOB")];
    assert_eq!((s.same, s.changed, s.only_a, s.only_b), (1, 1, 1, 1));
    assert_eq!(r.patterns["GLOB: form version 43 → 44"], 1);
    assert_eq!(r.order.len(), 1);
    // With --vc, VC is visible too.
    let r = diff(
        &a,
        &b,
        &Options {
            vc: true,
            ..Default::default()
        },
    );
    assert_eq!(r.patterns["GLOB: VC fields"], 1);
}

#[test]
fn master_order_does_not_matter() {
    let a = plugin(
        &["Skyrim.esm", "Update.esm"],
        vec![glob(0x0000_0010, "S", 1.0), glob(0x0100_0020, "U", 1.0)],
    );
    let b = plugin(
        &["Update.esm", "Skyrim.esm"],
        vec![glob(0x0100_0010, "S", 1.0), glob(0x0000_0020, "U", 1.0)],
    );
    let r = diff(&a, &b, &Options::default());
    assert!(r.records.is_empty(), "{:?}", r.records);
    assert!(!r.header.is_empty()); // MAST in TES4 reordered
}

#[test]
fn moved_subrecord() {
    let a = plugin(&[], vec![glob(0x800, "A", 1.0)]);
    let mut r = glob(0x800, "A", 1.0);
    let mut f = r.fields().unwrap();
    f.swap(1, 2);
    r.set_fields(f);
    let b = plugin(&[], vec![r]);
    let rep = diff(&a, &b, &Options::default());
    assert!(
        rep.records[0]
            .lines
            .iter()
            .any(|l| matches!(l, Line::Moved { .. })),
        "{:?}",
        rep.records[0].lines
    );
}

#[test]
fn strip_index_keeps_names() {
    assert_eq!(
        strip_index("Items [3] \\ Count [x]"),
        "Items [] \\ Count [x]"
    );
}
