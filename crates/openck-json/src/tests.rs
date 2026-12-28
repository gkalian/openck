use openck_esp::{
    Entry, Field, FormId, Group, GroupHeader, GroupType, Plugin, Record, RecordHeader, Sig,
};
use serde_json::{Value as Json, json};

use crate::codec::{Codec, float_from_json, float_to_json, labels};
use crate::pretty::pretty;
use crate::{ExportOptions, Records, export, export_dir, import, import_dir};

fn codec(masters: &[&str]) -> Codec<'static> {
    Codec::new(
        masters.iter().map(|s| s.to_string()).collect(),
        "Mod.esp",
        encoding_rs::WINDOWS_1251,
        false,
    )
}

#[test]
fn form_ids() {
    let c = codec(&["Skyrim.esm", "Update.esm"]);
    for (id, text) in [
        (0x0001_2345, json!("Skyrim.esm:012345")),
        (0x0100_0800, json!("Update.esm:000800")),
        (0x0200_0D62, json!("Mod.esp:000D62")),
        (0x0500_0001, json!("0x05000001")),
        (0, Json::Null),
    ] {
        assert_eq!(c.form_to_json(id), text);
        assert_eq!(c.form_from_json(&text).unwrap(), id);
    }
    // The case of a file name does not matter; an unknown file is an error.
    assert_eq!(c.form_from_json(&json!("skyrim.ESM:000014")).unwrap(), 0x14);
    assert!(c.form_from_json(&json!("Dawnguard.esm:000014")).is_err());
    // The same name twice: written as a number, otherwise it cannot be read back.
    let d = codec(&["A.esm", "a.esm"]);
    assert_eq!(d.form_to_json(0x0100_0001), json!("0x01000001"));
}

#[test]
fn floats_keep_bits() {
    let vals = [
        0.1f32,
        1.7,
        -0.0,
        1e-7,
        f32::MAX,
        f32::MIN_POSITIVE,
        1e-45, // subnormal
        123456789.0,
        f32::NAN,
        f32::from_bits(0x7FC0_1234),
        f32::INFINITY,
    ];
    for v in vals {
        let j = float_to_json(v);
        let text = serde_json::to_string(&j).unwrap();
        let back = float_from_json(&serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(back.to_bits(), v.to_bits(), "{v} → {text}");
    }
    assert_eq!(float_to_json(1.7).to_string(), "1.7");
    assert_eq!(float_to_json(12.0).to_string(), "12.0");
}

#[test]
fn strings_by_encoding() {
    let c = codec(&[]);
    let cp1251 = b"\xcf\xf0\xe8\xe2\xe5\xf2"; // Cyrillic "Privet" ("hello")
    assert_eq!(c.str_to_json(cp1251), json!("Привет"));
    assert_eq!(c.str_from_json(&json!("Привет")).unwrap(), cp1251);
    // A character outside the encoding on import is an error, not "&#…;".
    assert!(c.str_from_json(&json!("日本")).is_err());
    let u = Codec::new(vec![], "Mod.esp", encoding_rs::UTF_8, false);
    let bad = b"\xff\xfe";
    assert_eq!(u.str_to_json(bad), json!({ "$hex": "FFFE" }));
    assert_eq!(u.str_from_json(&json!({ "$hex": "FFFE" })).unwrap(), bad);
}

#[test]
fn labels_disambiguate() {
    let l = labels(["Unused", "Value", "Unused", "", "Unused"].into_iter());
    assert_eq!(l, ["Unused", "Value", "Unused #2", "#3", "Unused #3"]);
}

#[test]
fn pretty_inlines_short_values() {
    let v = json!({ "fields": [{ "EDID": "Sword" }, { "OBND": { "X": 0, "Y": 0 } }] });
    assert_eq!(
        pretty(&v, ""),
        "{ \"fields\": [{ \"EDID\": \"Sword\" }, { \"OBND\": { \"X\": 0, \"Y\": 0 } }] }"
    );
    let long = json!({ "a": "x".repeat(120), "b": [] });
    assert_eq!(
        pretty(&long, ""),
        format!("{{\n  \"a\": \"{}\",\n  \"b\": []\n}}", "x".repeat(120))
    );
}

fn rec(sig: &[u8; 4], id: u32, fields: Vec<(&[u8; 4], &[u8])>) -> Record {
    Record::new(
        RecordHeader::new(Sig::new(sig), FormId(id)),
        fields
            .into_iter()
            .map(|(s, d)| Field::new(Sig::new(s), d.to_vec()))
            .collect(),
    )
}

/// TES4 with master Skyrim.esm and two own records: KYWD and GLOB.
fn tiny() -> Plugin {
    let mut hedr = 1.71f32.to_le_bytes().to_vec();
    hedr.extend_from_slice(&2u32.to_le_bytes());
    hedr.extend_from_slice(&0x802u32.to_le_bytes());
    let header = rec(
        b"TES4",
        0,
        vec![
            (b"HEDR", &hedr),
            (b"CNAM", b"me\0"),
            (b"MAST", b"Skyrim.esm\0"),
            (b"DATA", &[0; 8]),
        ],
    );
    let kw = rec(
        b"KYWD",
        0x0100_0800,
        vec![(b"EDID", b"MyKeyword\0"), (b"CNAM", &[1, 2, 3, 0])],
    );
    let gl = rec(
        b"GLOB",
        0x0100_0801,
        vec![
            (b"EDID", b"MyGlobal\0"),
            (b"FNAM", b"f"),
            (b"FLTV", &2.5f32.to_le_bytes()),
        ],
    );
    let group = |sig: &[u8; 4], r: Record| {
        Entry::Group(Group {
            header: GroupHeader::new(*sig, GroupType::Top),
            entries: vec![Entry::Record(r)],
        })
    };
    Plugin {
        header,
        entries: vec![group(b"KYWD", kw), group(b"GLOB", gl)],
    }
}

#[test]
fn document_roundtrip_and_edit() {
    let p = tiny();
    let bytes = p.to_bytes();
    let mut out = Vec::new();
    let rep = export(&p, &ExportOptions::new("Mod.esp"), &mut out).unwrap();
    assert_eq!((rep.stats.records, rep.stats.raw_bodies), (2, 0));
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("\"formId\": \"Mod.esp:000800\""), "{text}");
    assert!(text.contains("{ \"FLTV\": 2.5 }"), "{text}");
    assert_eq!(import(text.as_bytes()).unwrap().to_bytes(), bytes);
    // Editing a value in the text changes exactly those bytes.
    let edited = import(
        text.replace("{ \"FLTV\": 2.5 }", "{ \"FLTV\": 7.0 }")
            .as_bytes(),
    )
    .unwrap();
    let g = edited.records()[1].fields().unwrap();
    assert_eq!(g[2].data.as_ref(), 7.0f32.to_le_bytes());
    // The error points to the record and the field.
    let e = import(
        text.replace("{ \"FLTV\": 2.5 }", "{ \"FLTV\": \"x\" }")
            .as_bytes(),
    )
    .unwrap_err();
    assert!(e.to_string().contains("GLOB Mod.esp:000801"), "{e}");
}

#[test]
fn record_api_roundtrip() {
    let p = tiny();
    let recs = Records::new(&p, &ExportOptions::new("Mod.esp"));
    for r in p.records() {
        let (j, s) = recs.to_json(r);
        assert_eq!(s.raw_bodies, 0);
        let back = recs.from_json(&j).unwrap();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        r.write(&mut a);
        back.write(&mut b);
        assert_eq!(a, b);
    }
}

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("openck-json-unit-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    p
}

#[test]
fn dir_roundtrip_new_record_and_sync() {
    let p = tiny();
    let dir = tmp("dir");
    let opts = ExportOptions::new("Mod.esp");
    let first = export_dir(&p, &opts, &dir).unwrap();
    assert_eq!(first.written, 3);
    assert!(dir.join("KYWD/MyKeyword.json").is_file());
    assert_eq!(import_dir(&dir).unwrap().plugin.to_bytes(), p.to_bytes());

    // A new record is just a new file: it goes to the end of its top group.
    std::fs::write(
        dir.join("KYWD/Second.json"),
        r#"{ "type": "KYWD", "formId": "Mod.esp:000802", "fields": [{ "EDID": "Second" }] }"#,
    )
    .unwrap();
    let back = import_dir(&dir).unwrap();
    assert_eq!(back.added, ["KYWD/Second.json"]);
    assert_eq!(back.plugin.records()[1].form_id(), FormId(0x0100_0802));

    // Exporting the original plugin again removes the extra file and leaves the others alone.
    std::fs::write(dir.join("README.md"), "мой файл").unwrap();
    let again = export_dir(&p, &opts, &dir).unwrap();
    assert_eq!((again.written, again.unchanged, again.removed), (0, 3, 1));
    assert!(dir.join("README.md").is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn dir_refuses_foreign_folder() {
    let dir = tmp("foreign");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    assert!(export_dir(&tiny(), &ExportOptions::new("Mod.esp"), &dir).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}
