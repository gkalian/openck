use super::*;

#[test]
fn whole_word() {
    assert!(contains("iron sword", "sword", true));
    assert!(!contains("ironsword", "sword", true));
    assert!(contains("ironsword sword_", "ironsword", true));
    assert!(!contains("sword_x", "sword", true));
    assert!(contains("меч, железный", "меч", true));
    assert!(!contains("мечи", "меч", true));
    assert!(contains("мечи", "меч", false));
}

#[test]
fn schema_fields() {
    let w = text_fields(openck_defs::record(*b"WEAP").unwrap());
    assert_eq!(w.get(&Sig(*b"FULL")).map(|v| v.1), Some(true));
    assert!(!w.contains_key(&Sig(*b"EDID")));
    let i = text_fields(openck_defs::record(*b"INFO").unwrap());
    assert!(i.contains_key(&Sig(*b"NAM1")), "{:?}", i.keys().collect::<Vec<_>>());
}

#[test]
fn decode() {
    assert_eq!(decode_text("Привет".as_bytes()), "Привет");
    assert_eq!(decode_text(b"caf\xe9"), "café");
}
