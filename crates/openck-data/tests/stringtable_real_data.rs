//! All string tables from Skyrim - Interface.bsa: parsing, byte-for-byte writing. Without OPENCK_SKYRIM_DIR, SKIP.

use openck_data::bsa::Archive;
use openck_data::stringtable::{Kind, StringTable};

#[test]
fn all_vanilla_tables_roundtrip() {
    let Some(p) = openck_testdata::data_file("Skyrim - Interface.bsa") else {
        return;
    };
    let a = Archive::open(p).unwrap();
    let mut tables = 0;
    let mut strings = 0;
    for i in 0..a.files.len() {
        let name = String::from_utf8_lossy(&a.files[i].name).into_owned();
        let Some(kind) = name.rsplit('.').next().and_then(Kind::from_extension) else {
            continue;
        };
        let bytes = a.read(i).unwrap();
        let t = StringTable::parse(kind, &bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(t.to_bytes(), bytes, "{name}: запись не байт в байт");
        assert_eq!(t.iter().count(), t.len(), "{name}: не все строки читаются");
        tables += 1;
        strings += t.len();
    }
    assert_eq!(tables, 135, "ожидалось 45 × 3 таблиц");
    eprintln!("{tables} таблиц, {strings} строк — байт в байт");
}

#[test]
fn known_string() {
    let Some(p) = openck_testdata::data_file("Skyrim - Interface.bsa") else {
        return;
    };
    let a = Archive::open(p).unwrap();
    let i = a.find("strings/skyrim_english.strings").unwrap();
    let t = StringTable::parse(Kind::Strings, &a.read(i).unwrap()).unwrap();
    assert_eq!(t.get(1), Some(&b"The Ratway Vaults"[..]));
}
