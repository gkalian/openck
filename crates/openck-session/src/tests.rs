use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use openck_esp::{Entry, Field, FormId, Group, GroupHeader, GroupType, Plugin, Record, RecordFlags, RecordHeader, Sig};
use openck_model::{Item, Value, sub_def};
use openck_plugins::GlobalId;
use openck_world::{CellKind, INITIALLY_DISABLED, Transform};

use super::*;
use crate::open::new_header;

fn zs(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

fn rec(sig: &[u8; 4], id: u32, fields: Vec<(&[u8; 4], Vec<u8>)>) -> Record {
    let f = fields.into_iter().map(|(s, d)| Field::new(Sig(*s), d)).collect();
    Record::new(RecordHeader::new(Sig(*sig), FormId(id)), f)
}

fn keyword(id: u32, edid: &str) -> Record {
    rec(b"KYWD", id, vec![(b"EDID", zs(edid)), (b"CNAM", vec![0; 4])])
}

fn write_plugin(dir: &Path, name: &str, masters: &[&str], records: Vec<Record>) {
    let mut header = new_header();
    let mut fields = header.fields().unwrap();
    for m in masters {
        fields.push(Field::new(Sig(*b"MAST"), zs(m)));
        fields.push(Field::new(Sig(*b"DATA"), vec![0; 8]));
    }
    header.set_fields(fields);
    header.header.flags.set(RecordFlags::ESM, name.ends_with(".esm"));
    let mut p = Plugin {
        header,
        entries: Vec::new(),
    };
    for r in records {
        p.insert_record(r).unwrap();
    }
    std::fs::write(dir.join(name), p.to_bytes()).unwrap();
}

/// A game folder: A.esm (a keyword and a misc item with it), B.esm (a keyword of its own).
fn game(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("openck-session-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("Data");
    std::fs::create_dir_all(&data).unwrap();
    let misc = rec(
        b"MISC",
        0x801,
        vec![
            (b"EDID", zs("Coin")),
            (b"OBND", vec![0; 12]),
            (b"FULL", zs("Gold")),
            (b"KSIZ", 1u32.to_le_bytes().to_vec()),
            (b"KWDA", 0x800u32.to_le_bytes().to_vec()),
            (b"DATA", vec![0; 8]),
        ],
    );
    write_plugin(&data, "A.esm", &[], vec![keyword(0x800, "KwA"), misc]);
    write_plugin(&data, "B.esm", &["A.esm"], vec![keyword(0x0100_0800, "KwB")]);
    root
}

fn item_of(form: &Form, sig: &[u8; 4]) -> usize {
    form.value
        .items
        .iter()
        .position(|it| matches!(it, Item::Sub { path, .. } if sub_def(form.value.def, path).is_some_and(|d| d.sig == *sig)))
        .unwrap()
}

fn set_value(form: &mut Form, sig: &[u8; 4], v: Value) {
    let i = item_of(form, sig);
    let Item::Sub { value, .. } = &mut form.value.items[i] else { unreachable!() };
    *value = v;
}

#[test]
fn edit_with_override_undo_and_save() {
    let root = game("edit");
    let list = available(&root).unwrap();
    assert_eq!(list.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["A.esm", "B.esm"]);
    assert_eq!(list[1].masters, ["A.esm"]);

    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["B.esm".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    assert_eq!(s.set.plugins.len(), 3);
    assert_eq!(s.active_name(), "T.esp");
    assert!(s.is_modified());
    let types = s.types();
    assert!(types.iter().any(|t| t.sig == Sig(*b"KYWD") && t.count == 2 && t.name == "Keyword"));
    let coin = GlobalId(0x0000_0801);
    let kw_b = GlobalId(0x0100_0800);
    let rows = s.rows(Sig(*b"MISC")).to_vec();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].edid.as_str(), rows[0].name.as_str(), rows[0].state), ("Coin", "Gold", RowState::Untouched));

    // The name and the keyword (now B's) in one step: the override and both masters come with it.
    let mut f = s.open_form(coin).unwrap();
    assert!(f.editable);
    set_value(&mut f, b"FULL", Value::Str(b"Coin of the realm".to_vec()));
    set_value(&mut f, b"KWDA", Value::Array(vec![Value::Int(kw_b.0 as i64)]));
    assert!(s.apply(&f).unwrap());
    let t = s.active;
    assert_eq!(s.set.plugins[t].plugin.masters(), ["A.esm", "B.esm"]);
    let row = s.rows(Sig(*b"MISC"))[0].clone();
    assert_eq!((row.name.as_str(), row.state), ("Coin of the realm", RowState::Override));
    let local = s.set.plugins[t].plugin.find_record(FormId(0x801)).unwrap();
    let kwda = local.fields().unwrap().into_iter().find(|f| f.sig == Sig(*b"KWDA")).unwrap();
    assert_eq!(kwda.data.as_ref(), 0x0100_0800u32.to_le_bytes());
    assert_eq!(s.describe(kw_b), "KwB [KYWD 01000800]");
    // Nothing changed: no step.
    let again = s.open_form(coin).unwrap();
    assert!(!s.apply(&again).unwrap());
    assert_eq!(s.history.labels().0, ["Edit Coin"]);

    // Undo returns the form to A alone and the masters list to empty.
    assert_eq!(s.undo().unwrap().as_deref(), Some("Edit Coin"));
    assert_eq!(s.set.chain(coin), [0]);
    assert!(s.set.plugins[t].plugin.masters().is_empty());
    assert_eq!(s.rows(Sig(*b"MISC"))[0].state, RowState::Untouched);
    s.redo().unwrap();
    assert_eq!(s.set.chain(coin), [0, t]);

    // A new form of the plugin.
    let kw = s.create(Sig(*b"KYWD"), "KwT").unwrap();
    assert_eq!(s.row(kw).unwrap().state, RowState::New);
    assert_eq!(s.forms_of(Sig(*b"KYWD")).len(), 3);

    let saved = s.save(false).unwrap();
    assert!(saved.written, "{:?}", saved.report.issues);
    assert!(saved.backup.is_none());
    assert!(!s.is_modified());

    // Reopen the written plugin as the active one.
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec![],
        active: Active::Existing("T.esp".into()),
    })
    .unwrap();
    assert_eq!(s.set.plugins.len(), 3);
    assert_eq!(s.rows(Sig(*b"MISC"))[0].state, RowState::Override);
    assert_eq!(s.rows(Sig(*b"MISC"))[0].name, "Coin of the realm");
    // Deleting the override reverts the form to A's.
    let d = s.delete(coin).unwrap();
    assert!(d.reverted);
    assert_eq!(s.rows(Sig(*b"MISC"))[0].name, "Gold");
    let saved = s.save(false).unwrap();
    assert!(saved.backup.is_some());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn bad_edits_leave_no_trace() {
    let root = game("bad");
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["A.esm".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    let coin = GlobalId(0x801);
    // B.esm is not loaded: a reference to its form is refused, and the override made on the way is undone.
    let mut f = s.open_form(coin).unwrap();
    set_value(&mut f, b"KWDA", Value::Array(vec![Value::Int(0x0100_0800)]));
    // In this set slot 01 is T.esp itself, which has no such form.
    assert!(s.apply(&f).is_err());
    assert_eq!(s.set.chain(coin), [0]);
    assert!(!s.history.can_undo());
    // A name for a new plugin that is already in Data.
    let e = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec![],
        active: Active::New("A.esm".into()),
    });
    assert!(e.is_err());
    let _ = std::fs::remove_dir_all(&root);
}

/// Subrecords added and removed: the keyword list goes with its counter, a model group comes in at its place.
#[test]
fn add_and_remove_subrecords() {
    let root = game("addrm");
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["A.esm".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    let coin = GlobalId(0x801);
    let mut f = s.open_form(coin).unwrap();
    let k = item_of(&f, b"KWDA");
    let Item::Sub { value: Value::Array(a), .. } = &mut f.value.items[k] else { unreachable!() };
    a.clear();
    f.value.sync_value_counter(k).unwrap();
    let model = f
        .value
        .addable(&[])
        .into_iter()
        .find(|a| openck_model::member_at(f.value.def, a.path()).is_some_and(|m| m.name() == "Model"))
        .unwrap();
    f.value.add(&model).unwrap();
    let i = item_of(&f, b"MODL");
    let Item::Sub { value, .. } = &mut f.value.items[i] else { unreachable!() };
    *value = Value::Str(b"Clutter\\Coin.nif".to_vec());
    assert!(s.apply(&f).unwrap());
    let t = s.active;
    let local = s.set.plugins[t].plugin.find_record(FormId(0x801)).unwrap();
    let sigs: Vec<String> = local.fields().unwrap().iter().map(|f| f.sig.to_string()).collect();
    assert_eq!(sigs, ["EDID", "OBND", "FULL", "MODL", "DATA"]);
    // The applied form reopens as unchanged, and undo takes the whole step back.
    let again = s.open_form(coin).unwrap();
    assert!(!again.is_changed());
    assert!(!s.apply(&again).unwrap());
    s.undo().unwrap();
    assert_eq!(s.set.chain(coin), [0]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn encodings() {
    let ru = Encoding::for_language("Russian");
    assert_eq!(ru.decode(&[0xC7, 0xEE, 0xEB, 0xEE, 0xF2, 0xEE, 0]), "Золото");
    assert_eq!(ru.decode("Золото".as_bytes()), "Золото");
    assert_eq!(ru.encode("Золото").unwrap(), [0xC7, 0xEE, 0xEB, 0xEE, 0xF2, 0xEE]);
    assert_eq!(Encoding::for_language("english").encode("Золото"), Err('З'));
}

/// String tables `Data\Strings\<stem>_<language>.STRINGS` with `(id, text)` pairs.
fn write_strings(data: &Path, stem: &str, language: &str, strings: &[(u32, &str)]) {
    use openck_data::{StringsKind, stringtable::StringTable};
    let dir = data.join("Strings");
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = StringTable::new(StringsKind::Strings);
    for (id, s) in strings {
        t.set(*id, s.as_bytes());
    }
    std::fs::write(dir.join(format!("{stem}_{language}.STRINGS")), t.to_bytes()).unwrap();
}

fn localize(data: &Path, name: &str) {
    let path = data.join(name);
    let mut p = Plugin::parse(std::fs::read(&path).unwrap().into()).unwrap();
    p.header.header.flags.set(RecordFlags::LOCALIZED, true);
    std::fs::write(&path, p.to_bytes()).unwrap();
}

fn lstring_id(s: &Session, g: GlobalId) -> u32 {
    let rec = s.set.record(s.active, g).unwrap();
    let full = rec.fields().unwrap().into_iter().find(|f| f.sig == Sig(*b"FULL")).unwrap();
    u32::from_le_bytes(full.data[..4].try_into().unwrap())
}

#[test]
fn strings_in_any_language() {
    use openck_data::{StringsKind, stringtable::StringTable};
    let root = std::env::temp_dir().join(format!("openck-session-lang-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("Data");
    std::fs::create_dir_all(&data).unwrap();
    let misc = |id: u32, edid: &str, name: u32| {
        rec(
            b"MISC",
            id,
            vec![(b"EDID", zs(edid)), (b"OBND", vec![0; 12]), (b"FULL", name.to_le_bytes().to_vec()), (b"DATA", vec![0; 8])],
        )
    };
    // A.esm: Coin named in three languages. L.esp: its own Pebble without a name, tables in English and German.
    write_plugin(&data, "A.esm", &[], vec![misc(0x801, "Coin", 1)]);
    write_plugin(&data, "L.esp", &["A.esm"], vec![misc(0x0100_0800, "Pebble", 0)]);
    localize(&data, "A.esm");
    localize(&data, "L.esp");
    write_strings(&data, "A", "english", &[(1, "Gold")]);
    write_strings(&data, "A", "german", &[(1, "Gold DE")]);
    write_strings(&data, "A", "russian", &[(1, "Золото")]);
    write_strings(&data, "L", "english", &[(5, "Rock")]);
    write_strings(&data, "L", "german", &[(5, "Stein")]);

    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["L.esp".into()],
        active: Active::Existing("L.esp".into()),
    })
    .unwrap();
    assert_eq!(s.language, "english");
    assert_eq!(s.languages(), ["english", "german", "russian"]);
    assert_eq!(s.active_languages(), ["english", "german"]);
    let coin = GlobalId(0x801);
    let pebble = GlobalId(0x0100_0800);
    let name = |s: &mut Session| s.rows(Sig(*b"MISC")).iter().find(|r| r.form == coin).unwrap().name.clone();
    assert_eq!(name(&mut s), "Gold");
    s.set_language("Russian").unwrap();
    assert_eq!((s.language.as_str(), s.encoding.name()), ("russian", "windows-1251"));
    assert_eq!(name(&mut s), "Золото");
    assert!(s.set_language("рус").is_err());
    s.set_language("english").unwrap();
    assert!(!s.is_modified());

    // The override copies Coin's name: each language of L gets it from A's table of that language. The edited text
    // then replaces only the English one.
    let mut f = s.open_form(coin).unwrap();
    set_value(&mut f, b"FULL", Value::Str(b"Coin".to_vec()));
    assert!(s.apply(&f).unwrap());
    let coin_id = lstring_id(&s, coin);
    assert_eq!(coin_id, 6);
    assert_eq!(name(&mut s), "Coin");
    // A new string of L's own form goes into both languages with the edited text.
    let mut f = s.open_form(pebble).unwrap();
    set_value(&mut f, b"FULL", Value::Str(b"Pebble".to_vec()));
    assert!(s.apply(&f).unwrap());
    let pebble_id = lstring_id(&s, pebble);
    assert_eq!(pebble_id, 7);
    // A German edit stays German.
    s.set_language("german").unwrap();
    assert_eq!(name(&mut s), "Gold DE");
    let mut f = s.open_form(pebble).unwrap();
    set_value(&mut f, b"FULL", Value::Str(b"Kiesel".to_vec()));
    assert!(s.apply(&f).unwrap());
    assert_eq!(lstring_id(&s, pebble), pebble_id);

    let saved = s.save(false).unwrap();
    assert!(saved.written, "{:?}", saved.report.issues);
    let mut names: Vec<String> =
        saved.strings.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["L_english.STRINGS", "L_german.STRINGS"]);
    assert!(!s.is_modified());
    let read = |lang: &str| {
        let b = std::fs::read(data.join("Strings").join(format!("L_{lang}.STRINGS"))).unwrap();
        let t = StringTable::parse(StringsKind::Strings, &b).unwrap();
        [5, coin_id, pebble_id].map(|id| String::from_utf8(t.get(id).unwrap().to_vec()).unwrap())
    };
    assert_eq!(read("english"), ["Rock", "Coin", "Pebble"]);
    assert_eq!(read("german"), ["Stein", "Gold DE", "Kiesel"]);

    // A language L has no tables in starts as a copy of the current one and is written once edited.
    s.set_language("french").unwrap();
    assert_eq!(s.active_languages(), ["english", "german"]);
    assert_eq!(s.lstring(s.active, Sig(*b"MISC"), Sig(*b"FULL"), pebble_id).as_deref(), Some("Kiesel"));
    assert!(!s.is_modified());
    let mut f = s.open_form(pebble).unwrap();
    set_value(&mut f, b"FULL", Value::Str(b"Caillou".to_vec()));
    assert!(s.apply(&f).unwrap());
    assert_eq!(s.active_languages(), ["english", "french", "german"]);
    let saved = s.save(false).unwrap();
    assert_eq!(saved.strings.len(), 1);
    assert_eq!(read("french"), ["Stein", "Gold DE", "Caillou"]);
    assert_eq!(read("english"), ["Rock", "Coin", "Pebble"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn use_counts_follow_the_active_plugin() {
    let root = game("uses");
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["B.esm".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    let (coin, kw_a, kw_b) = (GlobalId(0x801), GlobalId(0x800), GlobalId(0x0100_0800));
    assert_eq!(s.use_count(kw_a), None);
    s.index_uses();
    assert_eq!(s.use_count(kw_a), Some(UseCount { count: 0, users: 1 }));
    assert_eq!(s.use_count(kw_b), Some(UseCount::default()));
    let u = s.uses(kw_a);
    assert_eq!((u.len(), u[0].form, u[0].plugin, u[0].sig, u[0].cell), (1, coin, 0, Sig(*b"MISC"), None));

    // The override takes the keyword away from A's version: only the active version counts.
    let mut f = s.open_form(coin).unwrap();
    set_value(&mut f, b"KWDA", Value::Array(vec![Value::Int(kw_b.0 as i64)]));
    assert!(s.apply(&f).unwrap());
    assert!(!s.uses_ready());
    s.index_uses();
    assert_eq!(s.use_count(kw_a), Some(UseCount::default()));
    assert_eq!(s.use_count(kw_b), Some(UseCount { count: 0, users: 1 }));
    assert_eq!(s.uses(kw_b)[0].plugin, s.active);

    s.undo().unwrap();
    s.index_uses();
    assert_eq!(s.use_count(kw_a), Some(UseCount { count: 0, users: 1 }));
    assert_eq!(s.use_count(kw_b), Some(UseCount::default()));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn plugin_tools() {
    let root = game("tools");
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["B.esm".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    let coin = GlobalId(0x0000_0801);

    // An override changed and changed back is identical to the master: Clean Plugin removes it in one step.
    let mut f = s.open_form(coin).unwrap();
    set_value(&mut f, b"FULL", Value::Str(b"Coin".to_vec()));
    s.apply(&f).unwrap();
    let mut f = s.open_form(coin).unwrap();
    set_value(&mut f, b"FULL", Value::Str(b"Gold".to_vec()));
    s.apply(&f).unwrap();
    let report = s.clean_report();
    assert_eq!(report.itm.iter().map(|h| h.form).collect::<Vec<_>>(), [coin]);
    let done = s.clean(&report).unwrap();
    assert_eq!(done.removed_itm, 1);
    assert_eq!(s.rows(Sig(*b"MISC"))[0].state, RowState::Untouched);
    assert_eq!(s.history.labels().0.first(), Some(&"Clean Plugin"));
    s.undo().unwrap();
    assert_eq!(s.rows(Sig(*b"MISC"))[0].state, RowState::Override);
    // Nothing to clean: no step.
    s.undo().unwrap();
    s.undo().unwrap();
    let steps = s.history.labels().0.len();
    let r = s.clean_report();
    assert_eq!(s.clean(&r).unwrap(), clean::Cleaned::default());
    assert_eq!(s.history.labels().0.len(), steps);

    // ESL: a new form is already in range, the flag is set in one step and undone.
    let kw = s.create(Sig(*b"KYWD"), "KwT").unwrap();
    let c = s.esl_check();
    assert!(c.ready() && !c.already_light && c.own == 1, "{c:?}");
    let t = s.active;
    assert!(s.esl_convert().unwrap().is_empty());
    assert!(s.set.plugins[t].plugin.is_light());
    assert_eq!(s.row(kw).unwrap().edid, "KwT");
    s.undo().unwrap();
    assert!(!s.set.plugins[t].plugin.is_light());

    // Text Finder sees the active plugin's new form.
    let idx = s.text_index().unwrap();
    let hits = idx.find(&TextQuery::new("kwt"));
    assert_eq!(hits.iter().map(|e| (e.global, e.kind)).collect::<Vec<_>>(), [(kw, TextKind::EditorId)]);

    // JSON of the active plugin.
    let json = root.join("T.json");
    s.export_json(&json).unwrap();
    assert!(std::fs::read_to_string(&json).unwrap().contains("KwT"));

    // No game here: the game's exe, and the new plugin is not in the load order.
    let l = s.launch();
    assert_eq!((l.exe, l.skse, l.enabled), (root.join("SkyrimSE.exe"), false, Some(false)));
    let _ = std::fs::remove_dir_all(&root);
}

/// The image space of the room the point is in; a room without one, a room of a smaller size inside and the outside.
#[test]
fn image_spaces_of_rooms() {
    let root = game("room-images");
    let id = |v: u32| v.to_le_bytes().to_vec();
    let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let image = |i: u32, v: f32| rec(b"IMGS", i, vec![(b"EDID", zs(&format!("Image{i}"))), (b"HNAM", floats(&[v; 9]))]);
    let lights = |i: u32, far: f32| {
        let l = openck_world::lighting::Lighting { fog_far: far, ..Default::default() };
        rec(b"LGTM", i, vec![(b"EDID", zs(&format!("Light{i}"))), (b"DATA", l.encode())])
    };
    let room = |i: u32, x: f32, half: f32, own: Option<u32>, light: Option<u32>| {
        let mut prim = floats(&[half, half, half, 1.0, 1.0, 1.0, 0.5]);
        prim.extend(id(1));
        let mut f = vec![(b"NAME", id(0x1F)), (b"XPRM", prim)];
        f.extend(light.map(|o| (b"LNAM", id(o))));
        f.extend(own.map(|o| (b"INAM", id(o))));
        f.push((b"DATA", floats(&[x, 0.0, 0.0, 0.0, 0.0, 0.0])));
        Entry::Record(rec(b"REFR", i, f))
    };
    let group = |label: [u8; 4], t: GroupType, entries: Vec<Entry>| {
        let mut g = Group::new(GroupHeader::new(label, t));
        g.entries = entries;
        Entry::Group(g)
    };
    let label = 0x910u32.to_le_bytes();
    let cell = Entry::Record(rec(b"CELL", 0x910, vec![(b"EDID", zs("Hall")), (b"DATA", vec![1, 0]), (b"XCIM", id(0x900))]));
    let rooms = vec![
        room(0x911, 0.0, 100.0, Some(0x901), None),
        room(0x912, 300.0, 100.0, None, Some(0x903)),
        room(0x913, 50.0, 10.0, Some(0x902), Some(0x904)),
        // Not a lighting template.
        room(0x914, 600.0, 100.0, None, Some(0x900)),
    ];
    let children = group(label, GroupType::CellChildren, vec![group(label, GroupType::CellTemporary, rooms)]);
    let sub = group([0; 4], GroupType::InteriorBlock, vec![group([0; 4], GroupType::InteriorSubBlock, vec![cell, children])]);
    let mut p = Plugin { header: new_header(), entries: Vec::new() };
    p.header.header.flags.set(RecordFlags::ESM, true);
    for r in [image(0x900, 1.0), image(0x901, 2.0), image(0x902, 3.0), lights(0x903, 7.0), lights(0x904, 8.0)] {
        p.insert_record(r).unwrap();
    }
    p.entries.push(group(*b"CELL", GroupType::Top, vec![sub]));
    std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();

    let mut s = Session::open(&OpenOptions { game: root, plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    s.build_world().unwrap();
    let r = s.room_images(GlobalId(0x910)).unwrap();
    let at = |x: f32| r.at([x, 0.0, 0.0]).map(|i| i.hdr[0]);
    assert_eq!([at(0.0), at(50.0), at(300.0), at(150.0)], [Some(2.0), Some(3.0), None, None]);
    let far = |x: f32| r.light_at([x, 0.0, 0.0]).map(|l| l.fog_far);
    assert_eq!([far(0.0), far(50.0), far(300.0), far(150.0), far(600.0)], [None, Some(8.0), Some(7.0), None, None]);
    assert_eq!(s.cell_image(GlobalId(0x910)).unwrap().hdr[0], 1.0);
}

/// A.esm with a world of one cell (a landscape, a navmesh, a chest reference, a persistent one in the persistent cell)
/// and an interior; the zone names the location and the owner.
fn game_with_cells(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("openck-session-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("Data");
    std::fs::create_dir_all(&data).unwrap();
    let id = |v: u32| v.to_le_bytes().to_vec();
    let place = |x: f32, y: f32| [x, y, 0.0, 0.0, 0.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let group = |label: [u8; 4], t: GroupType, entries: Vec<Entry>| {
        let mut g = Group::new(GroupHeader::new(label, t));
        g.entries = entries;
        Entry::Group(g)
    };
    let label = |v: u32| v.to_le_bytes();
    let flagged = |mut r: Record, f: u32| {
        r.header.flags.set(f, true);
        Entry::Record(r)
    };
    let e = Entry::Record;

    let mut zone = id(0x812);
    zone.extend(id(0x811));
    zone.extend([0; 4]);
    let forms = vec![
        rec(b"CONT", 0x810, vec![(b"EDID", zs("Chest"))]),
        rec(b"LCTN", 0x811, vec![(b"EDID", zs("ZoneLocation"))]),
        rec(b"FACT", 0x812, vec![(b"EDID", zs("Guards"))]),
        rec(b"LCTN", 0x813, vec![(b"EDID", zs("WorldLocation"))]),
        rec(b"ECZN", 0x814, vec![(b"EDID", zs("Zone")), (b"DATA", zone)]),
        rec(b"LCRT", 0x815, vec![(b"EDID", zs("Boss"))]),
        keyword(0x800, "KwA"),
        rec(b"STAT", 0x816, vec![(b"EDID", zs("Wall"))]),
        rec(b"DOOR", 0x817, vec![(b"EDID", zs("IronGate"))]),
    ];
    let mut lock = vec![50, 0, 0, 0, 0, 0, 0, 0, 4];
    lock.resize(20, 0);
    let mut grid = 3i32.to_le_bytes().to_vec();
    grid.extend((-2i32).to_le_bytes());
    grid.extend([0; 4]);
    let chest = rec(b"REFR", 0x833, vec![
        (b"NAME", id(0x810)),
        (b"XOWN", id(0x812)),
        (b"XLOC", lock),
        (b"XLCN", id(0x811)),
        (b"XLRT", id(0x815)),
        (b"DATA", place(13000.0, -5000.0)),
    ]);
    let gone = rec(b"REFR", 0x834, vec![(b"NAME", id(0x810)), (b"DATA", place(13000.0, -5000.0))]);
    let far = rec(b"REFR", 0x822, vec![(b"EDID", zs("Marker")), (b"NAME", id(0x810)), (b"DATA", place(12500.0, -8000.0))]);
    let world = group(*b"WRLD", GroupType::Top, vec![
        e(rec(b"WRLD", 0x820, vec![(b"EDID", zs("Land")), (b"XLCN", id(0x813))])),
        group(label(0x820), GroupType::WorldChildren, vec![
            flagged(rec(b"CELL", 0x821, vec![(b"DATA", vec![0; 2])]), 0x400),
            group(label(0x821), GroupType::CellChildren, vec![group(label(0x821), GroupType::CellPersistent, vec![flagged(far, 0x400)])]),
            group([0; 4], GroupType::ExteriorBlock, vec![group([0; 4], GroupType::ExteriorSubBlock, vec![
                e(rec(b"CELL", 0x830, vec![(b"DATA", vec![0; 2]), (b"XCLC", grid)])),
                group(label(0x830), GroupType::CellChildren, vec![group(label(0x830), GroupType::CellTemporary, vec![
                    e(rec(b"LAND", 0x831, vec![])),
                    e(rec(b"NAVM", 0x832, vec![])),
                    flagged(chest, INITIALLY_DISABLED),
                    flagged(gone, RecordFlags::DELETED),
                ])]),
            ])]),
        ]),
    ]);
    let room = rec(b"CELL", 0x840, vec![(b"EDID", zs("Room")), (b"FULL", zs("The Room")), (b"DATA", vec![1, 0]), (b"XEZN", id(0x814))]);
    let rooms = group(*b"CELL", GroupType::Top, vec![group([0; 4], GroupType::InteriorBlock, vec![group([0; 4], GroupType::InteriorSubBlock, vec![e(room)])])]);

    let mut header = new_header();
    header.header.flags.set(RecordFlags::ESM, true);
    let mut p = Plugin { header, entries: Vec::new() };
    for r in forms {
        p.insert_record(r).unwrap();
    }
    p.entries.extend([rooms, world]);
    std::fs::write(data.join("A.esm"), p.to_bytes()).unwrap();
    root
}

#[test]
fn cell_view() {
    let root = game_with_cells("cells");
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["A.esm".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    let (land, cell) = (GlobalId(0x820), GlobalId(0x830));
    assert!(s.cell_rows(None).is_empty() && s.world().is_none());
    s.build_world().unwrap();

    // The interior: location and owner come from the encounter zone.
    let rooms = s.cell_rows(None);
    assert_eq!(rooms.len(), 1);
    let r = &rooms[0];
    assert_eq!((r.edid.as_str(), r.name.as_str(), r.location.as_str(), r.owner.as_str()), ("Room", "The Room", "ZoneLocation", "Guards"));
    // The world: its own location; the persistent cell is listed.
    let cells = s.cell_rows(Some(land));
    assert_eq!(cells.iter().map(|c| (c.form.0, c.grid())).collect::<Vec<_>>(), [(0x821, None), (0x830, Some((3, -2)))]);
    assert_eq!((cells[1].location.as_str(), cells[1].owner.as_str(), cells[1].state), ("WorldLocation", "", RowState::Untouched));

    // The deleted reference is not there, the persistent one is: it stands in this cell.
    let o = s.object_rows(cell);
    assert_eq!(o.iter().map(|r| r.form.0).collect::<Vec<_>>(), [0x831, 0x832, 0x833, 0x822]);
    assert_eq!(o[0].kind, ObjectKind::Landscape);
    assert!(matches!(o[1].kind, ObjectKind::NavMesh { triangles: 0, .. }));
    let c = &o[2];
    assert_eq!((c.edid.as_str(), c.sig, c.ownership.as_str(), c.lock_text().as_str()), ("Chest", Sig(*b"CONT"), "Faction - Guards", "50 - Leveled"));
    assert_eq!((c.loc_ref_type.as_str(), c.persist_location.as_str(), c.disabled), ("Boss", "ZoneLocation", true));
    let m = &o[3];
    assert_eq!((m.edid.as_str(), m.persist_location.as_str(), m.loc_ref_type.as_str(), m.disabled), ("Marker", "(all)", "--", false));

    // An edit outside cells keeps the world index, undo of it too.
    let mut f = s.open_form(GlobalId(0x810)).unwrap();
    set_value(&mut f, b"EDID", Value::Str(b"Box".to_vec()));
    s.apply(&f).unwrap();
    assert_eq!(s.object_rows(cell)[2].edid, "Box");
    s.undo().unwrap();
    assert_eq!(s.object_rows(cell)[2].edid, "Chest");
    // An edit of a reference keeps it, its undo does not.
    let mut f = s.open_form(GlobalId(0x822)).unwrap();
    set_value(&mut f, b"EDID", Value::Str(b"Beacon".to_vec()));
    s.apply(&f).unwrap();
    same_world(&mut s);
    let o = s.object_rows(cell);
    assert_eq!((o[3].edid.as_str(), o[3].state), ("Beacon", RowState::Override));
    s.undo().unwrap();
    assert!(s.world().is_none());
    s.build_world().unwrap();
    assert_eq!((s.object_rows(cell).len(), s.object_rows(cell)[3].state), (4, RowState::Untouched));
    let _ = std::fs::remove_dir_all(&root);
}

/// The world index kept by an edit must be the one a rebuild gives, but for the order: a moved reference goes last.
fn same_world(s: &mut Session) {
    let show = |s: &Session| {
        let w = s.world().expect("the index is kept");
        let mut refs: Vec<String> = w.refs.values().filter(|r| !r.deleted).map(|r| format!("{r:?}")).collect();
        refs.extend(w.cells.values().map(|c| format!("{c:?} {:?}", w.refs_in(c.id).iter().filter(|g| !w.refs[g].deleted).collect::<BTreeSet<_>>())));
        refs.extend(w.worlds.values().map(|c| format!("{c:?}")));
        refs.sort();
        refs
    };
    let kept = show(s);
    s.world = None;
    s.build_world().unwrap();
    assert_eq!(kept, show(s));
}

#[test]
fn placing() {
    let root = game_with_cells("placing");
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["A.esm".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    let (cell, room, chest, marker) = (GlobalId(0x830), GlobalId(0x840), GlobalId(0x833), GlobalId(0x822));
    s.build_world().unwrap();
    let mut bases = std::collections::HashMap::new();
    assert_eq!(s.scene_cells(cell, 2), [cell]);
    assert_eq!(s.scene_cells(room, 2), [room]);
    assert_eq!(s.scene_cells(GlobalId(0x821), 2), []);
    let c = s.scene_cell(cell, &mut bases).unwrap();
    assert_eq!((c.grid, c.land, c.water), (Some((3, -2)), None, None));
    // The deleted one is not there; one base serves both.
    assert_eq!(c.refs.iter().map(|r| (r.form, r.disabled, r.persistent)).collect::<Vec<_>>(), [(chest, true, false), (marker, false, true)]);
    assert_eq!(bases.len(), 1);
    assert_eq!((bases[&GlobalId(0x810)].kind, &bases[&GlobalId(0x810)].model), (BaseKind::Object, &None));

    // Moved within the cell, turned and scaled: one step with the override of the cell and the reference.
    let at = |x: f32| Transform { pos: [x, -5000.0, 64.0], rot: [0.0, 0.0, 1.5], scale: 2.0 };
    assert!(s.move_refs(&[(chest, at(12800.0)), (marker, at(12900.0))]).unwrap());
    assert!(!s.move_refs(&[(chest, at(12800.0))]).unwrap());
    same_world(&mut s);
    let r = s.scene_ref(chest, &mut bases).unwrap();
    assert_eq!((r.transform, r.disabled), (at(12800.0), true));
    assert_eq!(s.set.plugins[s.active].plugin.header.fields().unwrap().iter().filter(|f| &f.sig.0 == b"MAST").count(), 1);
    // Nowhere to go: nothing changes, not even for the first of the two.
    assert!(s.move_refs(&[(marker, at(12810.0)), (chest, at(0.0))]).is_err());
    s.build_world().unwrap();
    assert_eq!(s.scene_ref(marker, &mut bases).unwrap().transform, at(12900.0));
    assert_eq!(s.undo().unwrap().as_deref(), Some("Move References"));
    assert!(s.undo().unwrap().is_none());
    s.build_world().unwrap();
    assert_eq!(s.scene_ref(chest, &mut bases).unwrap().transform.pos, [13000.0, -5000.0, 0.0]);

    // Copies: into the same cell and into the interior.
    let new = s.copy_refs(&[(chest, at(12800.0)), (marker, at(12700.0))], cell).unwrap();
    same_world(&mut s);
    assert_eq!(s.editor_id(new[1]), "MarkerDUPLICATE001");
    assert!(s.world().unwrap().refs[&new[1]].persistent);
    assert_eq!(s.scene_cell(cell, &mut bases).unwrap().refs.len(), 4);
    let inside = s.copy_refs(&[(chest, at(0.0))], room).unwrap();
    same_world(&mut s);
    assert_eq!(s.scene_cell(room, &mut bases).unwrap().refs[0].form, inside[0]);

    // A new reference; a form that cannot stand in a cell.
    let put = s.place_ref(GlobalId(0x810), room, at(1.0)).unwrap();
    same_world(&mut s);
    assert_eq!(s.scene_ref(put, &mut bases).unwrap().base, Some(GlobalId(0x810)));
    assert!(s.place_ref(GlobalId(0x800), room, at(1.0)).is_err());

    // Deleted: own ones are gone, a master's is marked.
    s.build_world().unwrap();
    s.delete_refs(&[put, inside[0], chest]).unwrap();
    same_world(&mut s);
    assert!(s.set.record(s.active, put).is_none());
    assert!(s.set.record(s.active, chest).unwrap().header.flags.has(RecordFlags::DELETED));
    assert!(s.scene_cell(room, &mut bases).unwrap().refs.is_empty());
    assert!(s.scene_ref(chest, &mut bases).is_none());
    s.undo().unwrap();
    s.build_world().unwrap();
    assert_eq!(s.scene_cell(room, &mut bases).unwrap().refs.len(), 2);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn keys_of_the_render_window() {
    let root = game_with_cells("render_keys");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    s.build_world().unwrap();
    let (cell, room, chest, marker) = (GlobalId(0x830), GlobalId(0x840), GlobalId(0x833), GlobalId(0x822));
    let still = Transform { pos: [12800.0, -5000.0, 64.0], rot: [0.0; 3], scale: 1.0 };

    // The markers of doors and of journeys stay.
    let travel = s.place_ref(GlobalId(2), cell, still);
    if let Ok(g) = travel {
        assert_eq!(s.undeletable(g), Some("TravelMarker"));
        assert!(s.delete_refs(&[chest, g]).is_err());
    }
    assert_eq!(s.undeletable(chest), None);

    // A lamp: the record keeps what is added to its base.
    let lamp = {
        let f = s.create(Sig(*b"LIGH"), "KeyLamp").unwrap();
        let mut form = s.open_form(f).unwrap();
        let mut d = form.bytes(b"DATA").unwrap_or_default();
        d.resize(48, 0);
        d[4..8].copy_from_slice(&200u32.to_le_bytes());
        d[20..24].copy_from_slice(&90.0f32.to_le_bytes());
        form.set_bytes(b"DATA", Some(&d)).unwrap();
        s.apply(&form).unwrap();
        s.place_ref(f, cell, still).unwrap()
    };
    let real = |s: &Session, sig: &[u8; 4], at: usize| active_field(s, lamp, sig).first().map(|d| f32::from_le_bytes(d[at..at + 4].try_into().unwrap()));
    assert!(s.scale_lamps(&[lamp, chest], LampPart::Radius, 1.5).unwrap());
    assert_eq!(real(&s, b"XRDS", 0), Some(100.0));
    let mut bases = HashMap::new();
    assert_eq!(s.scene_ref(lamp, &mut bases).unwrap().radius, 100.0);
    s.scale_lamps(&[lamp], LampPart::Radius, 1.0 / 1.5).unwrap();
    assert_eq!(real(&s, b"XRDS", 0), None);
    s.scale_lamps(&[lamp], LampPart::Fov, 0.5).unwrap();
    s.scale_lamps(&[lamp], LampPart::ShadowBias, 100.0).unwrap();
    assert_eq!((real(&s, b"XLIG", 0), real(&s, b"XLIG", 12)), (Some(-45.0), Some(50.0)));
    assert!(!s.scale_lamps(&[chest], LampPart::Radius, 2.0).unwrap());

    // The children of an enable parent, and whether they are its opposites.
    s.batch(&[chest], Some(lamp), &BatchAction::EnableParent { opposite: true }).unwrap();
    s.batch(&[marker], Some(lamp), &BatchAction::EnableParent { opposite: false }).unwrap();
    assert_eq!(s.enable_children(lamp), [(marker, false), (chest, true)]);
    assert!(s.enable_children(chest).is_empty());

    // From outdoors into a room, under the same number.
    let own = s.copy_refs(&[(chest, still)], cell).unwrap()[0];
    let inside = Transform { pos: [1.0, 2.0, 3.0], ..still };
    s.relocate_refs(&[(own, inside)], room).unwrap();
    let i = &s.world().unwrap().refs[&own];
    assert_eq!((i.cell, i.transform.pos), (room, inside.pos));
    same_world(&mut s);
    s.undo().unwrap();
    s.build_world().unwrap();
    assert_eq!(s.world().unwrap().refs[&own].cell, cell);
    let _ = std::fs::remove_dir_all(&root);
}

/// The fields of the active plugin's version of a form.
fn active_field(s: &Session, g: GlobalId, sig: &[u8; 4]) -> Vec<Vec<u8>> {
    let r = s.set.record(s.active, g).unwrap();
    r.fields().unwrap().iter().filter(|f| f.sig.0 == *sig).map(|f| f.data.to_vec()).collect()
}

#[test]
fn batch_actions() {
    let root = game_with_cells("batch");
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["A.esm".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    let (cell, chest, marker) = (GlobalId(0x830), GlobalId(0x833), GlobalId(0x822));
    s.build_world().unwrap();
    let at = |x: f32| Transform { pos: [x, -5000.0, 64.0], rot: [0.0, 0.0, 1.5], scale: 2.0 };
    let own = s.copy_refs(&[(chest, at(12800.0))], cell).unwrap()[0];
    let le = |v: u32| v.to_le_bytes().to_vec();

    // The chest points at the copy: the copy becomes persistent and goes to the world's persistent cell.
    let r = s.batch(&[chest, own, marker], Some(own), &BatchAction::EnableParent { opposite: true }).unwrap();
    assert_eq!((r.changed, r.skipped), (vec![chest, marker], vec![]));
    let link = [s.set.to_local(s.active, own).unwrap().0, 1].map(|v| v.to_le_bytes()).concat();
    assert_eq!(active_field(&s, chest, b"XESP"), [link]);
    let i = &s.world().unwrap().refs[&own];
    assert_eq!((i.persistent, i.cell), (true, GlobalId(0x821)));
    assert_eq!(s.world().unwrap().refs[&chest].enable_parent.unwrap().parent, own);
    same_world(&mut s);
    // Again: nothing to do; without a target: cleared.
    assert_eq!(s.batch(&[chest], Some(own), &BatchAction::EnableParent { opposite: true }).unwrap(), BatchReport::default());
    s.batch(&[chest], None, &BatchAction::EnableParent { opposite: false }).unwrap();
    assert!(active_field(&s, chest, b"XESP").is_empty());

    // Links by keyword: added, replaced, removed.
    let kw = Some(GlobalId(0x800));
    s.batch(&[chest], Some(marker), &BatchAction::LinkedRef { keyword: None }).unwrap();
    s.batch(&[chest], Some(marker), &BatchAction::LinkedRef { keyword: kw }).unwrap();
    s.batch(&[chest], Some(own), &BatchAction::LinkedRef { keyword: kw }).unwrap();
    let l = &s.world().unwrap().refs[&chest].linked;
    assert_eq!(l.iter().map(|l| (l.keyword, l.target)).collect::<Vec<_>>(), [(None, marker), (kw, own)]);
    s.batch(&[chest], None, &BatchAction::LinkedRef { keyword: None }).unwrap();
    assert_eq!(s.world().unwrap().refs[&chest].linked.len(), 1);
    same_world(&mut s);

    // Activate parents: one entry for a parent, the maximum below the minimum is the minimum.
    let act = |min, max, parent_only| BatchAction::ActivateRef { min, max, parent_only, seed: 5 };
    s.batch(&[chest], Some(marker), &act(1.0, 3.0, true)).unwrap();
    assert_eq!(active_field(&s, chest, b"XAPD"), [[1]]);
    let d = active_field(&s, chest, b"XAPR");
    let delay = f32::from_le_bytes(d[0][4..].try_into().unwrap());
    assert!(d.len() == 1 && (1.0..3.0).contains(&delay), "{d:?}");
    s.batch(&[chest], Some(marker), &act(2.0, 0.0, false)).unwrap();
    assert_eq!((active_field(&s, chest, b"XAPD"), active_field(&s, chest, b"XAPR")), (vec![vec![0]], vec![[le(0x822), 2f32.to_le_bytes().to_vec()].concat()]));

    // Forms and flags; what does not fit is skipped.
    s.batch(&[chest], None, &BatchAction::Owner { owner: Some(GlobalId(0x812)), rank: Some(2) }).unwrap();
    assert_eq!((active_field(&s, chest, b"XOWN"), active_field(&s, chest, b"XRNK")), (vec![le(0x812)], vec![le(2)]));
    s.batch(&[chest], None, &BatchAction::Owner { owner: None, rank: Some(2) }).unwrap();
    assert!(active_field(&s, chest, b"XOWN").is_empty() && active_field(&s, chest, b"XRNK").is_empty());
    s.batch(&[chest], None, &BatchAction::EncounterZone(Some(GlobalId(0x814)))).unwrap();
    assert_eq!(active_field(&s, chest, b"XEZN"), [le(0x814)]);
    let r = s.batch(&[chest, marker], None, &BatchAction::PersistLocation(Some(GlobalId(0x811)))).unwrap();
    assert_eq!((r.changed.len(), r.skipped.len()), (0, 2));
    let r = s.batch(&[chest], None, &BatchAction::LightingTemplate(None)).unwrap();
    assert_eq!(r.skipped.len(), 1);
    let r = s.batch(&[chest, marker], None, &BatchAction::InitiallyDisabled(true)).unwrap();
    assert_eq!(r.changed, [marker]);
    assert!(s.world().unwrap().refs[&marker].disabled);
    s.batch(&[marker], None, &BatchAction::Respawns(false)).unwrap();
    assert!(s.set.record(s.active, marker).unwrap().header.flags.has(0x4000_0000));
    // The flag of the map is only of statics, trees and activators: for the others it is another one.
    let wall = s.place_ref(GlobalId(0x816), cell, at(12700.0)).unwrap();
    let gate = s.place_ref(GlobalId(0x817), cell, at(12700.0)).unwrap();
    let r = s.batch(&[marker, wall, gate], None, &BatchAction::HideFromLocalMap(true)).unwrap();
    assert_eq!((r.changed, r.skipped.iter().map(|x| x.0).collect::<Vec<_>>()), (vec![wall], vec![marker, gate]));
    let flags = |g| s.set.record(s.active, g).unwrap().header.flags;
    assert!(flags(wall).has(0x200) && !flags(marker).has(0x200) && !flags(gate).has(0x40));

    // A script is attached once.
    let mut users = ScriptUseIndex::new(&s);
    assert!(!users.uses.contains_key("myscript"));
    for _ in 0..2 {
        s.batch(&[chest], None, &BatchAction::AttachScript("MyScript".into())).unwrap();
    }
    let v = openck_papyrus::vmad::Vmad::decode(&active_field(&s, chest, b"VMAD")[0], Sig(*b"REFR")).unwrap();
    assert_eq!((v.version, v.object_format, v.scripts.len(), v.scripts[0].name.as_slice()), (5, 2, 1, &b"MyScript"[..]));
    users.refresh(&s);
    assert_eq!((&users.uses["myscript"], &users.uses), (&vec![chest], &s.script_uses()));

    // Names: the case is ignored, a name in use is not taken.
    let rename = |find: &str, replace: &str| BatchAction::ReplaceEditorIds { find: find.into(), replace: replace.into() };
    let r = s.batch(&[chest, marker], None, &rename("mARK", "Beac")).unwrap();
    assert_eq!((r.changed, s.editor_id(marker)), (vec![marker], "Beacer".into()));
    let r = s.batch(&[marker], None, &rename("Beacer", "Guards")).unwrap();
    assert!(r.changed.is_empty() && r.skipped[0].1.contains("taken"), "{r:?}");

    // Aligned in one step; the scale stays.
    s.batch(&[chest, marker], Some(own), &BatchAction::Align { position: true, rotation: false }).unwrap();
    let t = s.world().unwrap().refs[&chest].transform;
    assert_eq!((t.pos, t.rot, t.scale), (at(12800.0).pos, [0.0; 3], 1.0));
    same_world(&mut s);
    assert_eq!(s.undo().unwrap().as_deref(), Some("Batch Action on References"));

    // Not a water, no target, no such reference: errors without a trace.
    let n = s.history.labels().0.len();
    assert!(s.batch(&[chest], Some(marker), &BatchAction::ReflectedBy).is_err());
    assert!(s.batch(&[chest], None, &BatchAction::ReflectedBy).is_err());
    assert!(s.batch(&[chest], Some(GlobalId(0x999)), &BatchAction::MultiBound).is_err());
    assert_eq!(s.history.labels().0.len(), n);
    let _ = std::fs::remove_dir_all(&root);
}

/// [`game_with_cells`] with a flat landscape in the cell (3, −2), in a plugin of its own, and two landscape textures.
fn game_with_land(tag: &str) -> PathBuf {
    use openck_world::land::format::{Heights, Land};
    let root = game_with_cells(tag);
    let path = root.join("Data").join("A.esm");
    let mut p = Plugin::parse(std::fs::read(&path).unwrap().into()).unwrap();
    fn visit(entries: &mut [Entry], f: &mut dyn FnMut(&mut Record)) {
        for e in entries {
            match e {
                Entry::Record(r) => f(r),
                Entry::Group(g) => visit(&mut g.entries, f),
            }
        }
    }
    visit(&mut p.entries, &mut |r| {
        if r.sig().0 == *b"LAND" {
            let mut land = Land::default();
            land.flags = Some(0x19);
            land.heights = Some(Heights::flat(80.0));
            land.normals = Some(vec![[0, 0, 127]; 33 * 33]);
            r.set_fields(land.encode().unwrap());
        }
    });
    p.insert_record(rec(b"LTEX", 0x880, vec![(b"EDID", zs("LGrass"))])).unwrap();
    std::fs::write(&path, p.to_bytes()).unwrap();
    write_plugin(&root.join("Data"), "B.esp", &["A.esm"], vec![rec(b"LTEX", 0x0100_0881, vec![(b"EDID", zs("LSnow"))])]);
    root
}

/// [`game_with_land`] with water in the cell (3, −2); `flows` is the flag of the water.
fn game_with_water(tag: &str, flows: bool) -> PathBuf {
    let root = game_with_land(tag);
    let path = root.join("Data").join("A.esm");
    let mut p = Plugin::parse(std::fs::read(&path).unwrap().into()).unwrap();
    let edit = |p: &mut Plugin, id: u32, f: &dyn Fn(&mut Vec<Field>)| {
        let mut r = p.find_record(FormId(id)).unwrap().clone();
        let mut fields = r.fields().unwrap();
        f(&mut fields);
        r.set_fields(fields);
        openck_history::History::new().replace(p, FormId(id), r).unwrap();
    };
    let mut dnam = vec![0; 228];
    dnam[104..108].copy_from_slice(&267f32.to_le_bytes());
    p.insert_record(rec(b"WATR", 0x890, vec![(b"EDID", zs("River")), (b"FNAM", vec![if flows { 8 } else { 0 }]), (b"DNAM", dnam)])).unwrap();
    edit(&mut p, 0x820, &|f| f.push(Field::new(Sig(*b"NAM2"), 0x890u32.to_le_bytes().to_vec())));
    edit(&mut p, 0x830, &|f| f.iter_mut().filter(|x| x.sig.0 == *b"DATA").for_each(|x| x.data = vec![2, 0].into()));
    std::fs::write(&path, p.to_bytes()).unwrap();
    root
}

#[test]
fn water_flow() {
    let opts = |root: &Path| OpenOptions { game: root.to_path_buf(), plugins: vec!["A.esm".into()], active: Active::New("My.esp".into()) };
    let brush = Brush { radius: 512.0, falloff: 0.0 };
    let south = FlowTool { direction: true, speed: 0.0, scale: 0.0, strength: 1.0 };
    let cell = GlobalId(0x830);

    let root = game_with_water("still", false);
    let mut s = Session::open(&opts(&root)).unwrap();
    assert!(s.flow_begin(cell).err().unwrap().to_string().contains("Enable Flowmap"));
    assert!(s.flow_begin(GlobalId(0x840)).is_err());
    let _ = std::fs::remove_dir_all(&root);

    let root = game_with_water("flow", true);
    let mut s = Session::open(&opts(&root)).unwrap();
    s.save(true).unwrap();
    assert_eq!(s.flow_map(cell), None);
    let (from, to) = ([3.0 * 4096.0 + 2048.0, -2.0 * 4096.0 + 1500.0], [3.0 * 4096.0 + 2048.0, -2.0 * 4096.0 + 1000.0]);
    let mut k = s.flow_begin(cell).unwrap();
    assert!(s.flow_draw(&mut k, south, brush, from, from).is_empty(), "no way, no direction");
    let drawn = s.flow_draw(&mut k, south, brush, from, to);
    assert_eq!((drawn.len(), drawn[0].0), (1, cell));
    assert!(s.flow_commit(k) && s.is_modified());
    let map = s.flow_map(cell).unwrap();
    // The point (2080, 1248) of the cell: the 19th row from the south.
    assert!(map.direction(63 - 19, 32)[1] < -0.99, "south under the brush");
    assert!(map.direction(0, 0)[1] > 0.99, "the angle of the water elsewhere");

    let saved = s.save(true).unwrap();
    let folder = root.join("Data").join("Textures").join("Water").join("A.esm");
    assert_eq!(saved.flows, [folder.join("Flow.3.-2.dds"), folder.join("Flow.3.-2.tga")]);
    assert_eq!(openck_world::flow::FlowMap::parse(&std::fs::read(&saved.flows[0]).unwrap()).unwrap(), *map);
    assert!(s.save(true).unwrap().flows.is_empty(), "nothing new");

    // A slower stroke, undone and done again; the first one undone takes the file away.
    let mut k = s.flow_begin(cell).unwrap();
    s.flow_draw(&mut k, FlowTool { direction: false, speed: -0.5, ..south }, brush, from, from);
    assert!(s.flow_commit(k));
    assert!((s.flow_map(cell).unwrap().speed(63 - 23, 32) - 0.5).abs() < 0.01);
    assert_eq!(s.undo().unwrap().as_deref(), Some("Water Flow"));
    assert_eq!(s.flow_map(cell).unwrap(), map);
    assert!(!s.is_modified());
    s.redo().unwrap();
    assert!(s.flow_map(cell).unwrap().speed(63 - 23, 32) < 0.6);
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(s.flow_map(cell), None);
    assert!(s.save(true).unwrap().flows.is_empty() && !saved.flows[0].exists());

    // Another session reads the file.
    s.redo().unwrap();
    s.save(true).unwrap();
    let mut s = Session::open(&OpenOptions { active: Active::Existing("My.esp".into()), ..opts(&root) }).unwrap();
    s.build_world().unwrap();
    assert_eq!(s.flow_map(cell).unwrap(), map);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn heights_of_a_world() {
    use openck_world::land::map::{Dab, MapOp, Noise, NoiseMode};
    let root = game_with_land("heights");
    let opts = OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("My.esp".into()) };
    let mut s = Session::open(&opts).unwrap();
    let land = GlobalId(0x820);
    let worlds = s.land_worlds().unwrap();
    assert_eq!((worlds.len(), worlds[0].form, worlds[0].bounds), (1, land, Some([[3, -2], [3, -2]])));
    let mut m = s.height_map(land, [2, -3], 4).unwrap();
    // The cell (3, −2) is the second one of the second row; the rest is at the default height of the world.
    assert_eq!((m.z(40, 40), m.has_land(1, 1), m.has_land(0, 0)), (80.0, true, false));
    assert_eq!(s.height_save(land, &mut m).unwrap(), HeightSaved::default());

    // A hill in the cell with a landscape and one in the empty cell to the east of it.
    let all = (f32::NEG_INFINITY, f32::INFINITY);
    m.dab(&Dab { center: [48.0, 48.0], radius: 4.0, falloff: 1.0 }, MapOp::Raise(400.0), all);
    m.dab(&Dab { center: [80.0, 48.0], radius: 4.0, falloff: 1.0 }, MapOp::Raise(800.0), all);
    let done = s.height_save(land, &mut m).unwrap();
    assert_eq!((done.lands, done.cells), (2, 1));
    assert!(!m.is_changed());
    let w = s.build_world().unwrap();
    let new = w.cell_at(land, 4, -2).unwrap();
    assert!(w.land_of(new).is_some());
    let again = s.height_map(land, [2, -3], 4).unwrap();
    assert_eq!(again.heights(), m.heights());
    assert_eq!(again.z(48, 48), 480.0);

    // One step of the history, and the file is sound.
    let saved = s.save(true).unwrap();
    assert!(saved.written, "{:?}", saved.report.issues);
    s.undo().unwrap();
    assert!(s.build_world().unwrap().cell_at(land, 4, -2).is_none());
    assert_eq!(s.height_map(land, [2, -3], 4).unwrap().z(48, 48), 80.0);
    s.redo().unwrap();
    assert_eq!(s.height_map(land, [2, -3], 4).unwrap().z(48, 48), 480.0);
    let mut s = Session::open(&OpenOptions { active: Active::Existing("My.esp".into()), ..opts }).unwrap();
    let mut read = s.height_map(land, [2, -3], 4).unwrap();
    assert_eq!(read.heights(), m.heights());

    // RAW is for the CK's size of the map only.
    assert!(s.height_export(&read, 0x1000).is_err());
    let mut big = s.height_map(land, [-32, -32], 64).unwrap();
    assert_eq!(s.height_import(&mut big, 0x1000).unwrap(), 0);
    s.height_export(&big, 0x1000).unwrap();
    let old = big.clone();
    big.generate(big.whole(), &Noise { frequency: 9.0, amplitude: 900.0, base: 0.0, persistence: 0.5, octaves: 2, seed: 1, mode: NoiseMode::Add }, all);
    assert_eq!(s.height_import(&mut big, 0x1000).unwrap(), 4);
    // The last edge is not in the pictures; the rest comes back.
    assert_eq!(big.copy(big.of_cells([0, 0], [62, 62])), old.copy(old.of_cells([0, 0], [62, 62])));

    // A cell of the plugin itself is edited in its place.
    read.dab(&Dab { center: [80.0, 48.0], radius: 0.5, falloff: 0.0 }, MapOp::Raise(80.0), all);
    let done = s.height_save(land, &mut read).unwrap();
    assert_eq!((done.lands, done.cells), (1, 0));

    // «DeleteAllCells»: the cell of the master is as it was, that of the plugin is gone.
    assert_eq!(s.height_delete(land, [40, 40], 4).unwrap(), 0);
    assert_eq!(s.height_delete(land, [2, -3], 4).unwrap(), 2);
    assert_eq!(s.height_map(land, [2, -3], 4).unwrap().z(48, 48), 80.0);
    assert!(s.build_world().unwrap().cell_at(land, 4, -2).is_none());
    s.undo().unwrap();
    assert_eq!(s.height_map(land, [2, -3], 4).unwrap().z(48, 48), 480.0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn land_strokes() {
    let root = game_with_land("land");
    let mut s = Session::open(&OpenOptions {
        game: root.clone(),
        plugins: vec!["A.esm".into(), "B.esp".into()],
        active: Active::New("T.esp".into()),
    })
    .unwrap();
    let (cell, room) = (GlobalId(0x830), GlobalId(0x840));
    let snow = *s.forms_of(Sig(*b"LTEX")).iter().find(|g| s.editor_id(**g) == "LSnow").unwrap();
    assert!(s.land_begin(room, LandTool::Raise).is_err(), "no landscape in an interior");
    let start = s.set.plugins[s.active].plugin.to_bytes();
    // The point (8, 16) of the cell (3, −2).
    let at = [3.0 * 4096.0 + 8.0 * 128.0, -2.0 * 4096.0 + 16.0 * 128.0];
    let i = 16 * 33 + 8;
    let brush = Brush { radius: 300.0, falloff: 0.0 };
    let heights = |s: &mut Session| {
        s.build_world().unwrap();
        let cells = s.scene_cells(cell, 0);
        s.scene_cell(cells[0], &mut Default::default()).unwrap().land.unwrap().heights
    };

    // The amount is the whole way of the pointer: calls do not add up. Nothing is written until the end.
    let mut k = s.land_begin(cell, LandTool::Raise).unwrap();
    s.land_draw(&mut k, brush, at, at, 40.0).unwrap();
    let shown = s.land_draw(&mut k, brush, at, at, 64.0).unwrap();
    assert_eq!((shown.len(), shown[0].0, shown[0].1.heights[i]), (1, cell, 144.0));
    assert_eq!(s.set.plugins[s.active].plugin.to_bytes(), start);
    assert!(s.land_commit(k).unwrap());
    assert_eq!((heights(&mut s)[i], heights(&mut s)[0]), (144.0, 80.0));
    assert_eq!(s.state_of(cell), RowState::Override);
    // One step, with the master, the cell and the world in it.
    assert!(s.undo().unwrap().is_some());
    assert_eq!(s.set.plugins[s.active].plugin.to_bytes(), start);
    assert!(s.redo().unwrap().is_some());
    assert_eq!(heights(&mut s)[i], 144.0);

    // Only down to 100: what is lower stays.
    let mut k = s.land_begin(cell, LandTool::Level { z: 104.0, up: false, down: true }).unwrap();
    s.land_draw(&mut k, Brush { radius: 1000.0, ..brush }, at, at, 0.0).unwrap();
    assert!(s.land_commit(k).unwrap());
    assert_eq!((heights(&mut s)[i], heights(&mut s)[i + 5]), (104.0, 80.0));

    // Smoothing goes on with every call.
    let mut k = s.land_begin(cell, LandTool::Smooth).unwrap();
    let edge = i + 2;
    let a = s.land_draw(&mut k, brush, at, at, 0.0).unwrap()[0].1.heights[edge];
    let b = s.land_draw(&mut k, brush, at, at, 0.0).unwrap()[0].1.heights[edge];
    assert!(b < 104.0 && b <= a, "{a} {b}");
    drop(k);
    assert_eq!(heights(&mut s)[edge], 104.0, "a dropped stroke leaves no trace");

    // A texture of a plugin that is not a master yet; passing twice does not go over the strength.
    let mut k = s.land_begin(cell, LandTool::Paint { texture: snow, strength: 0.5 }).unwrap();
    s.land_draw(&mut k, brush, at, [at[0] + 256.0, at[1]], 0.0).unwrap();
    s.land_draw(&mut k, brush, [at[0] + 256.0, at[1]], at, 0.0).unwrap();
    assert!(s.land_commit(k).unwrap());
    let uses = s.land_uses(cell);
    assert!(uses.iter().any(|u| u.texture == snow && u.points > 0), "{uses:?}");
    let p = s.active;
    assert_eq!(s.set.plugins[p].masters.len(), 2);

    // A colour, and a stroke that misses every landscape.
    let mut k = s.land_begin(cell, LandTool::Color { rgb: [10, 20, 30], strength: 1.0 }).unwrap();
    let shown = s.land_draw(&mut k, brush, at, at, 0.0).unwrap();
    assert_eq!(shown[0].1.colors.as_ref().unwrap()[i], [10, 20, 30]);
    assert!(s.land_commit(k).unwrap());
    let mut k = s.land_begin(cell, LandTool::Raise).unwrap();
    assert!(s.land_draw(&mut k, brush, [90_000.0; 2], [90_000.0; 2], 64.0).unwrap().is_empty());
    assert!(!s.land_commit(k).unwrap());
    assert!(s.create_land(cell).is_err(), "it has one");
    let _ = std::fs::remove_dir_all(&root);
}

/// [`game_with_cells`] with a NAVI, and a session with a new plugin.
fn navmesh_session(tag: &str, plugins: &[&str], active: Active) -> Session {
    let root = std::env::temp_dir().join(format!("openck-session-{tag}-{}", std::process::id()));
    if !root.exists() {
        game_with_cells(tag);
        let path = root.join("Data").join("A.esm");
        let mut p = Plugin::parse(std::fs::read(&path).unwrap().into()).unwrap();
        p.insert_record(rec(b"NAVI", 0x1_2FB4, vec![(b"NVER", vec![12, 0, 0, 0])])).unwrap();
        std::fs::write(&path, p.to_bytes()).unwrap();
    }
    let plugins = plugins.iter().map(|p| p.to_string()).collect();
    Session::open(&OpenOptions { game: root, plugins, active }).unwrap()
}

/// NVMI of the active plugin's NAVI.
fn nvmi(s: &Session) -> Vec<u32> {
    let Some(r) = openck_world::navmesh::rebuild::navi_of(&s.set.plugins[s.active].plugin) else { return Vec::new() };
    r.fields().unwrap().iter().filter(|f| f.sig.0 == *b"NVMI").map(|f| u32::from_le_bytes(f.data[..4].try_into().unwrap())).collect()
}

#[test]
fn navmesh_edits() {
    use crate::{NavCorner::{At, New}, NavEdge, NavFlag};
    let mut s = navmesh_session("navmesh", &["A.esm"], Active::New("T.esp".into()));
    let room = GlobalId(0x840);
    s.build_world().unwrap();
    assert!(s.scene_navmeshes(room).is_empty() && s.scene_navmeshes(GlobalId(0x830)).is_empty(), "a NAVM without geometry is not shown");
    let flat = |x: f32, y: f32| New([x, y, 0.0]);
    let live = |s: &Session| s.scene_navmeshes(room)[0].triangles.iter().filter(|t| t.live).count();

    // The first triangle makes the navmesh, the second is joined to it.
    let (nav, v) = s.nav_add(room, &[flat(0.0, 0.0), flat(100.0, 0.0), flat(100.0, 100.0)], &[[0, 1, 2]]).unwrap().value;
    let (same, w) = s.nav_add(room, &[At(nav, v[0]), At(nav, v[2]), flat(0.0, 100.0)], &[[0, 1, 2]]).unwrap().value;
    assert_eq!(same, nav);
    let shown = s.scene_navmeshes(room);
    assert_eq!((shown.len(), shown[0].vertices.len(), live(&s)), (1, 4, 2));
    assert!(shown[0].triangles[0].edges.contains(&NavEdge::Inner(1)) && shown[0].triangles[1].edges.contains(&NavEdge::Inner(0)));
    same_world(&mut s);
    assert!(s.nav_add(room, &[At(nav, v[0]), At(nav, v[1]), At(nav, v[2])], &[[0, 1, 2]]).is_err(), "there is one already");
    assert_eq!(live(&s), 2, "an error leaves no trace");

    // Moving, flags, the turn of the edge, each undone.
    let before = s.scene_navmeshes(room);
    s.nav_move(&[(nav, v[1], [120.0, 0.0, 8.0]), (nav, w[2], [0.0, 120.0, 0.0])]).unwrap();
    assert_eq!(s.scene_navmeshes(room)[0].vertices[v[1]], [120.0, 0.0, 8.0]);
    assert!(s.nav_move(&[(nav, v[1], [0.0, 500.0, 0.0])]).is_err());
    s.nav_flag(&[(nav, 0), (nav, 1)], NavFlag::Preferred).unwrap();
    s.nav_flag(&[(nav, 1)], NavFlag::Preferred).unwrap();
    assert_eq!([0, 1].map(|t| s.scene_navmeshes(room)[0].triangles[t].has(NavFlag::Preferred)), [true, false]);
    let e = (0..3).find(|e| before[0].triangles[0].edges[*e] == NavEdge::Inner(1)).unwrap();
    let (t, e) = s.nav_swap(nav, 0, e).unwrap().value;
    let turned = s.scene_navmeshes(room)[0].clone();
    let x = turned.triangles[t].vertices;
    assert_eq!(BTreeSet::from([x[e], x[(e + 1) % 3]].map(usize::from)), BTreeSet::from([v[1], w[2]]));
    for _ in 0..4 {
        s.undo().unwrap();
    }
    s.build_world().unwrap();
    assert_eq!(s.scene_navmeshes(room), before);

    // Merging takes the vertex away; the numbers of the others stay in order.
    let keep = s.nav_merge(nav, w[2], &[v[0]]).unwrap().value;
    let after = s.scene_navmeshes(room)[0].clone();
    assert_eq!((live(&s), after.vertices.len(), after.vertices[keep]), (1, 3, [0.0, 100.0, 0.0]));
    s.undo().unwrap();

    // A ledge between two pieces of different height.
    s.build_world().unwrap();
    let high = |x: f32, y: f32| New([x, y, 100.0]);
    let (_, up) = s.nav_add(room, &[high(150.0, 0.0), high(250.0, 0.0), high(150.0, 100.0)], &[[0, 1, 2]]).unwrap().value;
    let made = s.nav_add(room, &[flat(900.0, 0.0), flat(950.0, 0.0), flat(900.0, 50.0)], &[[0, 1, 2]]).unwrap();
    assert_eq!(made.unreached, 2, "two pieces are not reached from the first triangle");
    s.undo().unwrap();
    s.build_world().unwrap();
    let g = s.scene_navmeshes(room)[0].clone();
    let side = |t: usize, a: usize, b: usize| {
        (0..3).find(|e| BTreeSet::from([g.triangles[t].vertices[*e], g.triangles[t].vertices[(*e + 1) % 3]].map(usize::from)) == BTreeSet::from([a, b])).unwrap()
    };
    let (a, b) = ((nav, 0, side(0, v[1], v[2])), (nav, 2, side(2, up[0], up[2])));
    assert!(s.nav_ledge(a, b).unwrap().value);
    let g = s.scene_navmeshes(room)[0].clone();
    assert_eq!((g.triangles[0].edges[a.2], g.triangles[2].edges[b.2]), (NavEdge::Ledge { down: false }, NavEdge::Ledge { down: true }));
    assert!(!s.nav_ledge(b, a).unwrap().value);
    assert_eq!(s.scene_navmeshes(room)[0].triangles[0].edges[a.2], NavEdge::Free);

    // Saving moves the upper piece into a navmesh of its own and lists both in the NAVI, once.
    let local = s.local_id(s.active, nav).0;
    let saved = s.save(true).unwrap();
    assert!(saved.written && saved.navmeshes == 1);
    assert_eq!((live(&s), s.scene_navmeshes(room).len(), nvmi(&s).len()), (2, 2, 2));
    let piece = s.scene_navmeshes(room).into_iter().find(|m| m.form != nav).unwrap();
    assert!(piece.triangles.len() == 1 && piece.vertices.iter().all(|v| v[2] == 100.0));
    same_world(&mut s);
    let steps = s.history.labels().0.len();
    assert_eq!(s.save(true).unwrap().navmeshes, 0);
    assert_eq!(s.history.labels().0.len(), steps, "nothing to rebuild");
    // One undo puts it back; joined by nothing but a ledge, it is still a piece.
    s.undo().unwrap();
    s.build_world().unwrap();
    assert_eq!((live(&s), s.scene_navmeshes(room).len()), (3, 1));
    s.nav_ledge(a, b).unwrap();
    assert_eq!(s.save(true).unwrap().navmeshes, 1);
    let edge = |n: GlobalId, t: usize, e: usize| s.scene_navmeshes(room).into_iter().find(|m| m.form == n).unwrap().triangles[t].edges[e];
    let other = s.scene_navmeshes(room).into_iter().find(|m| m.form != nav).unwrap().form;
    assert_eq!((edge(nav, 0, a.2), edge(other, 0, b.2)), (NavEdge::Ledge { down: false }, NavEdge::Ledge { down: true }));
    s.undo().unwrap();
    s.undo().unwrap();
    s.build_world().unwrap();
    s.nav_delete(&[(nav, 2)], &[]).unwrap();
    assert!(s.save(true).unwrap().navmeshes == 0 && nvmi(&s) == [local]);
    // The last triangle takes the record away, and the next save its NVMI.
    s.build_world().unwrap();
    s.nav_delete(&[(nav, 0)], &[(nav, w[2])]).unwrap();
    assert!(s.scene_navmeshes(room).is_empty() && s.set.record(s.active, nav).is_none());
    same_world(&mut s);
    s.undo().unwrap();
    s.build_world().unwrap();
    assert_eq!(live(&s), 2);
    s.redo().unwrap();
    s.save(true).unwrap();
    assert!(nvmi(&s).is_empty());
    std::fs::remove_dir_all(&s.game).unwrap();
}

/// Deleting from the plugin's own navmesh takes the triangle out; the neighbour's transition follows the moved one.
#[test]
fn navmesh_triangle_taken_out() {
    use crate::{NavCorner::{At, New}, NavEdge};
    let mut s = navmesh_session("navmesh-out", &["A.esm"], Active::New("T.esp".into()));
    let room = GlobalId(0x840);
    let p = |x: f32, y: f32, z: f32| New([x, y, z]);
    let (nav, v) = s.nav_add(room, &[p(0.0, 0.0, 0.0), p(100.0, 0.0, 0.0), p(100.0, 100.0, 0.0), p(0.0, 100.0, 0.0), p(200.0, 0.0, 0.0)], &[[0, 1, 2], [0, 2, 3], [1, 4, 2]]).unwrap().value;
    // A second navmesh: a piece moved out of the first one, higher up.
    s.nav_add(room, &[At(nav, v[4]), p(300.0, 0.0, 90.0), p(300.0, 100.0, 90.0)], &[[0, 1, 2]]).unwrap();
    let other = s.nav_separate(&[(nav, 3)]).unwrap().value;
    let free = |s: &Session, n: GlobalId, t: usize| {
        let m = s.scene_navmeshes(room).into_iter().find(|m| m.form == n).unwrap();
        (0..3).find(|e| m.triangles[t].edges[*e] == NavEdge::Free).unwrap()
    };
    let (a, b) = ((nav, 2, free(&s, nav, 2)), (other, 0, free(&s, other, 0)));
    s.nav_ledge(a, b).unwrap();
    let leads = |s: &Session| openck_world::navmesh::geometry_of(s.set.record(s.active, other).unwrap()).unwrap().unwrap().edge_links[0].triangle;
    assert_eq!(leads(&s), 2);
    s.nav_delete(&[(nav, 0)], &[]).unwrap();
    let m = s.scene_navmeshes(room).into_iter().find(|m| m.form == nav).unwrap();
    assert_eq!((m.triangles.len(), leads(&s)), (2, 0), "the last triangle has come to the place of the first");
    assert!(m.triangles.iter().all(|t| t.live) && m.triangles[0].edges.iter().any(|e| matches!(e, NavEdge::Ledge { .. })));
    same_world(&mut s);
    s.undo().unwrap();
    s.build_world().unwrap();
    assert_eq!(leads(&s), 2);
    std::fs::remove_dir_all(&s.game).unwrap();
}

#[test]
fn navmesh_of_a_master() {
    use crate::NavCorner::New;
    let (cell, room) = (GlobalId(0x830), GlobalId(0x840));
    let mut s = navmesh_session("navmesh-master", &["A.esm"], Active::New("M.esp".into()));
    let square = |x: f32, y: f32| [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]].map(|p| New([x + p[0], y + p[1], 0.0]));
    let two = [[0, 1, 2], [0, 2, 3]];
    let (nav, _) = s.nav_add(room, &square(0.0, 0.0), &two).unwrap().value;
    let (out, _) = s.nav_add(cell, &square(13_000.0, -5_000.0), &two).unwrap().value;
    // A door in the room leading to itself: enough for a teleport.
    let door = s.place_ref(GlobalId(0x810), room, Transform { pos: [80.0, 20.0, 0.0], rot: [0.0; 3], scale: 1.0 }).unwrap();
    let mut f = s.open_form(door).unwrap();
    crate::batch::set(&mut f, b"XTEL", Some(&[&door.0.to_le_bytes()[..], &[0; 28]].concat())).unwrap();
    s.apply(&f).unwrap();
    assert!(s.save(true).unwrap().written);
    let game = s.game.clone();

    let mut s = navmesh_session("navmesh-master", &["A.esm", "M.esp"], Active::New("T.esp".into()));
    let r = s.nav_finalize(room).unwrap().value;
    assert_eq!((r.doors, r.lost_doors, r.linked), (1, 0, 0));
    let names: Vec<&str> = s.set.plugins[s.active].masters.iter().map(|m| s.set.plugins[*m].entry.name.as_str()).collect();
    assert_eq!(names, ["A.esm", "M.esp"]);
    let link = |s: &Session| {
        let r = s.set.record(s.active, door)?;
        let d = r.fields().unwrap().iter().find(|f| f.sig.0 == *b"XNDP")?.data.to_vec();
        Some((s.set.to_global(s.active, FormId(u32::from_le_bytes(d[..4].try_into().unwrap()))), d[4], d.len()))
    };
    // The triangle under the diagonal is the first.
    assert_eq!(link(&s), Some((nav, 0, 8)));
    assert!(s.scene_navmeshes(room)[0].triangles[0].door());
    same_world(&mut s);
    // Without its triangle the door has no link.
    s.nav_delete(&[(nav, 0)], &[]).unwrap();
    assert_eq!(link(&s), None);
    let e = s.nav_delete(&[(nav, 1)], &[]).unwrap_err().to_string();
    assert!(e.contains("from a master"), "{e}");
    s.build_world().unwrap();
    assert_eq!(s.scene_navmeshes(room)[0].triangles.iter().filter(|t| t.live).count(), 1);
    // An exterior navmesh: its cell and world are copied.
    s.nav_flag(&[(out, 0)], crate::NavFlag::Water).unwrap();
    assert!(s.set.record(s.active, cell).is_some());
    same_world(&mut s);
    assert!(s.nav_generate(room, &Default::default(), false).is_err() && s.nav_water(room).is_err());
    s.save(true).unwrap();
    assert_eq!(nvmi(&s).len(), 2);
    std::fs::remove_dir_all(game).unwrap();
}

/// Create Archive: what the plugin needs is collected, packed over an archive that is open, and read from it.
#[test]
fn archive_of_the_active_plugin() {
    let root = game("archive");
    let data = root.join("Data");
    let put = |rel: &str, b: &[u8]| {
        let p = data.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    };
    write_plugin(&data, "T.esp", &["A.esm"], vec![rec(b"STAT", 0x0100_0800, vec![(b"EDID", zs("S")), (b"OBND", vec![0; 12]), (b"MODL", zs("Mine\\A.nif")), (b"DNAM", vec![0; 8])])]);
    put("Meshes\\Mine\\A.nif", b"first");
    put("Meshes\\Mine\\Other.nif", b"not named");
    put("Sound\\Voice\\T.esp\\MaleNord\\a.fuz", b"voice");
    put("Sound\\Voice\\B.esm\\MaleNord\\a.fuz", b"voice of another");
    put("Seq\\T.seq", b"seq");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec![], active: Active::Existing("T.esp".into()) }).unwrap();
    let files = ["meshes\\mine\\a.nif", "seq\\t.seq", "sound\\voice\\t.esp\\malenord\\a.fuz"];
    for body in [&b"first"[..], b"second"] {
        put("Meshes\\Mine\\A.nif", body);
        // The second time the archive already holds these files: still the plugin's own.
        let n = s.needed_files().unwrap();
        assert_eq!((n.files.iter().map(String::as_str).collect::<Vec<_>>(), n.foreign.len()), (files.to_vec(), 0));
        let plan = pack::plan_files(&s.fs, "T.bsa", files).unwrap();
        let w = pack::write(&plan, &data, true).unwrap();
        assert_eq!((w.len(), w[0].files), (1, 3));
        s.reload_files().unwrap();
        assert_eq!(s.fs.sources("meshes\\mine\\a.nif").len(), 2);
        let a = openck_data::bsa::Archive::open(data.join("T.bsa")).unwrap();
        assert_eq!(a.read(a.find("meshes\\mine\\a.nif").unwrap()).unwrap(), body);
    }
    drop(s);
    let _ = std::fs::remove_dir_all(&root);
}

/// What a packed file of the plugin names may still be loose.
#[test]
fn archive_of_a_packed_plugin() {
    use openck_papyrus::pex::Pex;
    let root = game("archive-packed");
    let data = root.join("Data");
    let script = openck_papyrus::vmad::Vmad {
        version: 5,
        object_format: 2,
        scripts: vec![openck_papyrus::vmad::Script { name: b"Mine".to_vec(), ..Default::default() }],
        ..Default::default()
    };
    write_plugin(&data, "T.esp", &["A.esm"], vec![rec(b"STAT", 0x0100_0800, vec![(b"EDID", zs("S")), (b"VMAD", script.encode())])]);
    std::fs::create_dir_all(data.join("Scripts")).unwrap();
    let pex = Pex { major: 3, minor: 2, game: 1, strings: vec![b"Loose".to_vec()], ..Default::default() };
    std::fs::write(data.join("Scripts\\Mine.pex"), pex.encode()).unwrap();
    std::fs::write(data.join("Scripts\\Loose.pex"), b"script").unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec![], active: Active::Existing("T.esp".into()) }).unwrap();
    assert_eq!(s.needed_files().unwrap().files, ["scripts\\loose.pex", "scripts\\mine.pex"]);
    let plan = pack::plan_files(&s.fs, "T.bsa", ["scripts\\mine.pex"]).unwrap();
    pack::write(&plan, &data, true).unwrap();
    std::fs::remove_file(data.join("Scripts\\Mine.pex")).unwrap();
    s.reload_files().unwrap();
    assert_eq!(s.needed_files().unwrap().files, ["scripts\\loose.pex"]);
    drop(s);
    let _ = std::fs::remove_dir_all(&root);
}

/// The Object Window: the numbers that are not in the record as they are.
#[test]
fn computed_columns() {
    let root = game("computed");
    let data = root.join("Data");
    let words = |w: &[u16]| w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let ints = |w: &[i32]| w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let mut weapon = vec![0; 100];
    weapon[0x30..0x34].copy_from_slice(&0.8f32.to_le_bytes());
    // PC Level Mult of 0.6, from 12 to 50.
    let actor = |flags: u32, level: u16| [flags.to_le_bytes().to_vec(), words(&[0, 0, level, 12, 50]), vec![0; 10]].concat();
    let mut effect = vec![0; 0x98];
    effect[4..8].copy_from_slice(&2f32.to_le_bytes());
    let enchantment = |flags: i32| vec![
        (b"ENIT", ints(&[50, flags, 0, 1297, 0, 6, 0, 0, 0])),
        (b"EFID", 0x0100_0804u32.to_le_bytes().to_vec()),
        (b"EFIT", [10f32.to_le_bytes().to_vec(), vec![0; 8]].concat()),
    ];
    write_plugin(&data, "C.esm", &["A.esm"], vec![
        rec(b"ARTO", 0x0100_0800, vec![(b"OBND", words(&[0x8000, 0x8000, 0x8000, 0x7FFF, 0x7FFF, 0x7FFF]))]),
        rec(b"WEAP", 0x0100_0801, vec![(b"DNAM", weapon)]),
        rec(b"NPC_", 0x0100_0802, vec![(b"ACBS", actor(0x80, 600))]),
        rec(b"NPC_", 0x0100_0803, vec![(b"ACBS", actor(0, 7))]),
        rec(b"MGEF", 0x0100_0804, vec![(b"DATA", effect)]),
        rec(b"ENCH", 0x0100_0805, enchantment(0)),
        rec(b"ENCH", 0x0100_0806, enchantment(1)),
    ]);
    let s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["C.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let of = |id: u32, title: &str| s.column_of(GlobalId(0x0100_0800 + id), title);
    assert_eq!([of(0, "Size"), of(1, "Rate of Fire"), of(2, "Level"), of(3, "Level")], ["1", "0.8", "12", "7"]);
    assert_eq!(of(5, "Charge"), of(5, "Cost"), "counted");
    assert_eq!([of(6, "Charge"), of(6, "Cost")], ["1297", "50"], "set by hand");
    assert_ne!(of(5, "Charge"), "1297");
    let _ = std::fs::remove_dir_all(&root);
}

/// Count is of placed references, whatever else names the form is a user. A door without a lock has that of the door it
/// leads to.
#[test]
fn locks_and_counts() {
    let root = game_with_cells("locks");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    s.build_world().unwrap();
    let (chest, gate) = (GlobalId(0x810), GlobalId(0x817));
    let at = Transform { pos: [12700.0, -5000.0, 0.0], rot: [0.0; 3], scale: 1.0 };
    let [near, far, shut] = [(); 3].map(|_| s.place_ref(gate, GlobalId(0x830), at).unwrap());
    let mut put = |g: GlobalId, sig: &[u8; 4], data: Vec<u8>| {
        let mut f = s.open_form(g).unwrap();
        crate::batch::set(&mut f, sig, Some(&data)).unwrap();
        s.apply(&f).unwrap();
    };
    // The key is the chest here: any form does.
    let lock = |level: u8| [vec![level, 0, 0, 0], chest.0.to_le_bytes().to_vec(), vec![0; 12]].concat();
    put(near, b"XTEL", [&far.0.to_le_bytes()[..], &[0; 28]].concat());
    put(far, b"XLOC", lock(75));
    put(far, b"XOWN", 0x812u32.to_le_bytes().to_vec());
    put(shut, b"XLOC", lock(0));
    s.index_uses();
    assert_eq!(s.use_count(gate), Some(UseCount { count: 3, users: 0 }));
    // Three chests, one of them deleted; two locks.
    assert_eq!(s.use_count(chest), Some(UseCount { count: 3, users: 2 }));
    let t = s.report(crate::Report::Locks, None, &[]).unwrap();
    let row = |g: GlobalId| t.rows.iter().find(|r| r.form == Some(g)).unwrap().cells[2..].join("|");
    assert_eq!(row(near), "Door|IronGate|4: Expert (75)|N|Chest|Guards");
    assert_eq!(row(far), row(near));
    assert_eq!(row(shut), "Door|IronGate|1: Novice|N|Chest|");
    assert_eq!(row(GlobalId(0x833)), "Container|Chest|3: Adept (50)|Y||Guards");
    assert_eq!(row(GlobalId(0x822)), "Container|Chest|0: Unlocked|N||");
    std::fs::remove_dir_all(&root).unwrap();
}

/// A line of a scene is said by the actor of the scene, also when the actions have packages.
#[test]
fn voices_of_a_scene() {
    let root = game("scene-voices");
    let four = |x: u32| x.to_le_bytes().to_vec();
    let mut all = Vec::new();
    for (id, name) in [(0x0100_0801u32, "VoiceA"), (0x0100_0802, "VoiceB")] {
        all.push(rec(b"VTYP", id, vec![(b"EDID", zs(name)), (b"DNAM", vec![1])]));
        all.push(rec(b"NPC_", id + 2, vec![(b"ACBS", vec![0; 24]), (b"VTCK", four(id))]));
    }
    all.push(rec(b"QUST", 0x0100_0810, vec![(b"EDID", zs("Quest")), (b"ALST", four(0)), (b"ALID", zs("Who")), (b"ALUA", four(0x0100_0803)), (b"ALED", vec![])]));
    all.push(rec(b"DIAL", 0x0100_0820, vec![(b"QNAM", four(0x0100_0810)), (b"DATA", vec![0, 2, 14, 0]), (b"SNAM", b"SCEN".to_vec())]));
    all.push(rec(b"SCEN", 0x0100_0829, vec![
        (b"EDID", zs("Talk")),
        (b"ANAM", vec![1, 0]), (b"ALID", four(0)), (b"PNAM", four(0x0100_0801)), (b"ANAM", vec![]),
        (b"ANAM", vec![0, 0]), (b"ALID", four(0)), (b"DATA", four(0x0100_0820)), (b"ANAM", vec![]),
        (b"PNAM", four(0x0100_0810)),
    ]));
    let data = root.join("Data");
    write_plugin(&data, "C.esm", &["A.esm"], all);
    let mut p = Plugin::parse(std::fs::read(data.join("C.esm")).unwrap().into()).unwrap();
    let info = vec![(b"ENAM", vec![0; 4]), (b"PNAM", four(0)), (b"TRDT", vec![0; 24]), (b"NAM1", zs("Hm."))];
    p.insert_info(FormId(0x0100_0820), rec(b"INFO", 0x0100_0830, info), None).unwrap();
    std::fs::write(data.join("C.esm"), p.to_bytes()).unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["C.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let files = s.report(crate::Report::VoiceList, None, &[]).unwrap();
    assert_eq!(files.rows.iter().map(|r| r.cells[0].as_str()).collect::<Vec<_>>(), ["sound\\voice\\c.esm\\voicea\\quest__00000830_0.fuz"]);
    let lines = s.report(crate::Report::SceneLines, None, &[]).unwrap();
    assert_eq!(lines.rows[0].cells[..2], ["Quest", "Talk"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn regions() {
    use crate::region::{Area, Grass, Weather, data_kind};
    use crate::{RegionData, RegionForm, RegionPart};
    let root = game_with_cells("regions");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let land = GlobalId(0x820);
    let square = |x: f32, y: f32, n: f32| Area::new(vec![[x, y], [x + n, y], [x + n, y + n], [x, y + n]]);
    let mut f = RegionForm::new(Some(land), "Woods".into(), [10, 20, 30]);
    f.border = true;
    // The cell 3, -2 is there; 4, -2 is not and is made.
    f.areas.push(square(12400.0, -8000.0, 3500.0));
    let mut d = RegionData::new(data_kind::MAP);
    d.part = RegionPart::Map("Old Woods".into());
    f.enable(d);
    let mut d = RegionData::new(data_kind::WEATHER);
    d.part = RegionPart::Weather(Some(vec![Weather { weather: 0x810, chance: 40, global: 0 }]));
    f.enable(d);
    let mut d = RegionData::new(data_kind::GRASS);
    d.part = RegionPart::Grass(Some(vec![Grass { grass: 0x811, texture: 0x812 }, Grass { grass: 0x811, texture: 0 }]));
    f.enable(d);
    let done = s.region_save(&f).unwrap();
    assert_eq!((done.added, done.removed, done.created), (1, 0, 0));
    let got = s.region_form(done.form).unwrap();
    assert_eq!((got.edid.as_str(), got.color, got.border, got.world), ("Woods", Some([10, 20, 30]), true, Some(land)));
    assert_eq!(got.areas, f.areas);
    assert_eq!(got.data.iter().map(|d| d.kind).collect::<Vec<_>>(), f.data.iter().map(|d| d.kind).collect::<Vec<_>>());
    assert_eq!(got.data[0].part, f.data[0].part);
    assert_eq!(got.data[1].part, f.data[1].part);
    assert_eq!(got.data[2].part, f.data[2].part);
    let rows = s.region_rows();
    assert_eq!((rows.len(), rows[0].edid.as_str(), rows[0].kinds.len()), (1, "Woods", 3));

    // A second one of the same name is refused and leaves nothing.
    assert!(s.region_save(&f).is_err());
    assert_eq!(s.region_rows().len(), 1);
    let mut bad = got.clone();
    bad.areas.push(Area::new(vec![[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]]));
    assert!(s.region_save(&bad).is_err(), "a border that crosses itself");

    // Moved away: the old cell is left, a new one is made.
    let mut moved = got.clone();
    moved.areas = vec![square(20600.0, -8000.0, 3000.0)];
    moved.border = false;
    let done = s.region_save(&moved).unwrap();
    assert_eq!((done.added, done.removed, done.created), (1, 1, 1));
    assert!(!s.region_form(done.form).unwrap().border);
    s.undo().unwrap();
    assert_eq!(s.region_form(done.form).unwrap(), got);
    s.region_delete(done.form).unwrap();
    assert!(s.region_rows().is_empty());
    let cell = s.set.winner(GlobalId(0x830)).unwrap().1.fields().unwrap();
    assert!(!cell.iter().any(|f| f.sig.0 == *b"XCLR"));
    s.undo().unwrap();
    assert_eq!(s.region_form(done.form).unwrap(), got);
    s.undo().unwrap();
    assert!(s.region_rows().is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

/// The objects of a region know who placed them: they go away with "Obliterate Now", and when the region is done anew.
#[test]
fn regions_place_and_clear() {
    use crate::region::objects::{Object, flag};
    use crate::region::{Area, data_kind};
    use crate::{RegionData, RegionForm, RegionPart, region_object};
    let root = game_with_land("region-objects");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into(), "B.esp".into()], active: Active::New("T.esp".into()) }).unwrap();
    let (space, cell, chest) = (GlobalId(0x820), GlobalId(0x830), GlobalId(0x810));
    let snow = *s.forms_of(Sig(*b"LTEX")).iter().find(|g| s.editor_id(**g) == "LSnow").unwrap();
    // The left half of the cell 3, -2, away from its borders.
    let area = |x: f32| Area { falloff: 0, ..Area::new(vec![[x, -8000.0], [x + 1900.0, -8000.0], [x + 1900.0, -4300.0], [x, -4300.0]]) };
    let region = |name: &str, x: f32, rows: Vec<Object>| {
        let mut f = RegionForm::new(Some(space), name.into(), [1, 2, 3]);
        f.areas.push(area(x));
        let mut d = RegionData::new(data_kind::OBJECTS);
        d.part = RegionPart::Objects(Some(rows));
        f.enable(d);
        f
    };
    let row = |g: GlobalId| Object { density: 100.0, radius: 128, height: [-1e6, 1e6], ..region_object(g) };
    let mut painted = Object { flags: flag::PAINT, ..row(chest) };
    painted.set_color([10, 20, 30]);
    let woods = s.region_save(&region("Woods", 12400.0, vec![painted, row(snow)])).unwrap().form;
    let refs = |s: &mut Session| {
        s.build_world().unwrap();
        s.world().unwrap().refs_in(cell).into_iter().collect::<std::collections::BTreeSet<_>>()
    };
    let before = refs(&mut s);
    assert!(s.region_generated(woods).unwrap().is_empty());
    assert_eq!(s.region_obliterate(woods).unwrap(), 0);

    let made = s.region_generate(woods, 1).unwrap();
    assert!(made.len() > 10, "{}", made.len());
    assert_eq!(s.region_generated(woods).unwrap().len(), made.len());
    assert!(made.iter().all(|g| s.shown(*g).unwrap().1.fields().unwrap()[0].data[..] == 0x810u32.to_le_bytes()), "a texture is not an object");
    // The texture is the base of the quadrants where the region is, the colour is at the objects.
    let uses = s.land_uses(cell);
    assert!(uses.iter().any(|u| u.texture == snow && u.points == 289), "{uses:?}");
    assert!(uses.iter().all(|u| u.quadrant % 2 == 0), "the right half is outside: {uses:?}");
    let land = s.world().unwrap().land_of(cell).unwrap();
    let vclr = s.shown(land).unwrap().1.fields().unwrap().iter().find(|f| f.sig.0 == *b"VCLR").unwrap().data.to_vec();
    assert!(vclr.chunks(3).any(|c| c != [255; 3]) && vclr.chunks(3).any(|c| c == [255; 3]));

    // Once more: the old ones go away. A second region of the cell keeps its distance and is done with the first.
    let again = s.region_generate(woods, 1).unwrap();
    assert_eq!((again.len(), refs(&mut s).len()), (made.len(), before.len() + made.len()));
    let rocks = s.region_save(&region("Rocks", 13000.0, vec![row(chest)])).unwrap().form;
    let both = s.region_generate(rocks, 1).unwrap();
    assert!(both.len() > made.len());
    s.build_world().unwrap();
    let at: Vec<[f32; 3]> = both.iter().map(|g| s.world().unwrap().refs[g].transform.pos).collect();
    for (i, a) in at.iter().enumerate() {
        assert!(at[..i].iter().all(|b| (a[0] - b[0]).hypot(a[1] - b[1]) >= 255.5));
    }

    // Moved with "yes": the cells are done without it. The references placed by hand stay.
    let mut moved = s.region_form(rocks).unwrap();
    moved.areas = vec![area(20600.0)];
    s.region_save_clearing(&moved, 1).unwrap();
    assert_eq!(s.region_generated(woods).unwrap().len(), made.len());
    s.undo().unwrap();
    assert_eq!(s.region_generated(woods).unwrap().len(), both.len(), "one step");
    s.region_delete_clearing(rocks, 1).unwrap();
    assert_eq!(s.region_generated(woods).unwrap().len(), made.len());
    assert_eq!(s.region_obliterate(woods).unwrap(), made.len());
    assert_eq!(refs(&mut s), before);
    s.undo().unwrap();
    assert_eq!(s.region_generated(woods).unwrap().len(), made.len());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn primitives() {
    let root = game_with_cells("primitives");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let room = GlobalId(0x840);
    let at = |x: f32| Transform { pos: [x, 0.0, 0.0], rot: [0.0; 3], scale: 1.0 };
    let new = |s: &mut Session, kind, x| s.place_primitive(kind, Shape::Box, [100.0, 80.0, 50.0], room, at(x)).unwrap();
    let a = new(&mut s, PrimitiveKind::Room, 0.0);
    let b = new(&mut s, PrimitiveKind::Room, 200.0);
    same_world(&mut s);
    let subs = |s: &Session, g| s.shown(g).unwrap().1.fields().unwrap().iter().map(|f| f.sig.to_string()).collect::<Vec<_>>();
    assert_eq!(subs(&s, a), ["NAME", "XMBO", "XPRM", "DATA"]);
    assert!(s.world().unwrap().refs[&a].persistent);

    // Between two rooms the portal is fitted and linked in one step.
    let p = s.place_portal(&[a, b], room, [64.0; 3]).unwrap();
    same_world(&mut s);
    assert_eq!(subs(&s, p), ["NAME", "XPRM", "XPOD", "DATA"]);
    let rooms = |s: &Session| openck_world::rooms::Rooms::of_cell(s.world().unwrap(), &s.set, room);
    let r = rooms(&s);
    assert_eq!((r.portals[0].rooms, r.portals[0].half, r.check(&s.set)), ([Some(a), Some(b)], [80.0, 1.0, 50.0], vec![]));
    s.detach_portals(&[p, a]).unwrap();
    assert_eq!(rooms(&s).portals[0].rooms, [None, Some(b)]);
    s.link_portals(&[a, p]).unwrap();
    assert_eq!(rooms(&s).portals[0].rooms, [Some(a), Some(b)]);
    let c = new(&mut s, PrimitiveKind::Room, 400.0);
    assert!(s.link_portals(&[p, c]).is_err());

    // Joined and parted.
    assert!(s.join_rooms(&[a, b, c]).unwrap());
    assert_eq!(rooms(&s).rooms[&a].linked, [b, c]);
    assert_eq!(subs(&s, a), ["NAME", "XMBO", "XPRM", "XRMR", "XLRM", "XLRM", "DATA"]);
    assert!(!s.join_rooms(&[a, b]).unwrap());
    assert_eq!((&rooms(&s).rooms[&a].linked, &rooms(&s).rooms[&c].linked), (&vec![c], &vec![a, b]));
    assert!(!s.join_rooms(&[a, c]).unwrap());
    assert_eq!(subs(&s, a), ["NAME", "XMBO", "XPRM", "DATA"]);

    // The size goes into both places; a plane is thin; the base must be of its type.
    s.resize_primitive(a, [10.0, 20.0, 30.0], Some(at(5.0))).unwrap();
    same_world(&mut s);
    let half = |s: &Session, g| s.primitive_of(g).unwrap().half;
    assert_eq!((half(&s, a), s.world().unwrap().refs[&a].transform.pos[0]), ([10.0, 20.0, 30.0], 5.0));
    assert_eq!(s.shown(a).unwrap().1.fields().unwrap()[1].data.to_vec(), [10.0f32, 20.0, 30.0].map(f32::to_le_bytes).concat());
    let o = s.place_primitive(PrimitiveKind::Occlusion, Shape::Plane, [64.0; 3], room, at(0.0)).unwrap();
    assert_eq!(half(&s, o), [64.0, 1.0, 64.0]);
    // A sphere has one size, also when a box is made into it in the window.
    let mut f = s.open_form(o).unwrap();
    let mut d = f.bytes(b"XPRM").unwrap().to_vec();
    d[..12].copy_from_slice(&[40.0f32, 50.0, 60.0].map(f32::to_le_bytes).concat());
    d[28] = Shape::Sphere as u8;
    f.set_bytes(b"XPRM", Some(&d)).unwrap();
    s.apply(&f).unwrap();
    assert_eq!(half(&s, o), [40.0; 3]);
    s.undo().unwrap();
    let n = new(&mut s, PrimitiveKind::NavCut, 0.0);
    let cut = s.shown(n).unwrap().1.fields().unwrap();
    assert_eq!((subs(&s, n), cut[2].data.to_vec()), (["NAME", "XPRM", "XTRI", "DATA"].map(String::from).to_vec(), vec![49, 0, 0, 0]));
    s.undo().unwrap();
    assert!(s.place_primitive(PrimitiveKind::Trigger(GlobalId(0x810)), Shape::Box, [64.0; 3], room, at(0.0)).is_err());
    assert_eq!(s.undo().unwrap().as_deref(), Some("New Primitive"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn navmesh_cells() {
    use crate::{EdgeCover, NavCorner::New, NavEdge, NavTest};
    let mut s = navmesh_session("navmesh-cells", &["A.esm"], Active::New("T.esp".into()));
    let room = GlobalId(0x840);
    // An L of three squares: the way from one end to the other bends at the inner corner.
    let p = |x: f32, y: f32| New([x * 100.0, y * 100.0, 0.0]);
    let points = [p(0.0, 0.0), p(1.0, 0.0), p(2.0, 0.0), p(0.0, 1.0), p(1.0, 1.0), p(2.0, 1.0), p(1.0, 2.0), p(2.0, 2.0)];
    let (nav, _) = s.nav_add(room, &points, &[[0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4], [4, 5, 7], [4, 7, 6]]).unwrap().value;
    let test = |s: &Session, t, to| s.nav_test(&[room], t, [10.0, 90.0, 0.0], to);
    let way = test(&s, NavTest::Normal, [110.0, 190.0, 0.0]).unwrap();
    assert_eq!((way.gates.len(), way.seen.len()), (4, 6));
    assert_eq!(way.way, [[10.0, 90.0, 0.0], [100.0, 100.0, 0.0], [110.0, 190.0, 0.0]]);
    assert!(test(&s, NavTest::Normal, [50.0, 190.0, 0.0]).is_none(), "beside the mesh");
    // Nowhere to run and nothing to hide behind; one is seen from where one stands.
    assert!(test(&s, NavTest::Flee, [0.0; 3]).is_none() && test(&s, NavTest::Hide, [900.0, 0.0, 0.0]).is_none());
    assert_eq!(test(&s, NavTest::Sight, [190.0, 190.0, 0.0]).unwrap().way, [[10.0, 90.0, 0.0]]);
    let near = test(&s, NavTest::Close, [50.0, 300.0, 0.0]).unwrap();
    assert!(!near.short && near.way.last().unwrap()[1] >= 100.0, "{near:?}");
    let far = test(&s, NavTest::Close, [900.0, 200.0, 0.0]).unwrap();
    assert_eq!((far.short, far.way.last().unwrap()[0]), (true, 200.0));
    let on = test(&s, NavTest::Straight, [110.0, 190.0, 0.0]).unwrap();
    assert_eq!((on.short, on.way[1][1].round()), (true, 100.0));
    assert_eq!((s.nav_cells(None, true).unwrap(), s.nav_cells(None, false).unwrap()), (vec![room], vec![room]));

    // Cover on every free edge of a corner, the third edge turning the triangle.
    let mesh = |s: &Session, n: GlobalId| s.scene_navmeshes(room).into_iter().find(|m| m.form == n).unwrap();
    let cover = EdgeCover { height: 6, left: true, right: false };
    let free = |s: &Session| (0..6).flat_map(|t| (0..3).map(move |e| (t, e))).find(|(t, e)| mesh(s, nav).triangles[*t].edges[*e] == NavEdge::Free && s.nav_cover_of(nav, *t, *e).is_none());
    let mut put = 0;
    while let Some((t, e)) = free(&s) {
        let e = s.nav_set_cover(nav, t, e, Some(cover)).unwrap().value;
        assert_eq!(s.nav_cover_of(nav, t, e), Some(cover));
        put += 1;
        assert!(put <= 8);
    }
    let have = |s: &Session| (0..6).flat_map(|t| (0..2).map(move |e| (t, e))).filter(|(t, e)| s.nav_cover_of(nav, *t, *e).is_some()).count();
    assert_eq!((put, have(&s)), (8, 8));
    assert_eq!(s.nav_clear_cover(room, true).unwrap().value, 0, "put by hand");
    assert!(s.nav_clear_cover(room, false).unwrap().value > 0);
    assert_eq!(have(&s), 0);

    // One square into a navmesh of its own; the flag; the islands; all gone.
    let new = s.nav_separate(&[(nav, 4), (nav, 5)]).unwrap().value;
    same_world(&mut s);
    let live = |s: &Session, n| mesh(s, n).triangles.iter().filter(|t| t.live).count();
    assert_eq!((live(&s, nav), live(&s, new)), (4, 2));
    assert!(s.nav_separate(&[(new, 0), (new, 1)]).is_err());
    assert_eq!((s.nav_auto(room, true).unwrap(), s.nav_auto(room, true).unwrap(), s.is_auto(new)), (2, 0, true));
    same_world(&mut s);
    // The passes make each navmesh anew in its place.
    use crate::NavPass;
    let (was, now) = s.nav_refine(room, NavPass::Balance, 80.0).unwrap().value;
    assert!(was == 6 && now >= 12, "{was} {now}");
    same_world(&mut s);
    let meshes = s.scene_navmeshes(room);
    assert_eq!((meshes.len(), meshes.iter().all(|m| s.is_auto(m.form))), (2, true));
    assert!(s.nav_refine(room, NavPass::Balance, 1.0).is_err());
    assert_eq!(s.nav_refine(room, NavPass::Collapse, 0.0).unwrap().value.0, now);
    s.nav_add(room, &[p(5.0, 5.0), p(6.0, 5.0), p(6.0, 6.0)], &[[0, 1, 2]]).unwrap();
    assert_eq!((s.nav_islands(room).unwrap().value, s.nav_islands(room).unwrap().value), (1, 0));
    s.nav_remove(room, false).unwrap();
    assert!(s.scene_navmeshes(room).is_empty() && s.nav_remove(room, false).is_err());
    same_world(&mut s);
}

#[test]
fn other_objects() {
    use crate::Scope;
    let root = game_with_cells("replace");
    let more = vec![rec(b"CONT", 0x0100_0881, vec![(b"EDID", zs("Barrel"))]), rec(b"NPC_", 0x0100_0882, vec![(b"EDID", zs("Barmaid"))])];
    write_plugin(&root.join("Data"), "B.esp", &["A.esm"], more);
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into(), "B.esp".into()], active: Active::New("T.esp".into()) }).unwrap();
    let (chest, barrel, maid) = (GlobalId(0x810), GlobalId(0x0100_0881), GlobalId(0x0100_0882));
    let found = s.find_swaps("CH*t", "b*rel", &Scope::All).unwrap();
    assert_eq!((found.len(), found[0].old, found[0].new, found[0].wanted.as_str(), found[0].refs), (1, chest, None, "besrel", 2));
    let found = s.find_swaps("chest", "barrel", &Scope::Cell(GlobalId(0x830))).unwrap();
    assert_eq!((found[0].new, found[0].refs), (Some(barrel), 2));
    assert_eq!(s.refs_with(chest, &Scope::Refs(vec![GlobalId(0x833)])).unwrap(), 1);
    assert!(s.find_swaps("a*", "b", &Scope::All).is_err() && s.find_swaps("", "b", &Scope::All).is_err());
    assert!(s.replace_bases(&[(chest, maid)], &Scope::All).is_err());
    assert_eq!(s.replace_bases(&[(chest, barrel)], &Scope::World(GlobalId(0x820))).unwrap(), 2);
    same_world(&mut s);
    assert_eq!(s.world().unwrap().refs[&GlobalId(0x833)].base, Some(barrel));
    // The deleted one is left alone.
    assert!(s.set.record(s.active, GlobalId(0x834)).is_none());
    assert_eq!(s.replace_bases(&[(chest, barrel)], &Scope::All).unwrap(), 0);
    s.undo().unwrap();
    assert_eq!(s.replace_bases(&[(chest, barrel)], &Scope::Refs(vec![GlobalId(0x833)])).unwrap(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cells_moved() {
    use crate::region::Area;
    use crate::{CellMove, RegionForm};
    let root = game_with_land("cell-move");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let world = GlobalId(0x820);
    // A region makes the cell 5, -2.
    let mut f = RegionForm::new(Some(world), "Woods".into(), [10, 20, 30]);
    f.areas.push(Area::new(vec![[20600.0, -8000.0], [23600.0, -8000.0], [23600.0, -5000.0], [20600.0, -5000.0]]));
    s.region_save(&f).unwrap();
    let m = CellMove { world, from: [(3, -2); 2], to: (5, -2), up: 16.0, refs: true, land: true };
    assert_eq!(s.count_cells(&m).unwrap(), (2, 1));
    assert!(s.move_cells(&CellMove { to: (4, -2), ..m }).is_err(), "no such cell");
    assert!(s.move_cells(&CellMove { to: (3, -2), up: 0.0, ..m }).is_err());
    assert_eq!(s.move_cells(&m).unwrap(), (2, 1));
    same_world(&mut s);
    let w = s.world().unwrap();
    let to = w.cell_at(world, 5, -2).unwrap();
    let r = &w.refs[&GlobalId(0x833)];
    assert_eq!((r.transform.pos, r.cell), ([13000.0 + 8192.0, -5000.0, 16.0], to));
    let mut bases = Default::default();
    let height = |s: &Session, c, b: &mut _| s.scene_cell(c, b).unwrap().land.unwrap().heights[0];
    assert_eq!(height(&s, to, &mut bases), 96.0);
    assert_eq!(height(&s, GlobalId(0x830), &mut bases), 80.0, "the old one stays");
    s.undo().unwrap();
    assert!(s.build_world().unwrap().land_of(to).is_none());
    assert_eq!(s.clear_cells(&m).unwrap(), 2);
    assert_eq!(s.count_cells(&m).unwrap().0, 0);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn reports_from_files() {
    use crate::Report;
    let root = game_with_cells("read-files");
    let s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let line = "x\tA.esm\t\t\t00000833\t\t\t00000830\t1.5\t2\t3\t0\t0\t0\tToo high\r\n";
    let t = s.read_report(Report::Comments, &format!("{line}short\tline\r\n")).unwrap();
    assert_eq!((t.rows.len(), t.rows[0].form, t.rows[0].cells[3].as_str(), t.rows[0].cells[6].as_str()), (1, Some(GlobalId(0x833)), "1.5", "Too high"));
    let t = s.read_report(Report::RenderFailures, "head\n(830)\t(1.0, 2.0, 3.0)\t(0.0, 0.0, 90.0)\t123\t4\t5\t6\t7\r\n").unwrap();
    assert_eq!((t.rows[0].form, &t.rows[0].cells[1..]), (Some(GlobalId(0x830)), &["1.0, 2.0, 3.0", "0.0, 0.0, 90.0", "123", "4", "5", "7"].map(String::from)[..]));
    assert!(s.read_report(Report::Models, "").is_err());
    std::fs::remove_dir_all(root).unwrap();
}

/// What the shared parts of forms hold: the columns of each type and nothing in the columns of others.
#[test]
fn form_components() {
    use crate::Report;
    let root = game_with_cells("components");
    let id = |v: u32| v.to_le_bytes().to_vec();
    let join = |v: &[&[u8]]| v.concat();
    let mut acbs = vec![0; 24];
    for (at, x) in [(4, 5i16), (6, 6), (8, 7), (14, 100), (20, -50)] {
        acbs[at..at + 2].copy_from_slice(&x.to_le_bytes());
    }
    let sword = join(&[&id(25), &9.5f32.to_le_bytes(), &7u16.to_le_bytes()]);
    let forms = vec![
        rec(b"WEAP", 0x800, vec![(b"EDID", zs("Sword")), (b"FULL", zs("Iron Sword")), (b"MODL", zs("a.nif")), (b"DESC", zs("Sharp")), (b"DATA", sword)]),
        rec(b"FACT", 0x801, vec![(b"EDID", zs("Foes")), (b"XNAM", join(&[&id(0x0100_0801), &(-100i32).to_le_bytes(), &id(1)]))]),
        rec(b"NPC_", 0x802, vec![
            (b"EDID", zs("Someone")),
            (b"ACBS", acbs),
            (b"SNAM", join(&[&id(0x0100_0801), &[0xFF, 0, 0, 0]])),
            (b"AIDT", vec![1, 3, 50, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            (b"CNTO", join(&[&id(0x0100_0800), &id(2)])),
        ]),
        rec(b"FLOR", 0x803, vec![(b"EDID", zs("Bush")), (b"PFIG", id(0x0100_0800)), (b"PFPC", vec![10, 20, 30, 40])]),
        rec(b"FLOR", 0x804, vec![(b"EDID", zs("Bare"))]),
        rec(b"LVLI", 0x805, vec![(b"EDID", zs("Loot")), (b"LVLO", join(&[&id(4), &id(0x0100_0800), &id(3)]))]),
    ];
    write_plugin(&root.join("Data"), "C.esp", &["A.esm"], forms.into_iter().map(|mut r| { r.header.form_id.0 |= 0x0100_0000; r }).collect());
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into(), "C.esp".into()], active: Active::New("T.esp".into()) }).unwrap();
    let t = s.report(Report::Components, None, &[]).unwrap();
    assert!(t.rows.iter().all(|r| r.cells.len() == t.columns.len()));
    // The filled cells after the three names of the form.
    let row = |edid: &str| -> Vec<(&str, &str)> {
        let r = t.rows.iter().find(|r| r.cells[1] == edid).unwrap();
        t.columns.iter().zip(&r.cells).skip(3).filter(|(_, c)| !c.is_empty()).map(|(k, c)| (*k, &c[..])).collect()
    };
    assert_eq!(row("Sword"), [
        ("Attack Damage", "7"), ("Text Description", "5 characters"), ("Max Enchantment", "0"), ("Full Name", "\"Iron Sword\""), ("Model", "a.nif"),
        ("Value", "25"), ("Weight", "9.50"), ("Destructible Object", "-NONE-"),
    ]);
    assert_eq!(row("Foes"), [("Reaction To Others", "Foes -100")]);
    assert_eq!(row("Someone"), [
        ("Aggression", "1"), ("Confidence", "3"), ("Energy", "50"), ("Morality", "2"), ("Package List", "-NONE-"), ("Factions", "Foes - -1"),
        ("Level", "7"), ("Health Offset", "-50"), ("Magicka", "5"), ("Stamina", "6"), ("SpeedMult", "100"), ("Inventory", "2 Sword"),
        ("Race", "-NONE-"), ("Spell List", "-NONE-"), ("Destructible Object", "-NONE-"), ("Skin", "-NONE-"),
    ]);
    assert_eq!(row("Bush")[..5], [("Flora Ingredient", "Sword"), ("Spring Chance", "10 %"), ("Summer Chance", "20 %"), ("Fall Chance", "30 %"), ("Winter Chance", "40 %")]);
    assert_eq!(row("Bare")[1], ("Spring Chance", "NA"));
    assert_eq!(row("Loot"), [("Leveled List", "Sword - 4 (3)")]);
    // The distance of the model for far away stays only with a skin for it, as in the CK.
    let who = GlobalId(0x0100_0802);
    let far = |s: &mut Session, skin: Option<GlobalId>| {
        let mut f = s.open_form(who).unwrap();
        let mut d = vec![0; 52];
        d[44..48].copy_from_slice(&300.0f32.to_le_bytes());
        f.set_bytes(b"DNAM", Some(&d)).unwrap();
        f.set_link(b"ANAM", skin).unwrap();
        s.apply(&f).unwrap();
        let d = s.open_form(who).unwrap().bytes(b"DNAM").unwrap();
        f32::from_le_bytes(d[44..48].try_into().unwrap())
    };
    assert_eq!((far(&mut s, None), far(&mut s, Some(GlobalId(0x0100_0800)))), (0.0, 300.0));
    // Nothing that stands in the world.
    assert!(t.rows.iter().all(|r| !matches!(&r.cells[0][..], "CELL" | "WRLD" | "REFR" | "TES4")));
    std::fs::remove_dir_all(root).unwrap();
}

/// A property that is an alias is shown by its name.
#[test]
fn alias_names() {
    use openck_papyrus::vmad::{Object, Value};
    let root = game_with_cells("alias-names");
    let n = |v: u32| v.to_le_bytes().to_vec();
    let quest = rec(b"QUST", 0x0100_0800, vec![
        (b"EDID", zs("MyQuest")),
        (b"ALST", n(0)), (b"ALID", zs("Hero")), (b"ALED", vec![]),
        (b"ALLS", n(5)), (b"ALID", zs("Town")), (b"ALED", vec![]),
        (b"ALST", n(6)), (b"ALED", vec![]),
    ]);
    write_plugin(&root.join("Data"), "C.esp", &["A.esm"], vec![quest]);
    let s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into(), "C.esp".into()], active: Active::New("T.esp".into()) }).unwrap();
    let g = s.set.plugins.iter().position(|l| l.entry.name.eq_ignore_ascii_case("C.esp")).map(|p| s.set.to_global(p, FormId(0x0100_0800))).unwrap();
    let all: Vec<_> = s.quest_aliases(g).into_iter().map(|a| (a.id, a.name, a.location)).collect();
    assert_eq!(all, [(0, "Hero".into(), false), (5, "Town".into(), true), (6, String::new(), false)]);
    let names = crate::SessionNames::new(&s, None);
    let show = |alias: i16| Value::Object(Object { form: g.0, alias, unused: 0 }).to_text(&names);
    assert_eq!([show(5), show(6), show(9), show(-1)], ["alias Town (5) of MyQuest", "alias 6 of MyQuest", "alias 9 of MyQuest", "MyQuest"]);
    std::fs::remove_dir_all(root).unwrap();
}

/// A new interior, its copy with links between the references, and duplicate references.
#[test]
fn whole_cells() {
    let root = game_with_cells("whole-cells");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    s.build_world().unwrap();
    let cell = s.create(Sig(*b"CELL"), "MyRoom").unwrap();
    assert!(s.create(Sig(*b"CELL"), "myroom").is_err());
    let row = |s: &Session, g: GlobalId| s.cell_rows(None).into_iter().find(|c| c.form == g).unwrap();
    s.build_world().unwrap();
    assert_eq!((row(&s, cell).edid.as_str(), row(&s, cell).kind, row(&s, cell).state), ("MyRoom", CellKind::Interior, RowState::New));
    assert_eq!(active_field(&s, cell, b"DATA"), [[1, 0]]);
    assert_eq!(active_field(&s, cell, b"XCLL")[0].len(), 92);

    let at = |x: f32| Transform { pos: [x, 0.0, 0.0], ..Transform::default() };
    let chest = GlobalId(0x810);
    let a = s.place_ref(chest, cell, at(0.0)).unwrap();
    let b = s.place_ref(chest, cell, at(100.0)).unwrap();
    s.batch(&[a], Some(b), &BatchAction::LinkedRef { keyword: None }).unwrap();
    s.rename(b, "Target").unwrap();
    s.build_world().unwrap();

    // The copy: names, the link inside it, one undo step.
    let copy = s.duplicate_cell(cell).unwrap();
    same_world(&mut s);
    assert_eq!(row(&s, copy).edid, "MyRoomDUPLICATE001");
    let w = s.world().unwrap();
    let refs = w.refs_in(copy);
    assert_eq!(refs.len(), 2);
    let (from, to) = (refs.iter().find(|g| !w.refs[g].linked.is_empty()).unwrap(), refs.iter().find(|g| w.refs[g].linked.is_empty()).unwrap());
    assert_eq!(w.refs[from].linked[0].target, *to);
    assert!(w.refs[to].persistent && ![a, b].contains(to));
    assert_eq!(active_field(&s, *to, b"EDID"), [b"Target001\0"]);
    s.undo().unwrap();
    s.build_world().unwrap();
    assert!(s.cell_rows(None).iter().all(|c| c.form != copy));
    // A master's cell; an exterior is not copied.
    let copy = s.duplicate_cell(GlobalId(0x840)).unwrap();
    same_world(&mut s);
    assert_eq!((row(&s, copy).edid.as_str(), row(&s, copy).name.as_str()), ("RoomDUPLICATE001", "The Room"));
    assert!(s.duplicate_cell(GlobalId(0x830)).is_err());

    // Duplicates: the linked and the named one stay.
    let more: Vec<GlobalId> = [0.5, 100.5, 50.0].map(|x| s.place_ref(chest, cell, at(x)).unwrap()).to_vec();
    let d = s.delete_duplicates(cell).unwrap();
    assert_eq!(d.iter().map(|d| (d.form, d.of, d.kept)).collect::<Vec<_>>(), [(more[0], a, None), (more[1], b, None)]);
    assert_eq!(s.object_rows(cell).len(), 3);
    same_world(&mut s);
    assert!(s.delete_duplicates(cell).unwrap().is_empty());

    s.save(false).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn doors_lead_to_each_other() {
    let mut s = navmesh_session("doors", &["A.esm"], Active::New("T.esp".into()));
    let (cell, room, chest) = (GlobalId(0x830), GlobalId(0x840), GlobalId(0x833));
    let gate = s.create(Sig(*b"DOOR"), "Gate").unwrap();
    let at = |x: f32, y: f32| Transform { pos: [x, y, 0.0], rot: [0.0, 0.0, 1.0], scale: 1.0 };
    let doors = [(room, 0.0, 0.0), (cell, 13_000.0, -5_000.0), (room, 500.0, 0.0)].map(|(c, x, y)| s.place_ref(gate, c, at(x, y)).unwrap());
    let to = |s: &Session, g: GlobalId| s.open_form(g).unwrap().teleport().map(|t| (t.door.unwrap(), t.at.pos));

    let mut f = s.open_form(doors[0]).unwrap();
    assert!(s.lead_to(&mut f, Some(chest)).is_err() && s.lead_to(&mut f, Some(doors[0])).is_err());
    s.lead_to(&mut f, Some(doors[1])).unwrap();
    crate::batch::set(&mut f, b"XOWN", Some(&0x812u32.to_le_bytes())).unwrap();
    let mut other = s.open_form(doors[1]).unwrap();
    crate::batch::set(&mut other, b"XOWN", Some(&0x812u32.to_le_bytes())).unwrap();
    s.apply(&other).unwrap();
    assert_eq!(s.door_conflicts(&f), ["Ownership"]);
    s.apply(&f).unwrap();
    same_world(&mut s);
    assert_eq!(to(&s, doors[0]), Some((doors[1], [13_000.0, -5_000.0, 0.0])));
    assert_eq!(to(&s, doors[1]), Some((doors[0], [0.0; 3])));
    assert!(s.open_form(doors[1]).unwrap().bytes(b"XOWN").is_none() && s.open_form(doors[0]).unwrap().bytes(b"XOWN").is_some());
    assert!(doors[..2].iter().all(|d| s.world().unwrap().refs[d].persistent));

    // By each door stands the marker of the other one's teleport; it is moved with the references in one step.
    let marker = Transform { pos: [32.0, 0.0, 0.0], ..at(0.0, 0.0) };
    assert_eq!(s.arrival(doors[0]), Some((doors[1], at(0.0, 0.0))));
    assert!(s.move_with_arrivals(&[(doors[2], at(400.0, 0.0))], &[(doors[1], marker)]).unwrap());
    same_world(&mut s);
    assert_eq!((s.arrival(doors[0]).unwrap().1, s.world().unwrap().refs[&doors[2]].transform.pos[0]), (marker, 400.0));
    assert!(!s.move_with_arrivals(&[], &[(doors[1], marker)]).unwrap() && s.move_with_arrivals(&[], &[(doors[2], marker)]).is_err());
    s.undo().unwrap();
    assert_eq!(s.arrival(doors[0]), Some((doors[1], at(0.0, 0.0))));

    // To the third one: a place of arrival that was not moved goes along, the second door is free again.
    let mut f = s.open_form(doors[2]).unwrap();
    assert!(s.lead_to(&mut f, Some(doors[1])).is_err(), "it has a teleport");
    let mut f = s.open_form(doors[0]).unwrap();
    s.lead_to(&mut f, Some(doors[2])).unwrap();
    s.apply(&f).unwrap();
    assert_eq!((to(&s, doors[0]), to(&s, doors[1])), (Some((doors[2], [500.0, 0.0, 0.0])), None));
    // A moved one stays where it is.
    let mut t = s.open_form(doors[0]).unwrap().teleport().unwrap();
    t.at.pos[1] = 64.0;
    let mut f = s.open_form(doors[0]).unwrap();
    f.set_teleport(Some(t)).unwrap();
    s.lead_to(&mut f, Some(doors[1])).unwrap();
    assert_eq!(f.teleport().unwrap().at.pos, [500.0, 64.0, 0.0]);
    // Without a door there is no teleport on either side; one step takes all of it back.
    let mut f = s.open_form(doors[2]).unwrap();
    s.lead_to(&mut f, None).unwrap();
    s.apply(&f).unwrap();
    assert_eq!((to(&s, doors[0]), to(&s, doors[2])), (None, None));
    s.undo().unwrap();
    assert!(to(&s, doors[0]).is_some() && to(&s, doors[2]).is_some());
    // Nor is there one to a deleted door.
    s.delete_refs(&[doors[2]]).unwrap();
    same_world(&mut s);
    assert_eq!(to(&s, doors[0]), None);
    s.undo().unwrap();
    assert_eq!(to(&s, doors[0]).map(|t| t.0), Some(doors[2]));
    // A navmesh has the doors that lead somewhere; without the teleport it loses them in the same step.
    let square = [[-50.0, -50.0], [600.0, -50.0], [600.0, 50.0], [-50.0, 50.0]].map(|p| crate::NavCorner::New([p[0], p[1], 0.0]));
    let (nav, _) = s.nav_add(room, &square, &[[0, 1, 2], [0, 2, 3]]).unwrap().value;
    assert_eq!(s.nav_finalize(room).unwrap().value.doors, 2);
    let held = |s: &Session| {
        let marks = s.scene_navmeshes(room)[0].triangles.iter().filter(|t| t.door()).count();
        (marks, doors.iter().filter(|d| s.open_form(**d).unwrap().bytes(b"XNDP").is_some()).count())
    };
    let before = held(&s);
    assert!(before.0 > 0 && before.1 == 2 && s.uses(nav).iter().all(|u| u.form != doors[1]));
    let mut f = s.open_form(doors[2]).unwrap();
    s.lead_to(&mut f, None).unwrap();
    s.apply(&f).unwrap();
    same_world(&mut s);
    assert_eq!(held(&s), (0, 0));
    s.undo().unwrap();
    s.build_world().unwrap();
    assert_eq!(held(&s), before);
    s.delete_refs(&[doors[2], doors[0]]).unwrap();
    std::fs::remove_dir_all(&s.game).unwrap();
}

#[test]
fn a_random_door_has_no_teleport() {
    let mut s = navmesh_session("random-door", &["A.esm"], Active::New("T.esp".into()));
    let room = GlobalId(0x840);
    let at = Transform { pos: [0.0; 3], rot: [0.0; 3], scale: 1.0 };
    let door = s.create(Sig(*b"DOOR"), "Gate").unwrap();
    let [a, b, mark] = [0.0, 50.0, 90.0].map(|x| s.place_ref(door, room, Transform { pos: [x, 0.0, 0.0], ..at }).unwrap());
    let mut f = s.open_form(a).unwrap();
    s.lead_to(&mut f, Some(b)).unwrap();
    s.apply(&f).unwrap();
    assert_eq!(s.arrival(a).map(|x| x.0), Some(b));

    // The base starts to lead anywhere: saving a door frees both, and none can be led to.
    let mut f = s.open_form(door).unwrap();
    let l = crate::batch::list(f.value.def, b"TNAM").unwrap();
    crate::batch::push(&mut f, &l, &room.0.to_le_bytes()).unwrap();
    s.apply(&f).unwrap();
    s.build_world().unwrap();
    assert!(s.leads_anywhere(door) && s.no_teleport(b, a).is_some());
    let mut f = s.open_form(a).unwrap();
    f.set_link(b"XRTM", Some(mark)).unwrap();
    s.apply(&f).unwrap();
    let (fa, fb) = (s.open_form(a).unwrap(), s.open_form(b).unwrap());
    assert!(fa.teleport().is_none() && fb.teleport().is_none());
    assert_eq!(fa.link(b"XRTM"), Some(mark));
    assert!(s.world().unwrap().refs[&mark].persistent && s.stands_in(mark) == Some(room));
    same_world(&mut s);
    std::fs::remove_dir_all(&s.game).unwrap();
}

#[test]
fn what_others_say_about_a_reference() {
    use crate::Hold;
    let mut s = navmesh_session("holds", &["A.esm"], Active::New("T.esp".into()));
    let room = GlobalId(0x840);
    let at = Transform { pos: [0.0; 3], rot: [0.0; 3], scale: 1.0 };
    let base = |s: &mut Session, sig: &[u8; 4], name: &str| s.create(Sig(*sig), name).unwrap();
    let (pool, lamp) = (base(&mut s, b"ACTI", "Pool"), base(&mut s, b"LIGH", "Lamp"));
    let mut f = s.open_form(pool).unwrap();
    f.set_link(b"WNAM", Some(GlobalId(0x18))).unwrap();
    s.apply(&f).unwrap();
    let [water, light, thing] = [pool, lamp, GlobalId(0x810)].map(|b| s.place_ref(b, room, at).unwrap());

    assert!(s.hold(water, Hold::Light, light, true).unwrap() && !s.hold(water, Hold::Light, light, true).unwrap());
    assert!(s.hold(water, Hold::Reflection, thing, true).unwrap());
    assert!(s.hold(water, Hold::Light, thing, true).is_err(), "it is not a light");
    assert!(s.hold(thing, Hold::Reflection, light, true).is_err(), "it is not water");
    assert_eq!((s.held_by(water, Hold::Light), s.held_by(water, Hold::Reflection), s.held_by(water, Hold::Bound)), (vec![light], vec![thing], vec![]));
    same_world(&mut s);
    assert!(s.hold(water, Hold::Light, light, false).unwrap() && s.held_by(water, Hold::Light).is_empty());
    s.undo().unwrap();
    assert_eq!(s.held_by(water, Hold::Light), [light]);
    assert!(s.hold(thing, Hold::Bound, light, true).unwrap());
    assert_eq!(s.held_by(thing, Hold::Bound), [light]);
    assert!(s.hold(thing, Hold::Bound, light, false).unwrap() && s.held_by(thing, Hold::Bound).is_empty());

    // The state goes from the thing to the light: it cannot come back.
    let mut f = s.open_form(light).unwrap();
    f.set_bytes(b"XESP", Some(&[&thing.0.to_le_bytes()[..], &[0; 4]].concat())).unwrap();
    s.apply(&f).unwrap();
    assert!(s.parent_circle(thing, light) && s.parent_circle(thing, thing) && !s.parent_circle(light, thing) && !s.parent_circle(water, light));
    std::fs::remove_dir_all(&s.game).unwrap();
}

#[test]
fn a_saved_reference_follows_its_fields() {
    let mut s = navmesh_session("reference", &["A.esm"], Active::New("T.esp".into()));
    let (room, chest) = (GlobalId(0x840), GlobalId(0x833));
    let at = Transform { pos: [0.0; 3], rot: [0.0; 3], scale: 1.0 };
    let a = s.place_ref(GlobalId(0x810), room, at).unwrap();
    assert_eq!(s.loc_ref_type(a), None);
    let mut f = s.open_form(a).unwrap();
    f.set_link(b"XLRT", Some(chest)).unwrap();
    s.apply(&f).unwrap();
    assert_eq!(s.loc_ref_type(a), Some(chest));
    s.undo().unwrap();
    // The enable parent becomes persistent.
    let mut f = s.open_form(a).unwrap();
    crate::batch::set(&mut f, b"XESP", Some(&[&chest.0.to_le_bytes()[..], &[0; 4]].concat())).unwrap();
    s.apply(&f).unwrap();
    same_world(&mut s);
    assert!(s.world().unwrap().refs[&chest].persistent && !s.world().unwrap().refs[&a].persistent);
    // Where there is no cell nothing is written.
    let mut f = s.open_form(a).unwrap();
    crate::batch::set(&mut f, b"DATA", Some(&Transform { pos: [9e6, 0.0, 0.0], ..at }.data_bytes())).unwrap();
    s.apply(&f).unwrap();
    assert_eq!(s.world().unwrap().refs[&a].transform.pos[0], 9e6, "an interior has no edges");
    let out = s.place_ref(GlobalId(0x810), GlobalId(0x830), Transform { pos: [13_000.0, -5_000.0, 0.0], ..at }).unwrap();
    let mut f = s.open_form(out).unwrap();
    crate::batch::set(&mut f, b"DATA", Some(&Transform { pos: [9e6, 0.0, 0.0], ..at }.data_bytes())).unwrap();
    assert!(s.apply(&f).is_err());
    assert_eq!(s.open_form(out).unwrap().place().pos[0], 13_000.0);
    std::fs::remove_dir_all(&s.game).unwrap();
}

/// A branch made on the picture of a view stands in it with its topic; an info is led to a topic and back.
#[test]
fn branches_and_links_of_a_view() {
    let root = game("view-links");
    let mut p = Plugin { header: new_header(), entries: Vec::new() };
    p.header.header.flags.set(RecordFlags::ESM, true);
    p.insert_record(rec(b"QUST", 0x810, vec![(b"EDID", zs("Quest"))])).unwrap();
    std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let quest = GlobalId(0x810);
    let v = s.view_add(quest, "View").unwrap();
    let one = s.view_new_branch(v, "One").unwrap();
    let two = s.view_new_branch(v, "Two").unwrap();
    assert_eq!(s.view_parts(v), (vec![one, two], vec![]));
    // A name that is taken leaves nothing behind.
    assert!(s.view_new_branch(v, "Two").is_err());
    assert_eq!((s.view_parts(v).0.len(), s.forms_of(Sig(*b"DLBR")).len(), s.forms_of(Sig(*b"DIAL")).len()), (2, 2, 2));
    let topic = |s: &mut Session, n: &str| s.forms_of(Sig(*b"DIAL")).into_iter().find(|g| s.editor_id(*g) == n).unwrap();
    let (a, b) = (topic(&mut s, "OneTopic"), topic(&mut s, "TwoTopic"));
    let info = s.talk_new_info(a, None).unwrap();
    s.view_refresh(v).unwrap();
    let links = |s: &Session| {
        let (nodes, links) = view_nodes(s, quest, v);
        links.iter().map(|l| (nodes[l.0].rows[l.1].0, nodes[l.2].form)).collect::<Vec<_>>()
    };
    assert_eq!(links(&s), []);
    s.view_link(v, info, b, true).unwrap();
    s.view_link(v, info, b, true).unwrap();
    assert_eq!((links(&s), s.next_topics(&[info])), (vec![(Some(info), Some(b))], vec![b]));
    assert!(s.view_link(v, info, one, true).is_err() && s.view_link(v, a, b, true).is_err());
    // The marks of a link, and what a deletion leaves.
    let marks = |s: &Session| {
        let f = s.open_form(info).unwrap();
        (f.bytes(b"ENAM").map(|b| b[0]), f.link(b"TWAT"), f.links("Link To"))
    };
    s.view_walk_away(v, info, b, true).unwrap();
    assert_eq!(marks(&s), (Some(0x80), Some(b), vec![b]));
    s.view_link(v, info, a, true).unwrap();
    s.view_invisible(v, info, b, true).unwrap();
    assert_eq!(marks(&s), (Some(0xC0), Some(b), vec![b]));
    s.view_walk_away(v, info, b, false).unwrap();
    s.view_invisible(v, info, b, false).unwrap();
    assert_eq!(marks(&s), (Some(0), None, vec![b]));
    let more = s.view_new_info(v, a, Some(info)).unwrap();
    assert_eq!(s.infos_of(a), [info, more]);
    s.view_erase(v, more).unwrap();
    assert_eq!(s.infos_of(a), [info]);
    s.view_erase(v, two).unwrap();
    assert_eq!(s.view_parts(v).0, [one]);
    s.undo().unwrap();
    // One leads to Two: they leave together, whichever is taken; only the chosen one is deleted.
    assert_eq!((s.view_joined(v, one), s.view_joined(v, two)), (vec![one, two], vec![one, two]));
    s.view_take_joined(v, two).unwrap();
    assert_eq!((s.view_parts(v), s.forms_of(Sig(*b"DLBR")).len()), ((vec![], vec![]), 2));
    // A view without anything takes a type, and its topics are of it.
    s.view_set_kind(v, 3).unwrap();
    let combat = s.view_new_topic(v, "Fight", None, None, None).unwrap();
    assert_eq!((s.view_kind(v), s.open_form(combat).unwrap().bytes(b"DATA").unwrap()[1]), (3, 3));
    assert!(s.view_set_kind(v, 0).is_err());
    (0..3).for_each(|_| _ = s.undo().unwrap());
    s.view_erase_branch(v, two).unwrap();
    assert_eq!((s.view_parts(v).0.len(), s.forms_of(Sig(*b"DLBR"))), (0, vec![one]));
    s.undo().unwrap();
    assert_eq!(s.view_parts(v).0, [one, two]);
    s.view_link(v, info, b, false).unwrap();
    assert_eq!(links(&s), []);
    s.undo().unwrap();
    assert_eq!(links(&s), [(Some(info), Some(b))]);
    // Seven steps of marks and of the second info, the link, the picture read again, the info; then one step for the branch,
    // its topic and the view.
    for _ in 0..11 {
        s.undo().unwrap();
    }
    assert_eq!((s.view_parts(v).0, s.forms_of(Sig(*b"DIAL")).len()), (vec![one], 1));
    std::fs::remove_dir_all(&root).unwrap();
}

/// The branches of a view do not run into each other as they grow, and a plugin without masters gets one: the CK looks for
/// the picture under 01.
#[test]
fn a_view_grows() {
    let root = game_with_cells("dlvw-grows");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let quest = s.create(Sig(*b"QUST"), "OwnQuest").unwrap();
    let v = s.view_add(quest, "OwnView").unwrap();
    let one = s.view_new_branch(v, "One").unwrap();
    let two = s.view_new_branch(v, "Two").unwrap();
    let a = s.view_new_topic(v, "OneMore", Some(one), None, None).unwrap();
    s.view_new_topic(v, "OneLast", Some(one), None, None).unwrap();
    s.view_new_topic(v, "TwoMore", Some(two), None, None).unwrap();
    (0..9).for_each(|_| _ = s.view_new_info(v, a, None).unwrap());
    let (nodes, _) = view_nodes(&s, quest, v);
    let apart = |x: &[f32; 4], y: &[f32; 4]| x[1] + x[3] <= y[1] || y[1] + y[3] <= x[1] || x[0] + x[2] <= y[0] || y[0] + y[2] <= x[0];
    for kind in [true, false] {
        let all: Vec<_> = nodes.iter().filter(|n| n.branch == kind).collect();
        assert_eq!(all.len(), if kind { 2 } else { 5 });
        for (i, x) in all.iter().enumerate() {
            all[i + 1..].iter().for_each(|y| assert!(apart(&x.at, &y.at), "{} and {}: {:?} {:?}", x.title, y.title, x.at, y.at));
        }
    }
    s.save(true).unwrap();
    let files: Vec<_> = std::fs::read_dir(root.join("Data").join("DialogueViews")).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    assert!(files.len() == 1 && files[0].starts_with("01"), "{files:?}");
    std::fs::remove_dir_all(&root).unwrap();
}

/// A new master changes the number of a view: its file goes to the new name with the picture as it was, and back with undo.
#[test]
fn a_view_and_a_new_master() {
    let root = game("dlvw-master");
    let open = |active| Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into(), "B.esm".into()], active }).unwrap();
    let mut s = open(Active::New("T.esp".into()));
    let quest = s.create(Sig(*b"QUST"), "OwnQuest").unwrap();
    let v = s.view_add(quest, "OwnView").unwrap();
    let branch = s.view_new_branch(v, "One").unwrap();
    let a = s.view_new_topic(v, "OneMore", Some(branch), None, None).unwrap();
    let node = view_nodes(&s, quest, v).0.iter().position(|n| n.form == Some(a)).unwrap();
    s.view_place(v, node, [700.0, 450.0]).unwrap();
    let picture = s.view_picture(v).unwrap();
    s.save(true).unwrap();
    let files = || {
        let d = std::fs::read_dir(root.join("Data").join("DialogueViews")).unwrap();
        d.map(|f| f.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>()
    };
    let old = files();
    assert!(old.len() == 1 && old[0].starts_with("01"), "{old:?}");
    // The view is not touched in this session.
    let mut s = open(Active::Existing("T.esp".into()));
    s.placing("Master", |s| s.ensure_masters([1])).unwrap();
    assert_eq!(s.view_picture(v).unwrap().nodes, picture.nodes);
    s.save(true).unwrap();
    assert_eq!(files(), [old[0].replacen("01", "02", 1)]);
    assert_eq!(open(Active::Existing("T.esp".into())).view_picture(v).unwrap().nodes, picture.nodes);
    s.undo().unwrap();
    assert_eq!(s.view_picture(v).unwrap().nodes, picture.nodes);
    s.save(true).unwrap();
    assert_eq!(files(), old);
    std::fs::remove_dir_all(&root).unwrap();
}

/// The file of a view goes with the view when the plugin is saved, a copy of it stays; an undone deletion writes it again.
#[test]
fn file_of_a_deleted_view() {
    let root = game_with_cells("dlvw-file");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let g = s.view_add(GlobalId(0x830), "TestView").unwrap();
    s.view_refresh(g).unwrap();
    let files = || std::fs::read_dir(root.join("Data").join("DialogueViews")).map_or(0, |d| d.count());
    let copies = || std::fs::read_dir(root.join("OpenCK_backup").join("DialogueViews")).map_or(0, |d| d.count());
    s.save(true).unwrap();
    assert_eq!((files(), copies()), (1, 0));
    // By the Object Window, as any other form.
    s.delete(g).unwrap();
    assert_eq!(files(), 1);
    s.save(true).unwrap();
    assert_eq!((files(), copies()), (0, 1));
    s.undo().unwrap();
    s.save(true).unwrap();
    assert_eq!((files(), copies()), (1, 1));
}

/// Two races and what an actor of them can have on; the player's race is not playable and is a child.
fn dressed_game(tag: &str) -> Session {
    let id = |x: u32| x.to_le_bytes().to_vec();
    let race = |g, edid: &str, flags: u32, height: f32| {
        let mut data = vec![0; 164];
        data[16..20].copy_from_slice(&height.to_le_bytes());
        data[20..24].copy_from_slice(&0.5f32.to_le_bytes());
        data[32..36].copy_from_slice(&flags.to_le_bytes());
        rec(b"RACE", g, vec![(b"EDID", zs(edid)), (b"WNAM", id(0x830)), (b"DATA", data), (b"ANAM", zs("man.nif")), (b"ANAM", zs("woman.nif"))])
    };
    let addon = |g, r: u32, bits: u32, path: &str| rec(b"ARMA", g, vec![(b"BOD2", [id(bits), id(0)].concat()), (b"RNAM", id(r)), (b"MOD2", zs(path))]);
    let armor = |g, a: u32, bits: u32, rating: u32| {
        rec(b"ARMO", g, vec![(b"EDID", zs(&format!("A{g:x}"))), (b"BOD2", [id(bits), id(0)].concat()), (b"MODL", id(a)), (b"DNAM", id(rating))])
    };
    let weapon = |g: u32, kind: u8, value: u32, damage: u16| {
        let data = [&id(value)[..], &[0; 4], &damage.to_le_bytes()].concat();
        rec(b"WEAP", g, vec![(b"EDID", zs(&format!("W{g:x}"))), (b"MODL", zs(&format!("w{g:x}.nif"))), (b"DATA", data), (b"DNAM", [&[kind][..], &[0; 99]].concat())])
    };
    let ammo = |g: u32, flags: u32, damage: f32| {
        let data = [id(0), id(flags), damage.to_le_bytes().to_vec(), id(0), id(0)].concat();
        rec(b"AMMO", g, vec![(b"EDID", zs(&format!("M{g:x}"))), (b"MODL", zs(&format!("m{g:x}.nif"))), (b"DATA", data)])
    };
    let list = |g, flags: u8, all: &[u32]| {
        let entries = all.iter().map(|x| (b"LVLO", [&[1, 0, 0, 0][..], &id(*x), &[1, 0, 0, 0]].concat()));
        rec(b"LVLI", g, [(b"LVLF", vec![flags])].into_iter().chain(entries).collect())
    };
    let npc = |g: u32, race: u32, geared: u8, items: &[u32]| {
        let mut stats = vec![0; 52];
        stats[48] = geared;
        let mut f = vec![(b"EDID", zs(&format!("N{g:x}"))), (b"ACBS", vec![0; 24]), (b"RNAM", id(race))];
        f.extend(items.iter().map(|x| (b"CNTO", [id(*x), id(1)].concat())));
        f.extend([(b"DNAM", stats), (b"NAM6", 1.5f32.to_le_bytes().to_vec()), (b"NAM7", 0f32.to_le_bytes().to_vec())]);
        rec(b"NPC_", g, f)
    };
    let root = game(tag);
    write_plugin(&root.join("Data"), "D.esm", &[], vec![
        race(0x800, "Folk", 1, 2.0),
        race(0x801, "Child", 4, 1.0),
        race(0x802, "Beast", 1, 1.0),
        addon(0x810, 0x800, 4, "skin.nif"),
        addon(0x811, 0x800, 4, "mail.nif"),
        addon(0x812, 0x800, 4 | 8, "robe.nif"),
        addon(0x813, 0x800, 8, "gloves.nif"),
        addon(0x814, 0x802, 4, "saddle.nif"),
        armor(0x830, 0x810, 4, 0),
        armor(0x831, 0x811, 4, 100),
        armor(0x832, 0x812, 4 | 8, 200),
        armor(0x833, 0x813, 8, 300),
        armor(0x834, 0x814, 4, 900),
        weapon(0x840, 1, 5, 7),
        weapon(0x841, 1, 9, 7),
        weapon(0x842, 5, 0, 15),
        weapon(0x843, 6, 0, 18),
        weapon(0x844, 7, 0, 10),
        weapon(0x845, 8, 0, 99),
        weapon(0x846, 9, 0, 12),
        ammo(0x850, 4, 8.0),
        ammo(0x851, 4, 9.0),
        ammo(0x852, 0, 20.0),
        list(0x860, 0, &[0x841, 0x843]),
        list(0x861, 4, &[0x831, 0x842, 0x840]),
        rec(b"OTFT", 0x870, vec![(b"EDID", zs("Suit")), (b"INAM", [id(0x861), id(0x833)].concat())]),
        rec(b"OTFT", 0x871, vec![(b"EDID", zs("Ride")), (b"INAM", id(0x834))]),
        npc(0x880, 0x800, 1, &[0x840, 0x841, 0x860, 0x845, 0x831, 0x832, 0x834]),
        npc(0x881, 0x800, 3, &[0x842, 0x843, 0x844, 0x846, 0x850, 0x851, 0x852, 0x840]),
        npc(0x882, 0x801, 3, &[0x840]),
        npc(0x883, 0x800, 0, &[0x840]),
        npc(0x884, 0x800, 2, &[0x844, 0x840, 0x850, 0x851, 0x852]),
        npc(0x885, 0x800, 1, &[0x860]),
    ]);
    Session::open(&OpenOptions { game: root, plugins: vec!["D.esm".into()], active: Active::New("T.esp".into()) }).unwrap()
}

/// The names of the models without the folder and the end.
fn worn_by(l: &ActorLook) -> Vec<&str> {
    l.body.iter().map(|m| m.path.trim_start_matches("meshes/").trim_end_matches(".nif")).collect()
}

/// What hangs on an actor and what it has on without an outfit, as the CK chooses it.
#[test]
fn gear_of_actors() {
    let s = dressed_game("gear");
    let of = |g: u32| s.actor_look(GlobalId(g), 1).unwrap();
    // The robe is better than the mail; the saddle is not for the race. Of the swords of one damage the dearer one.
    let l = of(0x880);
    assert_eq!(worn_by(&l), ["robe", "w841"]);
    assert_eq!(l.body[1].body.as_ref().map(|b| (b.holder, &b.skeleton[..])), Some(("WeaponSword", "meshes/man.nif")));
    // The height of the actor by that of a man of the race.
    assert_eq!(l.tall, 3.0);
    // One weapon, the strongest, whatever Geared Up Weapons says; a bow comes with arrows, not with bolts.
    assert_eq!(worn_by(&of(0x881)), ["skin", "w843"]);
    let l = of(0x884);
    assert_eq!(worn_by(&l), ["skin", "w844", "m851"]);
    let holders: Vec<_> = l.body.iter().map(|m| m.body.as_ref().unwrap().holder).collect();
    assert_eq!(holders, ["", "WeaponBow", "QUIVER"]);
    assert_eq!(worn_by(&of(0x882)), ["w840"], "a child carries a weapon too, and the skin is not for it");
    assert_eq!(worn_by(&of(0x883)), ["skin", "w840"], "none is geared up");
    assert_eq!(worn_by(&of(0x885)), ["skin"], "a weapon of a leveled list is not shown");
    std::fs::remove_dir_all(&s.game).unwrap();
}

/// The picture follows a form that is not applied, and the set stays as it was.
#[test]
fn looks_of_drafts() {
    let mut s = dressed_game("drafts");
    let g = GlobalId(0x880);
    let mut f = s.open_form(g).unwrap();
    let before = f.seen();
    f.set_bytes(b"EDID", Some(b"Other\0")).unwrap();
    assert_eq!(f.seen(), before, "the name is not seen");
    f.set_bytes(b"NAM6", Some(&0.5f32.to_le_bytes())).unwrap();
    f.set_bytes(b"DOFT", Some(&0x870u32.to_le_bytes())).unwrap();
    assert_ne!(f.seen(), before);
    let l = s.with_draft(&f, |s| s.actor_look(g, 1)).unwrap();
    // The outfit instead of the best armor; the weapons in it are not worn.
    assert_eq!((worn_by(&l), l.tall), (vec!["mail", "gloves", "w841"], 1.0));
    let l = s.actor_look(g, 1).unwrap();
    assert_eq!((worn_by(&l), l.tall), (vec!["robe", "w841"], 3.0));
    assert!(s.set.laid(g).is_none());
    // A race: its height and its skin.
    let r = GlobalId(0x800);
    let mut f = s.open_form(r).unwrap();
    f.set_bytes(b"WNAM", Some(&0x833u32.to_le_bytes())).unwrap();
    assert_eq!(worn_by(&s.with_draft(&f, |s| s.race_look(r, false, 1)).unwrap()), ["gloves"]);
    let l = s.race_look(r, false, 1).unwrap();
    assert_eq!((worn_by(&l), l.tall), (vec!["skin"], 2.0));
    assert_eq!(s.race_look(r, true, 1).unwrap().tall, 0.5);
    assert!(s.race_look(g, false, 1).is_err());
    std::fs::remove_dir_all(&s.game).unwrap();
}

/// An outfit is shown on the race it is for.
#[test]
fn looks_of_outfits() {
    let mut s = dressed_game("outfits");
    let l = s.outfit_look(GlobalId(0x870), false, 1).unwrap();
    assert_eq!((worn_by(&l), l.tall), (vec!["mail", "gloves"], 2.0));
    assert_eq!(worn_by(&s.outfit_look(GlobalId(0x871), true, 1).unwrap()), ["saddle"]);
    let mut f = s.open_form(GlobalId(0x871)).unwrap();
    f.set_bytes(b"INAM", Some(&0x832u32.to_le_bytes())).unwrap();
    assert_eq!(worn_by(&s.with_draft(&f, |s| s.outfit_look(f.form, false, 1)).unwrap()), ["robe"]);
    assert!(s.outfit_look(GlobalId(0x880), false, 1).is_err());
    std::fs::remove_dir_all(&s.game).unwrap();
}

/// The body of a race has the default skin tone of its face, of its sex.
#[test]
fn tone_of_a_race() {
    let id = |x: u32| x.to_le_bytes().to_vec();
    let root = game("tone");
    let layer = |color: u32| {
        vec![(b"TINI", vec![7, 0]), (b"TINT", zs("tone.dds")), (b"TINP", vec![6, 0]), (b"TIND", id(color)), (b"TINC", id(color)), (b"TINV", 0.5f32.to_le_bytes().to_vec())]
    };
    let mut f = vec![(b"EDID", zs("Folk")), (b"WNAM", id(0x803)), (b"DATA", vec![0; 164]), (b"NAM0", vec![]), (b"MNAM", vec![])];
    f.extend(layer(0x801));
    f.extend([(b"NAM0", vec![]), (b"FNAM", vec![])]);
    f.extend(layer(0x802));
    let color = |g, rgb: [u8; 3]| rec(b"CLFM", g, vec![(b"CNAM", [&rgb[..], &[0]].concat())]);
    write_plugin(&root.join("Data"), "D.esm", &[], vec![
        rec(b"RACE", 0x800, f),
        color(0x801, [255, 0, 55]),
        color(0x802, [0, 255, 0]),
        rec(b"ARMO", 0x803, vec![(b"MODL", id(0x804))]),
        rec(b"ARMA", 0x804, vec![(b"RNAM", id(0x800)), (b"MOD2", zs("skin.nif"))]),
    ]);
    let mut s = Session::open(&OpenOptions { game: root, plugins: vec!["D.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let mut tone = |female| s.race_look(GlobalId(0x800), female, 1).unwrap().body[0].body.as_ref().unwrap().tone.unwrap().map(|x| (f32::from_bits(x) * 255.0).round());
    // Half of the colour and half of the grey.
    assert_eq!((tone(false), tone(true)), ([191.0, 63.0, 91.0], [63.0, 191.0, 63.0]));
    std::fs::remove_dir_all(&s.game).unwrap();
}

/// «Output Cell Ref Counts»: a deleted reference is not counted, a persistent one belongs to the cell it stands in.
#[test]
fn references_are_counted_by_cells() {
    let root = game_with_cells("ref-counts");
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let text = s.cell_ref_counts(GlobalId(0x820)).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let [line] = lines[..] else { panic!("{text}") };
    // No trees; the neighbours are not there.
    assert!(line.starts_with("3\t-2\t") && line.ends_with("\t2\t0\t2\t0\t2\t0"), "{text}");
    assert_eq!(s.cell_ref_counts(GlobalId(0x810)).unwrap(), "");
    let _ = std::fs::remove_dir_all(root);
}

/// A topic made on the picture: of the branch it is made at, led to from an info, or by itself.
#[test]
fn topics_of_a_view() {
    let root = game("view-topics");
    let mut p = Plugin { header: new_header(), entries: Vec::new() };
    p.header.header.flags.set(RecordFlags::ESM, true);
    p.insert_record(rec(b"QUST", 0x810, vec![(b"EDID", zs("Quest"))])).unwrap();
    std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let quest = GlobalId(0x810);
    let v = s.view_add(quest, "View").unwrap();
    let branch = s.view_new_branch(v, "One").unwrap();
    let start = s.forms_of(Sig(*b"DIAL"))[0];
    let info = s.talk_new_info(start, None).unwrap();
    let shown = |s: &Session, g: GlobalId| view_nodes(s, quest, v).0.iter().any(|n| n.form == Some(g));
    let of = |s: &Session, g: GlobalId| s.open_form(g).unwrap().link(b"BNAM");

    let a = s.view_new_topic(v, "AtBranch", Some(branch), None, None).unwrap();
    let b = s.view_new_topic(v, "AtTopic", Some(start), Some(info), None).unwrap();
    let c = s.view_new_topic(v, "Alone", None, None, None).unwrap();
    assert_eq!([of(&s, a), of(&s, b), of(&s, c)], [Some(branch), Some(branch), None]);
    assert_eq!([a, b, c].map(|g| shown(&s, g)), [true; 3]);
    assert_eq!((s.view_parts(v), s.next_topics(&[info])), ((vec![branch], vec![c]), vec![b]));
    // A name that is taken leaves nothing behind, and one step takes a topic away with its link.
    assert!(s.view_new_topic(v, "Alone", None, None, None).is_err());
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!((s.forms_of(Sig(*b"DIAL")).len(), s.next_topics(&[info]), shown(&s, a), shown(&s, b)), (2, vec![], true, false));
    std::fs::remove_dir_all(&root).unwrap();
}

/// The limit of levels is of its own for lists of actors and of items; lists of spells have none.
#[test]
fn level_limits() {
    let root = game("level-limits");
    let mut p = Plugin { header: new_header(), entries: Vec::new() };
    p.header.header.flags.set(RecordFlags::ESM, true);
    for (sig, id) in [(b"LVLI", 0x810), (b"LVLN", 0x811), (b"LVSP", 0x812)] {
        p.insert_record(rec(sig, id, vec![(b"EDID", zs(&format!("L{id}")))])).unwrap();
    }
    std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
    let s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    assert_eq!([0x810, 0x811, 0x812].map(|g| s.leveled(GlobalId(g), [7, 9]).unwrap().spread), [7, 9, 0]);
    std::fs::remove_dir_all(&root).unwrap();
}

/// The entries of a perk are written in the order of the CK, whole, whatever the order in the window.
#[test]
fn perk_entries_are_sorted() {
    let root = game("perk");
    let entry = |kind: u8, rank: u8, priority: u8, data: Vec<u8>| -> Vec<(&'static [u8; 4], Vec<u8>)> {
        vec![(b"PRKE", vec![kind, rank, priority]), (b"DATA", data), (b"PRKF", vec![])]
    };
    let mut fields: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"EDID", zs("Perk")), (b"DATA", vec![0, 0, 2, 1, 0])];
    fields.extend(entry(1, 0, 0, 0x800u32.to_le_bytes().to_vec()));
    fields.extend(entry(1, 1, 0, 0x801u32.to_le_bytes().to_vec()));
    write_plugin(&root.join("Data"), "C.esm", &["A.esm"], vec![rec(b"PERK", 0x0100_0900, fields)]);
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["C.esm".into()], active: Active::New("New.esp".into()) }).unwrap();
    let g = s.forms_of(Sig(*b"PERK"))[0];
    let entries = |s: &Session| -> Vec<(Vec<u8>, Vec<u8>)> {
        let f = s.open_form(g).unwrap().value.fields().unwrap();
        let at = |i: usize| f[i].data.to_vec();
        (0..f.len()).filter(|&i| f[i].sig.0 == *b"PRKE").map(|i| (at(i), at(i + 1))).collect()
    };
    let (first, second) = (entries(&s)[0].clone(), entries(&s)[1].clone());
    // The second entry gets the rank of the first one and a higher priority, so it goes before it.
    let mut f = s.open_form(g).unwrap();
    let list = f.list("Effects").unwrap();
    f.set_bytes_at(&[&list[..], &[1, 0]].concat(), &[1, 0, 9]).unwrap();
    assert!(s.apply(&f).unwrap());
    assert_eq!(entries(&s), [(vec![1, 0, 9], second.1), first]);
    s.undo().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// The version of a package template goes up on writing when its packages have to be synced, and only then.
#[test]
fn template_version_goes_up() {
    let root = game("template");
    let mut kind = vec![0u8; 12];
    kind[4] = 19;
    let n = |x: u32| x.to_le_bytes().to_vec();
    let fields: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"EDID", zs("Template")),
        (b"PKDT", kind),
        (b"PSDT", vec![0; 12]),
        (b"PKCU", [n(2), n(0), n(4)].concat()),
        (b"ANAM", zs("Bool")),
        (b"CNAM", vec![0]),
        (b"ANAM", zs("Bool")),
        (b"CNAM", vec![0]),
        (b"UNAM", vec![0]),
        (b"UNAM", vec![1]),
        (b"XNAM", vec![2]),
        (b"UNAM", vec![0]),
        (b"BNAM", zs("Open")),
        (b"PNAM", n(1)),
        (b"UNAM", vec![1]),
        (b"BNAM", zs("Own")),
        (b"PNAM", n(0)),
    ];
    write_plugin(&root.join("Data"), "C.esm", &["A.esm"], vec![rec(b"PACK", 0x0100_0900, fields)]);
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["C.esm".into()], active: Active::New("New.esp".into()) }).unwrap();
    let g = s.forms_of(Sig(*b"PACK"))[0];
    let mut version = |edit: &dyn Fn(&mut Form)| {
        let mut f = s.open_form(g).unwrap();
        edit(&mut f);
        assert!(s.apply(&f).unwrap());
        s.open_form(g).unwrap().package().unwrap().version
    };
    let value = |f: &mut Form, i: usize| {
        let mut p = f.package().unwrap();
        p.inputs[i].data[0].data = vec![1].into();
        f.set_package(&p).unwrap();
    };
    assert_eq!(version(&|f| value(f, 0)), 4);
    assert_eq!(version(&|f| value(f, 1)), 5);
    let interrupt = |f: &mut Form| {
        let mut b = f.bytes(b"PKDT").unwrap().to_vec();
        b[5] = 2;
        f.set_bytes(b"PKDT", Some(&b)).unwrap();
    };
    assert_eq!(version(&interrupt), 6);
    assert_eq!(version(&|f| f.set_bytes(b"EDID", Some(&zs("Other"))).unwrap()), 6);
    let _ = std::fs::remove_dir_all(&root);
}

/// A branch comes with its starting topic; a branch of a master without one takes the next new topic.
#[test]
fn new_branches_and_topics() {
    let root = game("talk");
    let quest = rec(b"QUST", 0x900, vec![(b"EDID", zs("Quest")), (b"DNAM", vec![0; 12]), (b"NEXT", vec![]), (b"ANAM", vec![0; 4])]);
    let q = 0x900u32.to_le_bytes().to_vec();
    let bare = rec(b"DLBR", 0x901, vec![(b"EDID", zs("Bare")), (b"QNAM", q), (b"TNAM", vec![0; 4]), (b"DNAM", vec![1, 0, 0, 0]), (b"SNAM", vec![0; 4])]);
    write_plugin(&root.join("Data"), "C.esm", &[], vec![quest, bare]);
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["C.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let (quest, bare) = (GlobalId(0x900), GlobalId(0x901));
    let (b, t) = s.talk_new_branch(quest, "Fresh", "FreshTopic", 0).unwrap();
    let field = |s: &Session, g, sig: &[u8; 4]| s.open_form(g).unwrap().bytes(sig).map(|x| x.to_vec());
    assert_eq!(field(&s, b, b"SNAM"), Some(t.0.to_le_bytes().to_vec()));
    assert_eq!(field(&s, t, b"BNAM"), Some(b.0.to_le_bytes().to_vec()));
    assert_eq!(field(&s, t, b"PNAM"), Some(50f32.to_le_bytes().to_vec()));
    assert_eq!((field(&s, t, b"DATA"), field(&s, t, b"SNAM")), (Some(vec![0; 4]), Some(b"CUST".to_vec())));
    // The second topic of a branch does not become its start.
    s.talk_new_topic(quest, Some(b), "Second", 0, 0).unwrap();
    assert_eq!(field(&s, b, b"SNAM"), Some(t.0.to_le_bytes().to_vec()));

    let first = s.talk_new_topic(quest, Some(bare), "First", 0, 0).unwrap();
    assert_eq!(field(&s, bare, b"SNAM"), Some(first.0.to_le_bytes().to_vec()));
    // One step for the topic and the branch.
    s.undo().unwrap();
    assert_eq!(field(&s, bare, b"SNAM"), Some(vec![0; 4]));
    let _ = std::fs::remove_dir_all(root);
}

/// An info is copied after itself and moved to another topic, its own or one of a master; the order of the rest stays.
#[test]
fn infos_are_copied_and_moved() {
    let root = game("info-move");
    let mut p = Plugin { header: new_header(), entries: Vec::new() };
    p.header.header.flags.set(RecordFlags::ESM, true);
    p.insert_record(rec(b"QUST", 0x810, vec![(b"EDID", zs("Quest"))])).unwrap();
    let topic = |id, n: &str| rec(b"DIAL", id, vec![(b"EDID", zs(n)), (b"QNAM", 0x810u32.to_le_bytes().to_vec()), (b"DATA", vec![0; 4]), (b"SNAM", b"CUST".to_vec())]);
    p.insert_record(topic(0x820, "From")).unwrap();
    p.insert_record(topic(0x821, "To")).unwrap();
    let info = |id: u32, prev: u32, edid: &str| {
        let f = vec![(b"EDID", zs(edid)), (b"ENAM", vec![2, 0, 0, 0]), (b"PNAM", prev.to_le_bytes().to_vec()), (b"CNAM", vec![0]), (b"TCLT", 0x821u32.to_le_bytes().to_vec())];
        rec(b"INFO", id, f)
    };
    for (i, prev) in [(0x830, 0), (0x831, 0x830), (0x832, 0x831)] {
        p.insert_info(FormId(0x820), info(i, prev, &format!("I{i:X}")), None).unwrap();
    }
    p.insert_info(FormId(0x821), info(0x840, 0, "Last"), None).unwrap();
    std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let g = GlobalId;
    let (from, to) = (g(0x820), g(0x821));
    assert_eq!(s.infos_of(from), [g(0x830), g(0x831), g(0x832)]);

    let copy = s.talk_copy_info(g(0x831)).unwrap();
    assert_eq!(s.infos_of(from), [g(0x830), g(0x831), copy, g(0x832)]);
    let f = s.open_form(copy).unwrap();
    assert_eq!((f.bytes(b"ENAM"), f.links("Link To"), s.editor_id(copy)), (Some(vec![2, 0, 0, 0]), vec![to], String::new()));

    s.talk_move_info(g(0x831), to).unwrap();
    assert_eq!((s.infos_of(from), s.infos_of(to)), (vec![g(0x830), copy, g(0x832)], vec![g(0x840), g(0x831)]));
    s.talk_move_info(copy, to).unwrap();
    assert_eq!((s.infos_of(from), s.infos_of(to)), (vec![g(0x830), g(0x832)], vec![g(0x840), g(0x831), copy]));
    assert!(s.talk_move_info(copy, g(0x810)).is_err());
    // Within the topic: to the beginning, after another; where it is already nothing is done.
    s.talk_put_info(copy, to, None).unwrap();
    assert_eq!(s.infos_of(to), [copy, g(0x840), g(0x831)]);
    s.talk_put_info(copy, to, Some(g(0x840))).unwrap();
    s.talk_put_info(copy, to, Some(g(0x840))).unwrap();
    assert_eq!(s.infos_of(to), [g(0x840), copy, g(0x831)]);
    assert!(s.talk_put_info(copy, to, Some(g(0x830))).is_err());
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!((s.infos_of(from), s.infos_of(to)), (vec![g(0x830), g(0x831), copy, g(0x832)], vec![g(0x840)]));
    std::fs::remove_dir_all(&root).unwrap();
}

/// Analyze Loot: a thing that lies in the cell has the state of its reference, one in a chest that of the chest's list;
/// things in different states are counted apart.
#[test]
fn state_of_the_loot() {
    let root = game("loot-state");
    let mut p = Plugin { header: new_header(), entries: Vec::new() };
    p.header.header.flags.set(RecordFlags::ESM, true);
    let four = |x: u32| x.to_le_bytes().to_vec();
    p.insert_record(rec(b"ARMO", 0x801, vec![(b"EDID", zs("Hat"))])).unwrap();
    let item = [four(0x801), four(2)].concat();
    let state = [four(0), four(0), 0.5f32.to_le_bytes().to_vec()].concat();
    p.insert_record(rec(b"CONT", 0x802, vec![(b"EDID", zs("Chest")), (b"COCT", four(2)), (b"CNTO", item.clone()), (b"COED", state), (b"CNTO", item)])).unwrap();
    p.insert_record(rec(b"ECZN", 0x803, vec![(b"EDID", zs("Zone"))])).unwrap();
    p.insert_cell(rec(b"CELL", 0x810, vec![(b"EDID", zs("Room")), (b"DATA", vec![1, 0]), (b"XEZN", four(0x803))]), None, openck_esp::CellPlace::Interior).unwrap();
    for (id, base, health) in [(0x820, 0x801, Some(0.5f32)), (0x821, 0x801, None), (0x822, 0x801, Some(3.0)), (0x823, 0x802, Some(0.25))] {
        let mut f = vec![(b"NAME", four(base))];
        f.extend(health.map(|h| (b"XHLP", h.to_le_bytes().to_vec())));
        f.push((b"DATA", vec![0; 24]));
        p.insert_ref(FormId(0x810), openck_esp::RefGroup::Temporary, rec(b"REFR", id, f)).unwrap();
    }
    std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let mut got = s.zone_loot(GlobalId(0x803), 1, &mut |_| 0).unwrap();
    got.sort_by(|a, b| a.2.total_cmp(&b.2));
    assert_eq!(got, [(GlobalId(0x801), 3, 0.5), (GlobalId(0x801), 4, 1.0)]);
    std::fs::remove_dir_all(&root).unwrap();
}

/// The index of an addon node: free, of another one, of the game's list, which a file replaces.
#[test]
fn indexes_of_addon_nodes() {
    use crate::AddonIndex::*;
    let root = game("addon");
    let mut p = Plugin { header: new_header(), entries: Vec::new() };
    p.header.header.flags.set(RecordFlags::ESM, true);
    for (id, n) in [(0x801u32, 200i32), (0x802, 201)] {
        p.insert_record(rec(b"ADDN", id, vec![(b"EDID", zs(&format!("Node{n}"))), (b"DATA", n.to_le_bytes().to_vec()), (b"DNAM", vec![0; 4])])).unwrap();
    }
    std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let g = GlobalId(0x801);
    assert_eq!([200, 201, 202, 90, 100, 91].map(|n| s.addon_index(g, n)), [Free, Used(GlobalId(0x802)), Free, Reserved, Reserved, Free]);
    std::fs::write(root.join("SkyrimReservedAddOnIndexes.txt"), "300-302\r\n").unwrap();
    assert_eq!([301, 90].map(|n| s.addon_index(g, n)), [Reserved, Free]);
    assert!(!s.is_master_particles("no.nif"));
    std::fs::remove_dir_all(&root).unwrap();
}

/// Export Quest Dialogue: topics of branches first, the last of a branch first, then by category; in a topic by voice types
/// and then by infos. `Y` is for infos that require post-processing; a file that is not found is named as an xwm.
#[test]
fn rows_of_quest_dialogue() {
    let root = game("talk-rows");
    let mut p = Plugin { header: new_header(), entries: Vec::new() };
    p.header.header.flags.set(RecordFlags::ESM, true);
    let four = |x: u32| x.to_le_bytes().to_vec();
    for (id, name) in [(0x801u32, "VoiceA"), (0x802, "VoiceB")] {
        p.insert_record(rec(b"VTYP", id, vec![(b"EDID", zs(name)), (b"DNAM", vec![1])])).unwrap();
        let acbs = vec![0; 24];
        p.insert_record(rec(b"NPC_", id + 2, vec![(b"EDID", zs(&format!("Npc{name}"))), (b"ACBS", acbs), (b"VTCK", four(id))])).unwrap();
    }
    p.insert_record(rec(b"QUST", 0x810, vec![(b"EDID", zs("Quest"))])).unwrap();
    for (id, name, category) in [(0x820u32, "Later", 7u8), (0x821, "First", 0)] {
        let f = vec![(b"EDID", zs(name)), (b"QNAM", four(0x810)), (b"DATA", vec![0, category, 0, 0]), (b"SNAM", b"CUST".to_vec())];
        p.insert_record(rec(b"DIAL", id, f)).unwrap();
    }
    p.insert_record(rec(b"DLBR", 0x828, vec![(b"EDID", zs("Branch")), (b"QNAM", four(0x810)), (b"SNAM", four(0x823))])).unwrap();
    for (id, name) in [(0x822u32, "Answer"), (0x823, "Start")] {
        let f = vec![(b"EDID", zs(name)), (b"BNAM", four(0x828)), (b"QNAM", four(0x810)), (b"DATA", vec![0; 4]), (b"SNAM", b"CUST".to_vec())];
        p.insert_record(rec(b"DIAL", id, f)).unwrap();
        let f = vec![(b"ENAM", vec![0; 4]), (b"PNAM", four(0)), (b"CNAM", vec![0]), (b"ANAM", four(0x803)), (b"TRDT", vec![0; 24]), (b"NAM1", zs("Yes.")), (b"NAM2", zs(""))];
        p.insert_info(FormId(id), rec(b"INFO", id + 0x20, f), None).unwrap();
    }
    let action = [(b"ANAM", vec![0, 0]), (b"ALID", four(0)), (b"SNAM", four(2)), (b"DATA", four(0x823)), (b"ANAM", vec![])];
    let scene = [(b"EDID", zs("Talk"))].into_iter().chain(action).chain([(b"PNAM", four(0x810))]).collect();
    p.insert_record(rec(b"SCEN", 0x829, scene)).unwrap();
    for (topic, id, prev, text, flags) in [(0x820u32, 0x830u32, 0u32, "Hm.", 0x10u8), (0x821, 0x831, 0, "One.", 0), (0x821, 0x832, 0x831, "Two.", 0)] {
        let f = vec![(b"ENAM", vec![0, flags, 0, 0]), (b"PNAM", four(prev)), (b"CNAM", vec![0]), (b"TRDT", vec![0; 24]), (b"NAM1", zs(text)), (b"NAM2", zs(""))];
        p.insert_info(FormId(topic), rec(b"INFO", id, f), None).unwrap();
    }
    std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let quest = GlobalId(0x810);
    let to = root.join("out.txt");
    assert_eq!(s.export_quest_dialogue(quest, &to).unwrap(), 8);
    let text = String::from_utf8(std::fs::read(&to).unwrap()).unwrap();
    let rows: Vec<Vec<&str>> = text.lines().skip(1).map(|l| l.split('\t').collect()).collect();
    let short: Vec<[&str; 4]> = rows.iter().map(|r| [r[11], r[5], r[20], r[22]]).collect();
    let row = |t, v, x, y| [t, v, x, y];
    assert_eq!(short, [
        row("Start", "VoiceA", "Yes.", ""),
        row("Answer", "VoiceA", "Yes.", ""),
        row("First", "VoiceA", "One.", ""),
        row("First", "VoiceA", "Two.", ""),
        row("First", "VoiceB", "One.", ""),
        row("First", "VoiceB", "Two.", ""),
        row("Later", "VoiceA", "Hm.", "Y"),
        row("Later", "VoiceB", "Hm.", "Y"),
    ]);
    assert!(rows.iter().all(|r| r[15].ends_with(".xwm") && r[16] == "File Not Found"));
    assert!(rows.iter().all(|r| r.len() == 25 && r[0] == "FFFFFFFF" && r[19].is_empty()), "a tab ends the row");
    assert_eq!([rows[0][1], rows[0][2], rows[2][2], rows[2][4]], ["NpcVoiceA", "NpcVoiceA", "--", "--"]);
    assert_eq!(rows[0][15], "Data\\Sound\\Voice\\A.esm\\VoiceA\\Quest_Start_00000843_0.xwm");
    // Export Scene Dialogue: the quest first in the name of the file, no tab at the end of a row.
    assert_eq!(s.export_scene_dialogue(quest, &[GlobalId(0x801)], &root).unwrap(), 1);
    let text = String::from_utf8(std::fs::read(root.join("SceneDialogue_QuestVoiceA.txt")).unwrap()).unwrap();
    assert_eq!(text.lines().nth(1).unwrap(), "FFFFFFFF\tQuest\tTalk\t\tVoiceA\tQuest_Start_00000843_0\tYes.\t\tNeutral 0\t\t\t2");
    std::fs::remove_dir_all(&root).unwrap();
}

/// The author and the description of the active plugin: a step of the history, written with the plugin.
#[test]
fn author_of_a_plugin() {
    let root = game("author");
    write_plugin(&root.join("Data"), "M.esm", &[], vec![keyword(0x801, "Key")]);
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["M.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    assert_eq!(s.plugin_info(), ("DEFAULT".into(), String::new(), true));
    assert!(s.set_plugin_info("Me", "What it is").unwrap() && !s.set_plugin_info("Me", "What it is").unwrap());
    let sigs = |s: &Session| s.set.plugins[s.active].plugin.header.fields().unwrap().iter().map(|f| f.sig.to_string()).collect::<Vec<_>>();
    assert_eq!(sigs(&s)[..3], ["HEDR", "CNAM", "SNAM"]);
    assert!(s.set_plugin_info("", "").unwrap());
    assert_eq!(s.plugin_info(), (String::new(), String::new(), true));
    s.undo().unwrap();
    assert_eq!(s.plugin_info(), ("Me".into(), "What it is".into(), true));
    s.save(false).unwrap();
    let mut s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["T.esp".into()], active: Active::Existing("T.esp".into()) }).unwrap();
    assert_eq!(s.plugin_info(), ("Me".into(), "What it is".into(), true));
    // A master is not changed.
    s.set.plugins[s.active].plugin.header.header.flags.set(RecordFlags::ESM, true);
    assert!(!s.plugin_info().2 && s.set_plugin_info("You", "").is_err());
    std::fs::remove_dir_all(&root).unwrap();
}
