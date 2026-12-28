use bytes::Bytes;
use encoding_rs::{UTF_8, WINDOWS_1251, WINDOWS_1252};
use openck_esp::{Field, FormId, Plugin, Record, RecordHeader, Sig};
use openck_history::History;

use crate::*;

fn rec(sig: &[u8; 4], id: u32, fields: &[(&[u8; 4], &[u8])]) -> Record {
    let f = fields.iter().map(|(s, d)| Field::new(Sig(**s), d.to_vec())).collect();
    Record::new(RecordHeader::new(Sig(*sig), FormId(id)), f)
}

fn plugin() -> Plugin {
    let mut b = Vec::new();
    rec(b"TES4", 0, &[]).write(&mut b);
    let mut p = Plugin::parse(Bytes::from(b)).unwrap();
    for r in [
        rec(b"WEAP", 0x800, &[(b"EDID", b"Sword\0"), (b"FULL", b"Iron Sword\0"), (b"DESC", b"\0")]),
        rec(b"BOOK", 0x801, &[(b"EDID", b"Book\0"), (b"DESC", b"<p>One\r\nTwo & 3</p>\0")]),
        rec(b"GMST", 0x802, &[(b"EDID", b"sOk\0"), (b"DATA", b"Ok\0")]),
        rec(b"GMST", 0x803, &[(b"EDID", b"fOk\0"), (b"DATA", &[0, 0, 128, 63])]),
        rec(
            b"PERK",
            0x804,
            &[(b"EPFT", &[7]), (b"EPFD", b"Use\0"), (b"EPFT", &[1]), (b"EPFD", &[0, 0, 0, 0])],
        ),
        rec(b"MISC", 0x805, &[(b"FULL", b"Iron Sword\0")]),
        rec(
            b"QUST",
            0x806,
            &[
                (b"EDID", b"Q\0"),
                (b"CNAM", b"First\0"),
                (b"CNAM", b"Second\0"),
                (b"QOBJ", &[1, 0]),
                (b"NNAM", b"Goal\0"),
                (b"NNAM", b"not a goal\0"),
            ],
        ),
    ] {
        p.insert_record(r).unwrap();
    }
    p
}

fn at(units: &mut [Unit], source: &str, dest: &str) {
    units.iter_mut().filter(|u| u.source == source).for_each(|u| u.dest = dest.into());
}

#[test]
fn extract_apply_undo() {
    let mut p = plugin();
    let before = p.to_bytes();
    let mut units = extract(&p, None, WINDOWS_1252).unwrap();
    let texts: Vec<_> = units.iter().map(|u| u.source.as_str()).collect();
    for t in ["Iron Sword", "<p>One\r\nTwo & 3</p>", "Ok", "Use", "First", "Second"] {
        assert!(texts.contains(&t), "{t}");
    }
    assert!(texts.contains(&"Goal"));
    assert_eq!(units.len(), 8);
    at(&mut units, "Iron Sword", "Железный меч");
    at(&mut units, "Second", "Второе");
    let mut h = History::new();
    let r = apply(&mut p, &mut h, &units, WINDOWS_1252, WINDOWS_1251).unwrap();
    assert_eq!((r.changed, r.stale.len(), r.missing.len()), (3, 0, 0));
    let again = extract(&p, None, WINDOWS_1251).unwrap();
    assert!(again.iter().any(|u| u.source == "Второе" && u.place.index == 1));
    // Applying again changes nothing and does not complain.
    let r = apply(&mut p, &mut h, &units, WINDOWS_1251, WINDOWS_1251).unwrap();
    assert_eq!(r, Report::default());
    h.undo(&mut p);
    assert_eq!(p.to_bytes(), before);
    at(&mut units, "First", "名前");
    assert!(matches!(
        apply(&mut p, &mut h, &units, WINDOWS_1252, WINDOWS_1251),
        Err(Error::Encoding(..))
    ));
    assert_eq!(p.to_bytes(), before);
    assert_eq!(apply(&mut p, &mut h, &units, WINDOWS_1252, UTF_8).unwrap().changed, 4);
}

#[test]
fn stale_and_missing() {
    let mut p = plugin();
    let mut units = extract(&p, None, WINDOWS_1252).unwrap();
    units.retain(|u| u.source == "First" || u.source == "Ok");
    units.iter_mut().for_each(|u| u.dest = "x".into());
    units[0].source = "old text".into();
    units[1].place.form = FormId(0x999);
    let r = apply(&mut p, &mut History::new(), &units, WINDOWS_1252, UTF_8).unwrap();
    assert_eq!((r.changed, r.stale.len(), r.missing.len()), (0, 1, 1));
}

#[test]
fn json_and_xml() {
    let p = plugin();
    let units = extract(&p, None, WINDOWS_1252).unwrap();
    let mut done = units.clone();
    at(&mut done, "<p>One\r\nTwo & 3</p>", "<p>Раз\r\nДва & 3</p>");
    at(&mut done, "Second", "Второе &amp; \"точка\"");
    let file = json::File {
        plugin: "A.esp".into(),
        source_language: "english".into(),
        dest_language: "russian".into(),
        strings: done.clone(),
    };
    assert_eq!(json::read(&json::write(&file).unwrap()).unwrap(), file);
    assert!(json::read("{\"plugin\":1}").is_err());

    let x = xml::write("A.esp", "english", "russian", &done);
    let mut back = units.clone();
    assert!(xml::read(&x, &mut back).unwrap().is_empty());
    assert_eq!(back, done);
    // The program lost CR and added a foreign string.
    let lf = x.replace("&#13;", "").replace("</Content>", "<String List=\"0\"><EDID>No</EDID><REC>WEAP:FULL</REC><Source>a</Source><Dest>b</Dest></String></Content>");
    let mut back = units.clone();
    let unknown = xml::read(&lf, &mut back).unwrap();
    assert_eq!((unknown.len(), unknown[0].edid.as_str()), (1, "No"));
    assert_eq!(back, done);
    for n in (0..x.len()).filter(|n| x.is_char_boundary(*n)) {
        let _ = xml::read(&x[..n], &mut units.clone());
    }
}

#[test]
fn checks() {
    let u = |s: &str, d: &str| Unit {
        place: Place {
            form: FormId(1),
            sig: Sig(*b"WEAP"),
            field: Sig(*b"FULL"),
            index: 0,
        },
        edid: String::new(),
        source: s.into(),
        dest: d.into(),
        id: None,
    };
    let c = |s, d| check(&u(s, d), WINDOWS_1251);
    assert_eq!(c("a", ""), [Problem::Untranslated]);
    assert_eq!(c("a", "a"), [Problem::Same]);
    assert_eq!(c("Hi <Alias=Hero> 50% of", "Привет <Alias=Hero> 50% от"), []);
    assert_eq!(c("Kill %d of <mag>", "Убить %d из <mag>"), []);
    assert!(matches!(&c("Hi <Alias=Hero>", "Привет <Алиас>")[..], [Problem::Tags { lost, extra }] if lost.len() == 1 && extra.len() == 1));
    assert_eq!(c("a ", "б"), [Problem::EdgeSpaces]);
    assert_eq!(c("a\r\nb", "а\nб"), [Problem::LineBreaks]);
    assert_eq!(c("a", "名"), [Problem::Encoding]);
    assert_eq!(c("100%", "ж%"), []);
}

#[test]
fn memory() {
    let mut units = extract(&plugin(), None, WINDOWS_1252).unwrap();
    let mut m = Memory::default();
    let mut known = units.clone();
    at(&mut known, "Iron Sword", "Меч");
    known.iter_mut().filter(|u| u.place.sig == Sig(*b"MISC")).for_each(|u| u.dest = "Меч (хлам)".into());
    m.add(&known);
    assert_eq!(m.fill(&mut units), 2);
    let get = |s: &[u8; 4]| units.iter().find(|u| u.place.sig == Sig(*s)).unwrap().dest.clone();
    assert_eq!((get(b"WEAP"), get(b"MISC")), ("Меч".into(), "Меч (хлам)".into()));
    let mut other = units[0].clone();
    other.place.sig = Sig(*b"ARMO");
    other.source = "Iron Sword".into();
    assert_eq!(m.get(&other), None);
}
