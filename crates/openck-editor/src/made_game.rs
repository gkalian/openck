//! A game of a few records for the tests: they pass where Skyrim is not installed.

use openck_esp::{CellPlace, Field, FormId, Plugin, Record, RecordFlags, RecordHeader, RefGroup, Sig};
use openck_session::{Active, OpenOptions, Session};

/// A record with an editor ID, if it is not empty.
pub fn rec(sig: &[u8; 4], id: u32, edid: &str, fields: Vec<(&[u8; 4], Vec<u8>)>) -> Record {
    let name = (!edid.is_empty()).then(|| Field::new(Sig(*b"EDID"), [edid.as_bytes(), &[0]].concat()));
    let rest = fields.into_iter().map(|(s, d)| Field::new(Sig(*s), d));
    Record::new(RecordHeader::new(Sig(*sig), FormId(id)), name.into_iter().chain(rest).collect())
}

/// Where [`game`] puts the game of this name.
pub fn folder(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("openck-editor-{tag}-{}", std::process::id()))
}

/// A session with these records in A.esm and a new T.esp; what is placed goes to the last cell before it, an info to the
/// last topic. The folder is
/// the test's to delete.
pub fn game(tag: &str, records: Vec<Record>) -> Session {
    let mut header = rec(b"TES4", 0, "", vec![(b"HEDR", [&1.71f32.to_le_bytes()[..], &[0; 4], &0x900u32.to_le_bytes()].concat())]);
    header.header.flags.set(RecordFlags::ESM, true);
    let mut p = Plugin { header, entries: Vec::new() };
    let mut cell = FormId(0);
    let mut topic = FormId(0);
    for r in records {
        match &r.sig().0 {
            b"CELL" => {
                cell = r.header.form_id;
                p.insert_cell(r, None, CellPlace::Interior).unwrap();
            }
            b"DIAL" => {
                topic = r.header.form_id;
                p.insert_record(r).unwrap();
            }
            b"INFO" => p.insert_info(topic, r, None).unwrap(),
            b"ACHR" | b"REFR" => p.insert_ref(cell, RefGroup::Temporary, r).unwrap(),
            _ => p.insert_record(r).unwrap(),
        }
    }
    let game = folder(tag);
    std::fs::create_dir_all(game.join("Data")).unwrap();
    std::fs::write(game.join("Data").join("A.esm"), p.to_bytes()).unwrap();
    Session::open(&OpenOptions { game, plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap()
}
