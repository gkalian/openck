use openck_esp::{Entry, Field, Plugin, Record, RecordHeader};
use openck_plugins::{LoadEntry, Slot};

use super::*;

fn hedr(next: u32) -> Field {
    let mut d = Vec::new();
    d.extend_from_slice(&Hedr::VERSION_171.to_le_bytes());
    d.extend_from_slice(&0u32.to_le_bytes());
    d.extend_from_slice(&next.to_le_bytes());
    Field::new(Sig(*b"HEDR"), d)
}

fn tes4(masters: &[&str], next: u32, flags: u32) -> Record {
    let mut fields = vec![hedr(next)];
    for m in masters {
        let mut name = m.as_bytes().to_vec();
        name.push(0);
        fields.push(Field::new(Sig(*b"MAST"), name));
        fields.push(Field::new(Sig(*b"DATA"), vec![0; 8]));
    }
    let mut h = RecordHeader::new(Sig::TES4, FormId(0));
    h.flags.0 = flags;
    Record::new(h, fields)
}

fn rec(sig: &[u8; 4], id: u32, fields: Vec<Field>) -> Record {
    Record::new(RecordHeader::new(Sig(*sig), FormId(id)), fields)
}

fn edid(s: &str) -> Field {
    let mut d = s.as_bytes().to_vec();
    d.push(0);
    Field::new(EDID, d)
}

fn add(p: &mut Plugin, top: &[u8; 4], r: Record) {
    p.top_group_mut(Sig(*top)).entries.push(Entry::Record(r));
}

fn entry(name: &str, slot: u8, masters: &[&str], light: bool) -> LoadEntry {
    LoadEntry {
        name: name.into(),
        master: name.ends_with(".esm"),
        light,
        slot: Slot::Full(slot),
        masters: masters.iter().map(|s| s.to_string()).collect(),
    }
}

fn master() -> Plugin {
    let mut m = Plugin {
        header: tes4(&[], 0x900, RecordFlags::ESM),
        entries: vec![],
    };
    add(&mut m, b"WEAP", rec(b"WEAP", 0x800, vec![edid("Sword")]));
    let mut gone = rec(b"WEAP", 0x801, vec![]);
    gone.header.flags.set(RecordFlags::DELETED, true);
    add(&mut m, b"WEAP", gone);
    m
}

fn kinds(r: &Report) -> Vec<&'static str> {
    let mut v: Vec<_> = r.issues.iter().map(|i| kind_name(&i.problem)).collect();
    v.sort();
    v
}

#[test]
fn finds_planted_problems() {
    let mut p = Plugin {
        header: tes4(&["M.esm"], 0x800, 0),
        entries: vec![],
    };
    // editor ID taken by a master form (case does not matter)
    add(&mut p, b"KYWD", rec(b"KYWD", 0x0100_0800, vec![edid("SWORD")]));
    // WEAP in a KYWD group
    add(&mut p, b"KYWD", rec(b"WEAP", 0x0100_0801, vec![]));
    // references: missing form, deleted form, nonexistent master, engine form (not an error)
    let lnam = |id: u32| Field::new(Sig(*b"LNAM"), id.to_le_bytes().to_vec());
    add(
        &mut p,
        b"FLST",
        rec(
            b"FLST",
            0x0100_0802,
            vec![lnam(0x0000_0900), lnam(0x0000_0801), lnam(0x0500_0001), lnam(0x14)],
        ),
    );
    // FormID repeats
    add(&mut p, b"FLST", rec(b"FLST", 0x0100_0802, vec![]));
    // master index beyond MAST
    add(&mut p, b"GLOB", rec(b"GLOB", 0x0300_0001, vec![]));

    let set = PluginSet::from_plugins(vec![
        (entry("M.esm", 0, &[], false), master()),
        (entry("P.esp", 1, &["M.esm"], false), p),
    ])
    .unwrap();
    let r = check(
        &set,
        1,
        &Options {
            strings: None,
            editor_ids: true,
        },
    );
    for i in &r.issues {
        eprintln!("{i}");
    }
    assert_eq!(
        kinds(&r),
        [
            "BadMasterIndex",
            "BadMasterRef",
            "BrokenRef",
            "DuplicateEditorId",
            "DuplicateFormId",
            "HeaderStale",
            "MisplacedRecord",
            "NextObjectId",
            "RefToDeleted",
        ]
    );
    assert!(!r.can_save());
    assert_eq!(r.issues[0].severity(), Severity::Error);
    let dup = r
        .issues
        .iter()
        .find(|i| matches!(i.problem, Problem::DuplicateEditorId { .. }))
        .unwrap();
    assert_eq!(dup.to_string(), "KYWD 01000800: editor ID 'SWORD' already belongs to 00000800 (M.esm)");
}

#[test]
fn light_range_and_cells() {
    let mut p = Plugin {
        header: tes4(&["M.esm"], 0x1000, RecordFlags::ESL),
        entries: vec![],
    };
    add(&mut p, b"KYWD", rec(b"KYWD", 0x0100_0FFF, vec![]));
    add(&mut p, b"KYWD", rec(b"KYWD", 0x0100_1000, vec![]));
    add(&mut p, b"CELL", rec(b"CELL", 0x0100_0001, vec![]));
    let set = PluginSet::from_plugins(vec![
        (entry("M.esm", 0, &[], false), master()),
        (
            LoadEntry {
                slot: Slot::Light(0),
                ..entry("P.esl", 0, &["M.esm"], true)
            },
            p,
        ),
    ])
    .unwrap();
    let r = check(&set, 1, &Options::default());
    for i in &r.issues {
        eprintln!("{i}");
    }
    let out: Vec<_> = r
        .issues
        .iter()
        .filter(|i| matches!(i.problem, Problem::LightOutOfRange { .. }))
        .map(|i| i.form.unwrap().0)
        .collect();
    assert_eq!(out, [0x0100_1000]);
    assert!(
        r.issues
            .iter()
            .any(|i| i.problem == Problem::LightNewCell)
    );
}

#[test]
fn placement_rules() {
    let top = |l: &[u8; 4]| GroupHeader::new(*l, openck_esp::GroupType::Top);
    assert!(placed_right(Sig(*b"WEAP"), &top(b"WEAP"), 1));
    assert!(!placed_right(Sig(*b"WEAP"), &top(b"WEAP"), 2));
    assert!(placed_right(Sig(*b"REFR"), &top(b"WRLD"), 5));
    assert!(placed_right(Sig(*b"CELL"), &top(b"CELL"), 3));
    assert!(placed_right(Sig(*b"INFO"), &top(b"DIAL"), 2));
    assert!(!placed_right(Sig(*b"INFO"), &top(b"QUST"), 2));
}

/// Magic items: no effects; aimed with no effect projectile; aimed with a projectile has no findings.
#[test]
fn magic_items() {
    let f = |s: &[u8; 4], d: Vec<u8>| Field::new(Sig(*s), d);
    let mgef = |id, projectile: u32| {
        let mut d = vec![0u8; 152];
        d[0x48..0x4C].copy_from_slice(&projectile.to_le_bytes());
        rec(b"MGEF", id, vec![f(b"DATA", d)])
    };
    let spel = |id, delivery: u32, effect: Option<u32>| {
        let mut spit = vec![0u8; 36];
        spit[0x14..0x18].copy_from_slice(&delivery.to_le_bytes());
        let mut v = vec![f(b"SPIT", spit)];
        if let Some(e) = effect {
            v.push(f(b"EFID", e.to_le_bytes().to_vec()));
        }
        rec(b"SPEL", id, v)
    };
    let mut p = Plugin {
        header: tes4(&[], 0x900, 0),
        entries: vec![],
    };
    add(&mut p, b"MGEF", mgef(0x800, 0));
    add(&mut p, b"MGEF", mgef(0x801, 0x1234));
    add(&mut p, b"SPEL", spel(0x810, 0, None));
    add(&mut p, b"SPEL", spel(0x811, 2, Some(0x800)));
    add(&mut p, b"SPEL", spel(0x812, 2, Some(0x801)));
    add(&mut p, b"SPEL", spel(0x813, 0, Some(0x800)));
    let set = PluginSet::from_plugins(vec![(entry("A.esp", 0, &[], false), p)]).unwrap();
    let r = check(&set, 0, &Options::default());
    let got: Vec<_> = r
        .issues
        .iter()
        .filter(|i| matches!(i.problem, Problem::NoEffects | Problem::AimedWithoutProjectile))
        .map(|i| (i.form.unwrap().0, i.problem.clone()))
        .collect();
    assert_eq!(got, [(0x810, Problem::NoEffects), (0x811, Problem::AimedWithoutProjectile)]);
}
