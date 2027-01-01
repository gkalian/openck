use bytes::Bytes;
use openck_esp::{CellPlace, Field, FormId, Plugin, Record, RecordFlags, RecordHeader, RefGroup, Sig};
use openck_history::History;
use openck_plugins::{GlobalId, LoadEntry, PluginSet, Slot};

use crate::forms::replace::{Filter, Op, What, preview, replace};
use crate::forms::*;

fn f(sig: &[u8; 4], d: &[u8]) -> Field {
    Field::new(Sig(*sig), d.to_vec())
}

fn id(sig: &[u8; 4], v: u32) -> Field {
    f(sig, &v.to_le_bytes())
}

fn rec(sig: &[u8; 4], id: u32, fields: Vec<Field>) -> Record {
    Record::new(RecordHeader::new(Sig(*sig), FormId(id)), fields)
}

fn plugin(masters: &[&str], flags: u32, records: Vec<Record>) -> Plugin {
    let mut hedr = 1.71f32.to_le_bytes().to_vec();
    hedr.extend([0; 4]);
    hedr.extend(0x900u32.to_le_bytes());
    let mut h = vec![f(b"HEDR", &hedr)];
    for m in masters {
        h.push(f(b"MAST", &[m.as_bytes(), &[0]].concat()));
        h.push(f(b"DATA", &[0; 8]));
    }
    let mut t = rec(b"TES4", 0, h);
    t.header.flags = RecordFlags(flags);
    let mut b = Vec::new();
    t.write(&mut b);
    let mut p = Plugin::parse(Bytes::from(b)).unwrap();
    for r in records {
        p.insert_record(r).unwrap();
    }
    p
}

fn entry(name: &str, slot: u8, masters: &[&str], master: bool) -> LoadEntry {
    LoadEntry {
        name: name.into(),
        master,
        light: false,
        slot: Slot::Full(slot),
        masters: masters.iter().map(|s| s.to_string()).collect(),
    }
}

/// M.esm (master) and A.esp (plugin 1) with records.
fn set(master: Vec<Record>, own: Vec<Record>) -> (PluginSet, Plugin, Names) {
    let m = plugin(&[], RecordFlags::ESM, master);
    let a = plugin(&["M.esm"], 0, own);
    let s = PluginSet::from_plugins(vec![
        (entry("M.esm", 0, &[], true), m),
        (entry("A.esp", 1, &["M.esm"], false), a.clone()),
    ])
    .unwrap();
    let n = Names::build(&s, 1);
    (s, a, n)
}

fn edid(s: &str) -> Field {
    f(b"EDID", &[s.as_bytes(), &[0]].concat())
}

#[test]
fn edids() {
    for ok in ["A", "a_1", "Sword01"] {
        check_edid(ok).unwrap();
    }
    for bad in ["", "1a", "a b", "имя", "a-b"] {
        assert!(check_edid(bad).is_err(), "{bad}");
    }
    let (_, mut p, n) = set(
        vec![rec(b"MISC", 0x800, vec![edid("Gold")])],
        vec![
            rec(b"MISC", 0x0100_0800, vec![edid("Mine")]),
            rec(b"MISC", 0x0100_0801, vec![edid("MineDUPLICATE001")]),
        ],
    );
    assert_eq!(unique_edid(&n, &p, "New"), "New");
    assert_eq!(unique_edid(&n, &p, "gold"), "goldDUPLICATE001");
    assert_eq!(unique_edid(&n, &p, "MineDUPLICATE001"), "MineDUPLICATE002");
    // The CK rule: a number at the end continues, the word DUPLICATE is not added a second time.
    assert_eq!(unique_edid(&n, &p, "Mine"), "MineDUPLICATE002");
    assert_eq!(unique_edid(&n, &p, "Gold05"), "Gold05");
    let (_, p2, n2) = set(
        vec![rec(b"MISC", 0x800, vec![edid("Sword05")]), rec(b"MISC", 0x801, vec![edid("DupX")])],
        vec![rec(b"MISC", 0x0100_0800, vec![edid("Sword06")]), rec(b"MISC", 0x0100_0801, vec![edid("Blade1000")])],
    );
    assert_eq!(unique_edid(&n2, &p2, "Sword05"), "SwordDUPLICATE006");
    assert_eq!(unique_edid(&n2, &p2, "Blade1000"), "BladeDUPLICATE1001");
    assert_eq!(unique_edid(&n2, &p2, "dupx"), "dupxDUPLICATE001");
    let mut h = History::new();
    let before = p.to_bytes();
    let x = FormId(0x0100_0800);
    assert!(set_edid(&n, &mut p, &mut h, x, "Gold").is_err());
    assert!(set_edid(&n, &mut p, &mut h, x, "minEduplicate001").is_err());
    set_edid(&n, &mut p, &mut h, x, "MINE").unwrap();
    assert_eq!(edid_of(p.find_record(x).unwrap()), "MINE");
    h.undo(&mut p);
    assert_eq!(p.to_bytes(), before);
}

#[test]
fn create_and_places() {
    let (_, mut p, n) = set(vec![], vec![]);
    let before = p.to_bytes();
    let mut h = History::new();
    let make = |p: &mut Plugin, h: &mut History, sig: &[u8; 4], name: &str, place| create(&n, p, h, Sig(*sig), name, place);
    let a = make(&mut p, &mut h, b"WEAP", "Sword", Place::Top).unwrap();
    assert_eq!(a, FormId(0x0100_0900));
    assert!(make(&mut p, &mut h, b"WEAP", "sword", Place::Top).is_err());
    assert!(make(&mut p, &mut h, b"CELL", "Cell", Place::Top).is_err());
    let cell = make(&mut p, &mut h, b"CELL", "Cell", Place::Cell(CellPlace::Interior)).unwrap();
    let r = make(&mut p, &mut h, b"REFR", "", Place::Ref(cell, RefGroup::Temporary)).unwrap();
    let q = make(&mut p, &mut h, b"QUST", "Quest", Place::Top).unwrap();
    let t = make(&mut p, &mut h, b"DIAL", "Topic", Place::Top).unwrap();
    let i = make(&mut p, &mut h, b"INFO", "", Place::Topic(t, None)).unwrap();
    assert_eq!([r.0, q.0, t.0, i.0], [0x0100_0902, 0x0100_0903, 0x0100_0904, 0x0100_0905]);
    assert_eq!(p.hedr().unwrap().next_object_id, 0x906);
    // A failure leaves no trace.
    let mid = p.to_bytes();
    let nowhere = Place::Topic(FormId(0x0100_0FFF), None);
    assert!(make(&mut p, &mut h, b"INFO", "", nowhere).is_err());
    assert_eq!(p.to_bytes(), mid);
    while h.undo(&mut p).is_some() {}
    assert_eq!(p.to_bytes(), before);
}

#[test]
fn delete_clears_lists() {
    let d = 0x0100_0800u32;
    let lvlo = |x: u32| f(b"LVLO", &[&[1, 0, 0, 0][..], &x.to_le_bytes(), &[1, 0, 0, 0]].concat());
    let keys = [(d + 1).to_le_bytes(), 0x801u32.to_le_bytes()].concat();
    let (s, mut p, _) = set(
        vec![rec(b"MISC", 0x800, vec![edid("Gold")])],
        vec![
            rec(b"MISC", d, vec![edid("Dead")]),
            rec(b"KYWD", d + 1, vec![edid("Key")]),
            rec(b"LVLI", d + 2, vec![edid("L"), f(b"LLCT", &[2]), lvlo(d), f(b"COED", &[0; 12]), lvlo(0x800)]),
            rec(b"FLST", d + 3, vec![edid("F"), id(b"LNAM", d), id(b"LNAM", d + 1)]),
            rec(b"ARMO", d + 4, vec![edid("A"), id(b"KSIZ", 2), f(b"KWDA", &keys)]),
            rec(b"MISC", 0x800, vec![edid("Gold")]),
        ],
    );
    let before = p.to_bytes();
    let mut h = History::new();
    let r = delete(&s, 1, &mut p, &mut h, FormId(d), true).unwrap();
    assert_eq!(r.users, [FormId(d + 2), FormId(d + 3)]);
    assert_eq!((r.cleared.len(), r.reverted), (2, false));
    let get = |p: &Plugin, i| p.find_record(FormId(i)).unwrap().fields().unwrap();
    assert_eq!(get(&p, d + 2), [edid("L"), f(b"LLCT", &[1]), lvlo(0x800)]);
    assert_eq!(get(&p, d + 3), [edid("F"), id(b"LNAM", d + 1)]);
    delete(&s, 1, &mut p, &mut h, FormId(d + 1), true).unwrap();
    assert_eq!(get(&p, d + 4)[1], id(b"KSIZ", 1));
    // Override: only the edit is removed.
    let r = delete(&s, 1, &mut p, &mut h, FormId(0x800), true).unwrap();
    assert!(r.reverted && r.users.is_empty());
    assert_eq!(get(&p, d + 2).len(), 3);
    while h.undo(&mut p).is_some() {}
    assert_eq!(p.to_bytes(), before);
}

#[test]
fn delete_view_file() {
    let d = 0x0100_0800u32;
    let (s, mut p, _) = set(
        vec![rec(b"DLVW", 0x800, vec![edid("Old")])],
        vec![rec(b"DLVW", d, vec![edid("New")]), rec(b"DLVW", 0x800, vec![edid("Old")])],
    );
    let mut h = History::new();
    let r = delete(&s, 1, &mut p, &mut h, FormId(d), true).unwrap();
    assert_eq!(r.data_files, [r"DialogueViews\01000800.xml"]);
    // Override: the master's view file is not touched (the CK deletes it too).
    let r = delete(&s, 1, &mut p, &mut h, FormId(0x800), true).unwrap();
    assert!(r.data_files.is_empty());
}

#[test]
fn masters_and_ids() {
    let m = plugin(&[], RecordFlags::ESM, vec![]);
    let a = plugin(
        &["M.esm"],
        0,
        vec![
            rec(b"KYWD", 0x0100_0800, vec![edid("K")]),
            rec(b"FLST", 0x0100_0801, vec![id(b"LNAM", 0x0100_0800), id(b"LNAM", 0x0000_0123)]),
        ],
    );
    let s = PluginSet::from_plugins(vec![
        (entry("M.esm", 0, &[], true), m.clone()),
        (entry("N.esm", 1, &[], true), m),
        (entry("A.esp", 2, &["M.esm"], false), a.clone()),
    ])
    .unwrap();
    let mut p = a;
    let before = p.to_bytes();
    let mut h = History::new();
    assert!(add_master(&s, 2, &mut p, &mut h, "A.esp").is_err());
    assert!(add_master(&s, 2, &mut p, &mut h, "X.esm").is_err());
    add_master(&s, 2, &mut p, &mut h, "n.esm").unwrap();
    assert_eq!(p.masters(), ["M.esm", "n.esm"]);
    let l = p.find_record(FormId(0x0200_0801)).unwrap().fields().unwrap();
    assert_eq!(l, [id(b"LNAM", 0x0200_0800), id(b"LNAM", 0x123)]);
    assert_eq!(remove_unused_masters(&mut p, &mut h).unwrap(), ["n.esm"]);
    assert_eq!(p.to_bytes(), before);
    // Form number.
    let (old, new) = (FormId(0x0100_0800), FormId(0x0100_0ABC));
    assert!(set_form_id(&s, 2, &mut p, &mut h, old, FormId(0x0100_0801)).is_err());
    assert!(set_form_id(&s, 2, &mut p, &mut h, old, FormId(0x0000_0ABC)).is_err());
    assert!(set_form_id(&s, 2, &mut p, &mut h, old, new).unwrap().is_empty());
    let l = p.find_record(FormId(0x0100_0801)).unwrap().fields().unwrap();
    assert_eq!(l[0], id(b"LNAM", new.0));
    while h.undo(&mut p).is_some() {}
    assert_eq!(p.to_bytes(), before);
}

#[test]
fn search_and_replace() {
    let p0 = plugin(
        &["M.esm"],
        0,
        vec![
            rec(b"KYWD", 0x0100_0800, vec![edid("K")]),
            rec(b"FLST", 0x0100_0801, vec![edid("List"), id(b"LNAM", 0x0100_0800)]),
            rec(
                b"MISC",
                0x0100_0802,
                vec![
                    edid("Iron"),
                    f(b"FULL", "Железо и железяка\0".as_bytes()),
                    f(b"MODL", "iron\\iron.nif\0".as_bytes()),
                    f(b"DATA", &[&10u32.to_le_bytes()[..], &1.5f32.to_le_bytes()].concat()),
                ],
            ),
        ],
    );
    let mut p = p0.clone();
    let mut h = History::new();
    let all = Filter::default();
    let form = What::Form {
        from: FormId(0x0100_0800),
        to: FormId(0x123),
    };
    assert_eq!(preview(&p, &form, &all, None).unwrap().hits.len(), 1);
    let r = replace(&mut p, &mut h, &form, &all, None).unwrap();
    assert_eq!((r.hits.len(), r.hits[0].sub, r.hits[0].form), (1, Sig(*b"LNAM"), FormId(0x0100_0801)));
    let text = |from: &str, to: &str, word, paths| What::Text {
        from: from.into(),
        to: to.into(),
        match_case: false,
        whole_word: word,
        paths,
    };
    let full = |p: &Plugin, i: usize| {
        let f = p.find_record(FormId(0x0100_0802)).unwrap().fields().unwrap();
        String::from_utf8(f[i].data.strip_suffix(b"\0").unwrap().to_vec()).unwrap()
    };
    replace(&mut p, &mut h, &text("железо", "Сталь", true, false), &all, None).unwrap();
    assert_eq!(full(&p, 1), "Сталь и железяка");
    let r = replace(&mut p, &mut h, &text("iron", "steel", false, false), &all, None).unwrap();
    assert!(r.hits.is_empty());
    replace(&mut p, &mut h, &text("iron", "steel", false, true), &all, None).unwrap();
    assert_eq!(full(&p, 2), "steel\\steel.nif");
    let num = |op| What::Number {
        field: "value".into(),
        op,
    };
    let iron = Filter {
        edid: "iro".into(),
        ..all.clone()
    };
    let r = replace(&mut p, &mut h, &num(Op::Mul(2.5)), &iron, None).unwrap();
    assert_eq!((r.hits[0].old.as_str(), r.hits[0].new.as_str()), ("10", "25"));
    let r = replace(&mut p, &mut h, &num(Op::Set(1e30)), &all, None).unwrap();
    assert_eq!((r.hits.len(), r.skipped.len()), (0, 1));
    let weap = Filter {
        types: vec![Sig(*b"WEAP")],
        ..all
    };
    assert!(replace(&mut p, &mut h, &num(Op::Add(1.0)), &weap, None).unwrap().hits.is_empty());
    while h.undo(&mut p).is_some() {}
    assert_eq!(p.to_bytes(), p0.to_bytes());
}

#[test]
fn upgrade_crdt() {
    let mut d = 7u16.to_le_bytes().to_vec();
    d.extend([9, 9]);
    d.extend(1.5f32.to_le_bytes());
    d.extend([1, 9, 9, 9]);
    d.extend(0x1234u32.to_le_bytes());
    let mut r = rec(b"WEAP", 0x800, vec![edid("W"), f(b"CRDT", &d)]);
    r.header.form_version = 43;
    let u = upgrade::upgrade(&mut r, false).unwrap().unwrap();
    assert_eq!((u.from, u.changed.len(), r.header.form_version), (43, 1, 44));
    let mut want = 7u16.to_le_bytes().to_vec();
    want.extend([0, 0]);
    want.extend(1.5f32.to_le_bytes());
    want.extend([1, 0, 0, 0, 0, 0, 0, 0]);
    want.extend(0x1234u32.to_le_bytes());
    want.extend([0; 4]);
    assert_eq!(r.fields().unwrap()[1].data[..], want[..]);
    assert!(upgrade::upgrade(&mut r, false).unwrap().is_none());
}

#[test]
fn duplicate_self_reference() {
    let d = 0x0100_0800u32;
    let (s, mut p, names) = set(vec![], vec![rec(b"FLST", d, vec![edid("L"), id(b"LNAM", d), id(b"LNAM", 0x123)])]);
    let before = p.to_bytes();
    let mut h = History::new();
    let n = duplicate(&names, &s, 1, &mut p, &mut h, GlobalId(d), None).unwrap();
    let r = p.find_record(n).unwrap().fields().unwrap();
    assert_eq!(r, [edid("LDUPLICATE001"), id(b"LNAM", n.0), id(b"LNAM", 0x123)]);
    h.undo(&mut p);
    assert_eq!(p.to_bytes(), before);
}

/// As the CK does (sample 2026-12-04): the copy's OBND is zeroed, the original's stays.
#[test]
fn duplicate_zeroes_bounds() {
    let d = 0x0100_0800u32;
    let bounds = f(b"OBND", &[0xF8, 0xFF, 0xF8, 0xFF, 1, 0, 8, 0, 8, 0, 27, 0]);
    let (s, mut p, names) = set(vec![], vec![rec(b"ALCH", d, vec![edid("Wine"), bounds.clone()])]);
    let mut h = History::new();
    let n = duplicate(&names, &s, 1, &mut p, &mut h, GlobalId(d), None).unwrap();
    assert_eq!(p.find_record(n).unwrap().fields().unwrap(), [edid("WineDUPLICATE001"), f(b"OBND", &[0; 12])]);
    assert_eq!(p.find_record(FormId(d)).unwrap().fields().unwrap()[1], bounds);
}

/// The tails are what the CK writes (taken from Bethesda overrides), not zeros.
#[test]
fn upgrade_tails() {
    let one = 1f32.to_le_bytes();
    for (sig, sub, len, want) in [
        (b"WATR", b"DNAM", 228, one.to_vec()),
        (b"WTHR", b"DALC", 24, [[0; 4], one].concat()),
        (b"MATO", b"DATA", 48, vec![0; 4]),
        (b"MATO", b"DATA", 28, [&one[..], &[0; 20]].concat()),
        (b"LGTM", b"DATA", 72, [&[0; 4][..], &one, &[0; 12]].concat()),
        (b"FACT", b"CRVA", 16, vec![0; 4]),
        (b"IMGS", b"DNAM", 12, vec![0, 0, 0, 0x40]),
    ] {
        let mut r = rec(sig, 0x0100_0800, vec![f(sub, &vec![7; len])]);
        r.header.form_version = 30;
        upgrade::upgrade(&mut r, false).unwrap().unwrap();
        let d = r.fields().unwrap()[0].data.to_vec();
        assert!(d[..len].iter().all(|b| *b == 7));
        assert_eq!(d[len..], want, "{}", r.sig());
    }
    let mut r = rec(b"FACT", 0x0100_0800, vec![f(b"CRVA", &[0; 12])]);
    r.header.form_version = 30;
    let before = r.clone();
    assert!(upgrade::upgrade(&mut r, false).is_err());
    assert_eq!(r, before);
}

/// New forms from the CK code: every subrecord parses by schema as is.
#[test]
fn ck_new_forms_decode() {
    for localized in [false, true] {
        for d in openck_defs::RECORDS {
            if crate::forms::ck_new::fields(&d.sig).is_none() {
                continue;
            }
            let r = default_record(Sig(d.sig), FormId(0x800), "Name", localized).unwrap();
            let v = openck_model::decode(&r, localized).unwrap().unwrap();
            assert_eq!(v.items.len(), r.fields().unwrap().len(), "{}", r.sig());
            for i in &v.items {
                match i {
                    openck_model::Item::Sub { .. } => {}
                    openck_model::Item::Raw { field, reason, .. } => {
                        assert_eq!(*reason, openck_model::RawReason::NoFormLookup, "{} {}", r.sig(), field.sig)
                    }
                    openck_model::Item::Unknown(f) => panic!("{} {}: нет в схеме", r.sig(), f.sig),
                }
            }
        }
    }
    let w = default_record(Sig(*b"WEAP"), FormId(0x800), "W", false).unwrap();
    let f = w.fields().unwrap();
    let dnam = find_field(&f, b"DNAM").unwrap();
    assert_eq!(f32::from_le_bytes(dnam.data[0x1C..0x20].try_into().unwrap()), 500.0);
    assert_eq!(i32::from_le_bytes(dnam.data[0x4C..0x50].try_into().unwrap()), -1);
    assert_eq!(find_field(&f, b"DESC").unwrap().data.as_ref(), &[0]);
    assert!(find_field(&f, b"ETYP").is_none(), "без Skyrim.esm в мастерах");
    let mgef = default_record(Sig(*b"MGEF"), FormId(0x800), "M", false).unwrap();
    assert_eq!(find_field(&mgef.fields().unwrap(), b"DATA").unwrap().data.len(), 152);
}

/// ETYP of a new form is a default object from Skyrim.esm in the plugin's numbering (here Skyrim.esm is master 1).
#[test]
fn ck_new_default_object() {
    let u = plugin(&[], RecordFlags::ESM, vec![]);
    let race = |id, e: &str| rec(b"RACE", id, vec![f(b"EDID", &[e.as_bytes(), &[0]].concat())]);
    let sk = plugin(&[], RecordFlags::ESM, vec![race(0x19, "DefaultRace"), race(0xE7713, "AlduinRace")]);
    let a = plugin(&["Update.esm", "Skyrim.esm"], 0, vec![]);
    let s = PluginSet::from_plugins(vec![
        (entry("Update.esm", 0, &[], true), u),
        (entry("Skyrim.esm", 1, &[], true), sk),
        (entry("A.esp", 2, &["Update.esm", "Skyrim.esm"], false), a.clone()),
    ])
    .unwrap();
    let names = Names::build(&s, 2);
    let mut p = a;
    let mut h = History::new();
    let id = create(&names, &mut p, &mut h, Sig(*b"SPEL"), "NewSpell", Place::Top).unwrap();
    let f = p.find_record(id).unwrap().fields().unwrap();
    assert_eq!(find_field(&f, b"ETYP").unwrap().data.as_ref(), &0x0101_3F44u32.to_le_bytes());
    // The race of new armor is the first by editor ID, including from the plugin itself.
    let rnam = |p: &mut Plugin, h: &mut History, e| {
        let id = create(&names, p, h, Sig(*b"ARMO"), e, Place::Top).unwrap();
        let f = p.find_record(id).unwrap().fields().unwrap();
        u32::from_le_bytes(find_field(&f, b"RNAM").unwrap().data[..4].try_into().unwrap())
    };
    assert_eq!(rnam(&mut p, &mut h, "Armor1"), 0x010E_7713);
    let own = create(&names, &mut p, &mut h, Sig(*b"RACE"), "aaRace", Place::Top).unwrap();
    assert_eq!(rnam(&mut p, &mut h, "Armor2"), own.0);
}

/// A new CSTY copies the default combat style (DOBJ `CSTY`) over the class defaults: what the master's subrecord
/// lacks keeps the default (Skyrim.esm 0x3D has a 28-byte CSME and a 20-byte CSFL).
#[test]
fn ck_new_csty_copies_default() {
    let dobj = rec(b"DOBJ", 0x31, vec![f(b"DNAM", &[b"PTEM".as_slice(), &[0; 4], b"CSTY", &0x3Du32.to_le_bytes()].concat())]);
    let csme: Vec<u8> = (0..7).flat_map(|_| 0.4f32.to_le_bytes()).collect();
    let csty = rec(b"CSTY", 0x3D, vec![edid("DefaultCombatstyle"), f(b"CSME", &csme), f(b"DATA", &[0; 4])]);
    let sk = plugin(&[], RecordFlags::ESM, vec![dobj, csty]);
    let a = plugin(&["Skyrim.esm"], 0, vec![]);
    let s = PluginSet::from_plugins(vec![
        (entry("Skyrim.esm", 0, &[], true), sk),
        (entry("A.esp", 1, &["Skyrim.esm"], false), a.clone()),
    ])
    .unwrap();
    let names = Names::build(&s, 1);
    let mut p = a;
    let mut h = History::new();
    let id = create(&names, &mut p, &mut h, Sig(*b"CSTY"), "NewStyle", Place::Top).unwrap();
    let fl = p.find_record(id).unwrap().fields().unwrap();
    let floats = |sig| -> Vec<f32> {
        find_field(&fl, sig).unwrap().data.chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
    };
    assert_eq!(floats(b"CSME"), [0.4, 0.4, 0.4, 0.4, 0.4, 0.4, 0.4, 0.1]);
    assert_eq!(floats(b"CSLR"), [0.2]);
    assert_eq!(find_field(&fl, b"DATA").unwrap().data.as_ref(), &[0; 4]);
    // Without a master: the class defaults.
    let r = default_record(Sig(*b"CSTY"), FormId(0x800), "S", false).unwrap();
    assert_eq!(find_field(&r.fields().unwrap(), b"DATA").unwrap().data.as_ref(), &[1, 0, 0, 0]);
}

/// Sizes of the larger new-form subrecords match what the CK writes now (Bethesda masters of SSE).
#[test]
fn ck_new_sizes() {
    for (sig, sub, len) in [
        (b"WATR", b"DNAM", 232),
        (b"WATR", b"DATA", 2),
        (b"EFSH", b"DATA", 400),
        (b"IMAD", b"DNAM", 244),
        (b"PROJ", b"DATA", 92),
        (b"EXPL", b"DATA", 52),
        (b"HAZD", b"DATA", 40),
        (b"LGTM", b"DATA", 92),
        (b"MATO", b"DATA", 52),
        (b"WTHR", b"NAM0", 272),
        (b"WTHR", b"JNAM", 512),
        (b"REVB", b"DATA", 14),
    ] {
        let r = default_record(Sig(*sig), FormId(0x800), "N", false).unwrap();
        assert_eq!(find_field(&r.fields().unwrap(), sub).unwrap().data.len(), len, "{} {}", r.sig(), Sig(*sub));
    }
    let r = default_record(Sig(*b"IMAD"), FormId(0x800), "N", false).unwrap();
    assert_eq!(r.fields().unwrap().iter().filter(|f| f.sig.0[1..] == *b"IAD").count(), 42);
    let r = default_record(Sig(*b"EFSH"), FormId(0x800), "N", false).unwrap();
    let d = find_field(&r.fields().unwrap(), b"DATA").unwrap().data.to_vec();
    assert_eq!(d[..16], [0, 0, 0, 0, 5, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0]);
}

/// RACE and GMST from the CK code (2026-12-08).
#[test]
fn ck_new_race_gmst() {
    let r = default_record(Sig(*b"RACE"), FormId(0x800), "N", false).unwrap();
    let f = r.fields().unwrap();
    let d = &find_field(&f, b"DATA").unwrap().data;
    assert_eq!(d.len(), 164);
    let at = |o: usize| f32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    assert_eq!((at(0x24), at(0x34), at(0x64), at(0x78), at(0x8C), at(0x9C)), (50.0, 1.0, 64.0, 5.0, -50.0, -300.0));
    assert_eq!(f.iter().filter(|f| f.sig.0 == *b"NAME").count(), 32);
    let mtnm: Vec<&[u8]> = f.iter().filter(|f| f.sig.0 == *b"MTNM").map(|f| &f.data[..]).collect();
    assert_eq!(mtnm, [b"WALK", b"RUN1", b"SNEK", b"BLDO", b"SWIM"]);
    // The schema reads every subrecord as a value.
    let v = openck_model::decode(&r, false).unwrap().unwrap();
    assert!(v.items.iter().all(|i| matches!(i, openck_model::Item::Sub { .. })), "{:?}", v.items);

    let data = |edid: &str, loc: bool| {
        let r = default_record(Sig(*b"GMST"), FormId(0x800), edid, loc).unwrap();
        find_field(&r.fields().unwrap(), b"DATA").map(|f| f.data.to_vec())
    };
    assert_eq!(data("fFoo", false), Some(vec![0; 4]));
    assert_eq!(data("bFoo", false), Some(vec![0; 4]));
    assert_eq!(data("sFoo", false), Some(vec![0]));
    assert_eq!(data("sFoo", true), Some(vec![0; 4]));
    assert_eq!(data("uFoo", false), None);
}

/// Response PNAM follows the order in the topic, TIFC is their count; undo is byte-exact.
#[test]
fn info_chain() {
    let (_, mut p, n) = set(vec![], vec![]);
    let before = p.to_bytes();
    let mut h = History::new();
    let t = create(&n, &mut p, &mut h, Sig(*b"DIAL"), "Topic", Place::Top).unwrap();
    let a = create(&n, &mut p, &mut h, Sig(*b"INFO"), "", Place::Topic(t, None)).unwrap();
    let b = create(&n, &mut p, &mut h, Sig(*b"INFO"), "", Place::Topic(t, None)).unwrap();
    let c = create(&n, &mut p, &mut h, Sig(*b"INFO"), "", Place::Topic(t, Some(a))).unwrap();
    let pnam = |p: &Plugin, id: FormId| {
        let f = p.find_record(id).unwrap().fields().unwrap();
        u32::from_le_bytes(find_field(&f, b"PNAM").unwrap().data[..4].try_into().unwrap())
    };
    assert_eq!([pnam(&p, a), pnam(&p, c), pnam(&p, b)], [0, a.0, c.0]);
    let f = p.find_record(t).unwrap().fields().unwrap();
    assert_eq!(find_field(&f, b"TIFC").unwrap().data.as_ref(), &3u32.to_le_bytes());
    while h.undo(&mut p).is_some() {}
    assert_eq!(p.to_bytes(), before);
}

/// New forms against a CK sample (`2026-12-04-new-forms`: New, editor ID, OK). Skipped without the file.
/// Only byte 3 of the quest DNAM differs, since the CK does not set it.
#[test]
fn ck_new_matches_sample() {
    let Some(dir) = openck_testdata::ck_sample("2026-12-04-new-forms") else { return };
    let Ok(ck) = Plugin::open(dir.join("OpenSK_Test.esp")) else { return };
    let mut n = 0;
    ck.visit(|_, r| {
        let mut want = r.fields().unwrap();
        let edid = edid_of(r);
        let around = crate::forms::create::Around {
            skyrim: Some(0),
            alpha_race: Some(FormId(0x000E_7713)),  // AlduinRace is the first by editor ID in Skyrim.esm
            first_race: Some(FormId(0x0010_9C7C)),  // FoxRace and EncClassDremoraMelee come first in their groups
            first_class: Some(FormId(0x0001_7008)),
            number: 0,
            csty: None,
        };
        let ours = crate::forms::create::new_record(r.sig(), r.form_id(), &edid, false, &around).unwrap();
        let mut got = ours.fields().unwrap();
        if r.sig().0 == *b"QUST" {
            for f in want.iter_mut().chain(got.iter_mut()).filter(|f| f.sig.0 == *b"DNAM") {
                let mut d = f.data.to_vec();
                d[3] = 0;
                f.data = d.into();
            }
        }
        let show = |f: &[Field]| f.iter().map(|f| format!("{} {:02X?}", f.sig, &f.data[..])).collect::<Vec<_>>();
        assert_eq!(show(&got), show(&want), "{} {edid}", r.sig());
        assert_eq!(ours.header.flags, r.header.flags, "{} {edid}", r.sig());
        n += 1;
    });
    assert_eq!(n, 19);
}

/// The same for more types (`2026-12-31-edits`): made in the CK with New, editor ID, OK. CSTY takes its data from
/// Skyrim.esm: `new_csty_from_skyrim`.
#[test]
fn ck_new_matches_sample_of_december() {
    let Some(dir) = openck_testdata::ck_sample("2026-12-31-edits") else { return };
    let Ok(ck) = Plugin::open(dir.join("saved.esp")) else { return };
    let (mut n, mut wrong) = (0, Vec::new());
    ck.visit(|_, r| {
        let edid = edid_of(r);
        if r.form_id().0 >> 24 != 1 || r.sig().0 == *b"CSTY" {
            return;
        }
        let around = crate::forms::create::Around {
            skyrim: Some(0),
            alpha_race: Some(FormId(0x000E_7713)),
            first_race: Some(FormId(0x0010_9C7C)),
            first_class: Some(FormId(0x0001_7008)),
            number: 0,
            csty: None,
        };
        let show = |f: &[Field]| f.iter().map(|f| format!("{} {:02X?}", f.sig, &f.data[..])).collect::<Vec<_>>();
        let want = show(&r.fields().unwrap());
        let got = match crate::forms::create::new_record(r.sig(), r.form_id(), &edid, false, &around) {
            Ok(x) => show(&x.fields().unwrap()),
            Err(e) => vec![e.to_string()],
        };
        n += 1;
        for w in want.iter().filter(|w| !got.contains(w)) {
            wrong.push(format!("{} CK   {w}", r.sig()));
        }
        for g in got.iter().filter(|g| !want.contains(g)) {
            wrong.push(format!("{} ours {g}", r.sig()));
        }
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(n, 7);
}
