//! Form operations on Dwarfsphere with masters: the result is correct, undo is byte-exact.

use std::collections::{BTreeMap, HashSet};

use openck_data::{DataFs, PluginStrings};
use openck_esp::{Field, FormId, Plugin, RecordFlags, Sig};
use openck_edit::forms::replace::{Filter, Op, What, preview, replace};
use openck_edit::forms::*;
use openck_history::History;
use openck_model::RawReason;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_world::World;

fn load(name: &str) -> Option<(PluginSet, DataFs, usize)> {
    let data = openck_testdata::data_dir()?;
    if !data.join(name).is_file() {
        return None;
    }
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let all = LoadOrder::build(&data, &[(name.into(), true)], &parse_ccc(&ccc)).unwrap();
    let order = all.with_masters_of(name).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let p = set.position(name).unwrap();
    Some((set, fs, p))
}

/// Plugin references that lead nowhere (into own forms).
fn broken(p: &Plugin, own: u32) -> usize {
    let ids: HashSet<u32> = p.records().iter().map(|r| r.form_id().0).collect();
    let localized = p.flags().has(RecordFlags::LOCALIZED);
    p.records()
        .iter()
        .filter_map(|r| openck_model::decode(r, localized).unwrap())
        .flat_map(|v| v.form_refs())
        .filter(|x| x.id >> 24 == own && !ids.contains(&x.id))
        .count()
}

/// A new record of each type parses fully by schema.
#[test]
fn every_type_has_default() {
    let mut empty = Vec::new();
    for localized in [false, true] {
        for d in openck_defs::RECORDS {
            let r = default_record(Sig(d.sig), FormId(0x800), "Name", localized).unwrap();
            let v = openck_model::decode(&r, localized).unwrap().unwrap();
            for i in &v.items {
                if let openck_model::Item::Raw { field, reason, .. } = i {
                    assert_eq!(*reason, RawReason::NoFormLookup, "{} {}", r.sig(), field.sig);
                }
            }
            if r.fields().unwrap().len() < 2 && !localized {
                empty.push(r.sig().to_string());
            }
        }
    }
    eprintln!("типов {}, без обязательных подзаписей {}: {empty:?}", openck_defs::RECORDS.len(), empty.len());
}

#[test]
fn operations_undo_to_bytes() {
    let Some((set, fs, p)) = load("Dwarfsphere.esp") else { return };
    let tables: Vec<PluginStrings> = set
        .plugins
        .iter()
        .map(|l| PluginStrings::load(&fs, &l.entry.name, "english").unwrap())
        .collect();
    let look = |q: usize, r: Sig, f: Sig, id: u32| tables[q].lookup(r.0, f.0, id).map(<[u8]>::to_vec);
    let world = World::build(&set).unwrap();
    let orig = set.plugins[p].plugin.clone();
    let before = orig.to_bytes();
    let own = set.plugins[p].masters.len() as u32;
    let mut plugin = orig.clone();
    let names = Names::build(&set, p);
    let mut h = History::new();
    h.limit = 1_000_000;
    let base_broken = broken(&plugin, own);

    let t = std::time::Instant::now();
    // Duplicates: every 40th form.
    let ids: Vec<(Sig, FormId)> = plugin.records().iter().map(|r| (r.sig(), r.form_id())).collect();
    let (mut dup, mut refused): (usize, BTreeMap<String, usize>) = Default::default();
    for (sig, id) in ids.iter().filter(|x| u32::from(x.1.master_index()) == own).step_by(40) {
        match duplicate(&names, &set, p, &mut plugin, &mut h, set.to_global(p, *id), None) {
            Ok(n) => {
                dup += 1;
                let (a, b) = (orig.find_record(*id).unwrap(), plugin.find_record(n).unwrap());
                assert_eq!(a.fields().unwrap().len(), b.fields().unwrap().len(), "{sig} {id}");
            }
            Err(e) => *refused.entry(format!("{sig}: {e}")).or_default() += 1,
        }
    }
    assert_eq!(broken(&plugin, own), base_broken, "дубли добавили битые ссылки");
    while h.undo(&mut plugin).is_some() {}
    assert!(plugin.to_bytes() == before);

    eprintln!("дубли: {:?} на штуку", t.elapsed() / dup.max(1) as u32);
    // Topics with responses.
    let topics: Vec<FormId> = ids.iter().filter(|x| x.0.0 == *b"DIAL").map(|x| x.1).step_by(60).collect();
    let mut infos = 0;
    for t in &topics {
        infos += duplicate_topic(&names, &mut plugin, &mut h, *t).unwrap().1.len();
    }
    assert_eq!(broken(&plugin, own), base_broken);
    while h.undo(&mut plugin).is_some() {}
    assert!(plugin.to_bytes() == before);

    // Overrides of master forms of different types, including responses and references.
    let sky = &set.plugins[0].plugin;
    let mut per: BTreeMap<Sig, usize> = BTreeMap::new();
    let (mut over, mut fail): (usize, BTreeMap<String, usize>) = Default::default();
    for r in sky.records() {
        let n = per.entry(r.sig()).or_default();
        *n += 1;
        let many = matches!(&r.sig().0, b"REFR" | b"INFO" | b"CELL" | b"ACHR" | b"LAND" | b"NAVM");
        if *n % if many { 40_000 } else { 400 } != 1 {
            continue;
        }
        let g = set.to_global(0, r.form_id());
        match override_form(&set, &world, p, &mut plugin, &mut h, g, Some(&look), None) {
            Ok(s) => {
                assert!(s.is_empty());
                over += 1;
                assert!(plugin.find_record(set.to_local(p, g).unwrap()).is_some());
            }
            Err(e) => *fail.entry(format!("{}: {e}", r.sig())).or_default() += 1,
        }
    }
    while h.undo(&mut plugin).is_some() {}
    assert!(plugin.to_bytes() == before);

    // Deleting with reference cleanup: no new broken references.
    let (mut del, mut users) = (0, 0);
    for (sig, id) in ids.iter().filter(|x| u32::from(x.1.master_index()) == own).step_by(97) {
        if plugin.find_record(*id).is_none() {
            continue;
        }
        let r = delete(&set, p, &mut plugin, &mut h, *id, true).unwrap_or_else(|e| panic!("{sig} {id}: {e}"));
        del += 1;
        users += r.cleared.len();
    }
    let after = broken(&plugin, own);
    while h.undo(&mut plugin).is_some() {}
    assert!(plugin.to_bytes() == before);
    assert!(after <= base_broken, "было битых {base_broken}, стало {after}");

    // Masters and numbers.
    let first = ids.iter().find(|x| u32::from(x.1.master_index()) == own && x.0.0 == *b"NPC_").unwrap().1;
    let free = FormId(own << 24 | 0x00F0_F0F0);
    set_form_id(&set, p, &mut plugin, &mut h, first, free).unwrap();
    assert!(plugin.find_record(first).is_none() && plugin.find_record(free).is_some());
    assert_eq!(broken(&plugin, own), base_broken);
    h.undo(&mut plugin);
    h.undo(&mut plugin);
    assert!(plugin.to_bytes() == before);
    let unused = remove_unused_masters(&mut plugin, &mut h).unwrap();
    while h.undo(&mut plugin).is_some() {}
    assert!(plugin.to_bytes() == before);

    // Search and replace.
    let what = What::Text {
        from: "the".into(),
        to: "THE".into(),
        match_case: true,
        whole_word: true,
        paths: false,
    };
    let want = preview(&plugin, &what, &Filter::default(), None).unwrap().hits.len();
    let got = replace(&mut plugin, &mut h, &what, &Filter::default(), None).unwrap().hits.len();
    assert_eq!(want, got);
    let left = preview(&plugin, &what, &Filter::default(), None).unwrap().hits.len();
    assert_eq!(left, 0);
    let num = What::Number {
        field: "Weight".into(),
        op: Op::Mul(0.5),
    };
    let w = replace(&mut plugin, &mut h, &num, &Filter::default(), None).unwrap();
    let gold = What::Form {
        from: FormId(0xF),
        to: FormId(0x1_D4EC),
    };
    let g = replace(&mut plugin, &mut h, &gold, &Filter::default(), Some(Sig(*b"MISC"))).unwrap();
    while h.undo(&mut plugin).is_some() {}
    assert!(plugin.to_bytes() == before);

    eprintln!("дублей {dup}, отказов {refused:?}");
    eprintln!("тем {} с {infos} репликами", topics.len());
    eprintln!("override {over}, отказов {fail:?}");
    eprintln!("удалено {del}, ссылок убрано у {users} форм; лишние мастера {unused:?}");
    eprintln!("замены: текст {want}, вес {}, золото {} (пропущено {})", w.hits.len(), g.hits.len(), g.skipped.len());
    assert!(dup > 900 && over > 100 && del > 400);
}

/// A localized plugin: override texts get new string numbers.
#[test]
fn override_into_localized() {
    let Some((set, fs, p)) = load("Dawnguard.esm") else { return };
    let tables: Vec<PluginStrings> = set
        .plugins
        .iter()
        .map(|l| PluginStrings::load(&fs, &l.entry.name, "english").unwrap())
        .collect();
    let look = |q: usize, r: Sig, f: Sig, id: u32| tables[q].lookup(r.0, f.0, id).map(<[u8]>::to_vec);
    let world = World::build(&set).unwrap();
    let mut plugin = set.plugins[p].plugin.clone();
    let mut h = History::new();
    let mut n = 0;
    for sig in [b"BOOK", b"WEAP", b"QUST", b"GMST"] {
        let top = set.plugins[0].plugin.top_group(Sig(*sig)).unwrap();
        for e in top.entries.iter().step_by(50) {
            let openck_esp::Entry::Record(r) = e else { continue };
            let g = set.to_global(0, r.form_id());
            let local = set.to_local(p, g).unwrap();
            if plugin.find_record(local).is_some() {
                continue;
            }
            let new = override_form(&set, &world, p, &mut plugin, &mut h, g, Some(&look), Some(&tables[p])).unwrap();
            let copy = plugin.find_record(local).unwrap().fields().unwrap();
            for s in &new {
                n += 1;
                assert!(tables[p].get(s.kind, s.id).is_none(), "номер {} занят", s.id);
                assert!(copy.iter().any(|f| f.data[..] == s.id.to_le_bytes()));
                assert!(!s.text.is_empty());
            }
        }
    }
    eprintln!("новых строк {n}");
    assert!(n > 50);
}

/// All old-version records of Skyrim.esm: either converted to version 44 with the same references, or an honest
/// refusal.
#[test]
fn upgrade_old_records() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let p = Plugin::open(data.join("Skyrim.esm")).unwrap();
    let mut st: BTreeMap<String, usize> = BTreeMap::new();
    let mut why: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let (mut ok, mut no) = (0, 0);
    for r in p.records() {
        if r.header.form_version >= 44 {
            continue;
        }
        let mut n = r.clone();
        match upgrade::upgrade(&mut n, true) {
            Ok(Some(u)) => {
                ok += 1;
                assert_eq!(n.header.form_version, 44);
                for s in &u.changed {
                    *st.entry(format!("{} {s} дополнена", r.sig())).or_default() += 1;
                }
                for s in &u.removed {
                    *st.entry(format!("{s} убрана")).or_default() += 1;
                }
            }
            Ok(None) => unreachable!(),
            Err(e) => {
                no += 1;
                let e = e.to_string();
                let key = format!("{}: {}", r.sig(), e.split(": ").nth(1).unwrap_or(&e));
                let x = why.entry(key).or_insert((0, e));
                x.0 += 1;
            }
        }
    }
    eprintln!("переведено {ok}, отказов {no}");
    st.iter().for_each(|(k, n)| eprintln!("  {n:7} {k}"));
    why.iter().for_each(|(k, (n, e))| eprintln!("  отказ {n:6} {k} — {e}"));
    assert!(no * 1000 < ok, "отказов слишком много");
}

/// Records of versions 14–40 against the same ones resaved by the CK (`2027-01-01-edits/old-*.esp`): whatever we
/// lengthen comes out as in the CK.
#[test]
fn upgrade_as_the_ck() {
    let Some(dir) = openck_testdata::ck_sample("2027-01-01-edits") else { return };
    let ck = Plugin::open(dir.join("old-after.esp")).unwrap();
    let (mut same, mut no) = (BTreeMap::<String, usize>::new(), Vec::new());
    for r in Plugin::open(dir.join("old-before.esp")).unwrap().records() {
        let mut n = r.clone();
        let u = match upgrade::upgrade(&mut n, false) {
            Ok(u) => u.unwrap(),
            Err(e) => {
                no.push(e.to_string());
                continue;
            }
        };
        let theirs = ck.find_record(r.form_id()).unwrap().fields().unwrap();
        for s in &u.changed {
            let of = |f: &[Field]| f.iter().filter(|f| f.sig == *s).map(|f| f.data.to_vec()).collect::<Vec<_>>();
            assert_eq!(of(&n.fields().unwrap()), of(&theirs), "{} {} {s}", r.sig(), r.form_id());
            *same.entry(format!("{} {s}", r.sig())).or_default() += 1;
        }
    }
    eprintln!("как у CK: {same:?}; отказов {}: {no:#?}", no.len());
    assert!(same["FACT CRVA"] > 5 && same["STAT DNAM"] > 10);
}

/// A new CSTY takes Skyrim.esm's DefaultCombatstyle (0x3D): its 28-byte CSME and 20-byte CSFL get the class tails.
#[test]
fn new_csty_from_skyrim() {
    let Some((set, _, p)) = load("Dwarfsphere.esp") else { return };
    let names = Names::build(&set, p);
    let mut plugin = set.plugins[p].plugin.clone();
    let mut h = History::new();
    let id = create(&names, &mut plugin, &mut h, Sig(*b"CSTY"), "OpenCKNewStyle", Place::Top).unwrap();
    let f = plugin.find_record(id).unwrap().fields().unwrap();
    let floats = |sig: &[u8; 4]| -> Vec<f32> {
        let d = &f.iter().find(|x| x.sig.0 == *sig).unwrap().data;
        d.chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
    };
    assert_eq!(floats(b"CSGD")[0], f32::from_le_bytes([0x8F, 0xC2, 0x75, 0x3E]));
    assert_eq!(floats(b"CSME")[7], 0.1);
    assert_eq!(floats(b"CSFL")[5..], [0.5, 0.5, 0.75]);
    // What the CK itself wrote for a new one.
    let Some(dir) = openck_testdata::ck_sample("2026-12-31-edits") else { return };
    let ck = Plugin::open(dir.join("saved.esp")).unwrap();
    let mut seen = false;
    ck.visit(|_, r| {
        if r.sig().0 == *b"CSTY" {
            seen = true;
            let show = |f: &[Field]| f.iter().filter(|f| f.sig.0 != *b"EDID").map(|f| format!("{} {:02X?}", f.sig, &f.data[..])).collect::<Vec<_>>();
            assert_eq!(show(&f), show(&r.fields().unwrap()));
        }
    });
    assert!(seen);
}

/// Every kind of form the CK made by «New», an editor id and «OK» against ours.
#[test]
fn new_forms_match_the_ck() {
    let (Some((set, _, p)), Some(dir)) = (load("Dwarfsphere.esp"), openck_testdata::ck_sample("2026-12-31-view")) else { return };
    let names = Names::build(&set, p);
    let (mut kinds, mut off) = (0, Vec::new());
    // The second file: the kinds made in the list of their own window, and a body part data with a model.
    let mut check = |r: &openck_esp::Record| {
        let f = r.fields().unwrap();
        let made = |f: &&Field| f.sig.0 == *b"EDID" && f.data.starts_with(b"OCKN");
        if !f.iter().any(|f| made(&f)) {
            return;
        }
        kinds += 1;
        let mut plugin = set.plugins[p].plugin.clone();
        let id = match create(&names, &mut plugin, &mut History::new(), r.sig(), "OpenCKNewForm", Place::Top) {
            Ok(id) => id,
            Err(e) => return off.push(format!("{}: {e}", r.sig())),
        };
        let show = |f: &[Field]| f.iter().filter(|f| f.sig.0 != *b"EDID").map(|f| format!("{} {:02X?}", f.sig, &f.data[..])).collect::<Vec<_>>();
        let (ours, theirs) = (show(&plugin.find_record(id).unwrap().fields().unwrap()), show(&f));
        if ours != theirs {
            off.push(format!("{}\n  ours {}\n  CK   {}", r.sig(), ours.iter().filter(|x| !theirs.contains(x)).cloned().collect::<Vec<_>>().join("; "),
                theirs.iter().filter(|x| !ours.contains(x)).cloned().collect::<Vec<_>>().join("; ")));
        }
    };
    for file in ["new-forms.esp", "new-forms2.esp"] {
        Plugin::open(dir.join(file)).unwrap().visit(|_, r| check(r));
    }
    // The windows of SOUN, LTEX, FSTP and SNDR take the first form of a list, ours leave it empty; a new MOVT of the CK
    // stands still. The BPTD was given a model. The numbers of ADDN and COLL are the next in Skyrim.esm there, and in more masters here.
    let known = ["SOUN", "LTEX", "FSTP", "SNDR", "MOVT", "ADDN", "COLL", "BPTD"];
    let news: Vec<_> = off.iter().filter(|x| !known.contains(&&x[..4])).collect();
    assert!(kinds > 60 && news.is_empty(), "{kinds}: {news:#?}");
}
