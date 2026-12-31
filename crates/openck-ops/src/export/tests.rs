use bytes::Bytes;
use openck_esp::{Field, FormId, Plugin, Record, RecordHeader, Sig};
use openck_plugins::{LoadEntry, PluginSet, Slot};

use super::*;

fn rec(sig: &[u8; 4], id: u32, fields: &[(&[u8; 4], &[u8])]) -> Record {
    let f = fields.iter().map(|(s, d)| Field::new(Sig(**s), d.to_vec())).collect();
    Record::new(RecordHeader::new(Sig(*sig), FormId(id)), f)
}

fn set(records: Vec<Record>) -> PluginSet {
    let mut b = Vec::new();
    rec(b"TES4", 0, &[]).write(&mut b);
    let mut p = Plugin::parse(Bytes::from(b)).unwrap();
    for r in records {
        p.insert_record(r).unwrap();
    }
    let e = LoadEntry { name: "A.esm".into(), master: true, light: false, masters: vec![], slot: Slot::Full(0) };
    PluginSet::from_plugins(vec![(e, p)]).unwrap()
}

fn run(s: &PluginSet, t: Table) -> String {
    String::from_utf8(table(s, &|_, _, _, _| None, t).unwrap()).unwrap()
}

#[test]
fn tables_as_the_ck_writes_them() {
    let mut acbs = [0u8; 24];
    acbs[18] = 1;
    let s = set(vec![
        rec(b"FACT", 0x800, &[(b"EDID", b"F\0"), (b"FULL", b"The \"Guild\"\0"), (b"RNAM", &[7, 0, 0, 0]), (b"MNAM", b"Boy\0"), (b"FNAM", b"Girl\0"), (b"RNAM", &[9, 0, 0, 0]), (b"MNAM", b"Man\0")]),
        rec(b"AMMO", 0x801, &[(b"EDID", b"Arrow\0"), (b"DESC", b"a\tb\r\nc\0")]),
        rec(b"GMST", 0x802, &[(b"EDID", b"sHello\0"), (b"DATA", b"Hi\0")]),
        rec(b"GMST", 0x803, &[(b"EDID", b"fSpeed\0"), (b"DATA", &[0; 4])]),
        rec(b"QUST", 0x804, &[(b"EDID", b"Q\0"), (b"QOBJ", &[10, 0]), (b"NNAM", b"Go\0")]),
        rec(b"VTYP", 0x805, &[(b"EDID", b"Voice\0")]),
        rec(b"NPC_", 0x806, &[(b"EDID", b"N\0"), (b"VTCK", &[5, 8, 0, 0])]),
        rec(b"NPC_", 0x807, &[(b"EDID", b"Templated\0"), (b"ACBS", &acbs)]),
        rec(b"DIAL", 0x808, &[(b"EDID", b"T\0"), (b"FULL", b"Topic\0")]),
        rec(b"BPTD", 0x809, &[(b"EDID", b"B\0"), (b"BPTN", b"Head\0")]),
    ]);
    assert_eq!(run(&s, Table::Names), "FormID: 00000800\tF\tFACT\t \tThe [QUOTE]Guild[QUOTE]\r\n");
    assert_eq!(run(&s, Table::FactionRanks), "FormID: 00000800\tF\t0\t0\tBoy\r\nFormID: 00000800\tF\t0\t1\tGirl\r\nFormID: 00000800\tF\t1\t0\tMan\r\n");
    assert_eq!(run(&s, Table::Ammo), "FormID: 00000801\tArrow\t\r\n");
    assert_eq!(run(&s, Table::Descriptions), "FormID: 00000801\tArrow\t0\ta[TAB]b[CRLF]c\r\n");
    assert_eq!(run(&s, Table::GameSettings), "sHello\tHi\r\n");
    assert_eq!(run(&s, Table::QuestObjectives), "FormID: 00000804\tQ\t10\tGo\r\n");
    assert_eq!(run(&s, Table::Actors), "FormID: 00000806\tN\tVoice\t--\r\n");
    assert_eq!(run(&s, Table::Topics), "FormID: 00000808\tT\tInfoID: --------\tTopic\r\n");
    assert_eq!(run(&s, Table::BodyParts), "FormID: 00000809\tB\r\nHead\0\r\n");
}

#[test]
fn books_and_messages() {
    let s = set(vec![
        rec(b"BOOK", 0x800, &[(b"EDID", b"Bk\0"), (b"DESC", b"\"Text\"\0")]),
        rec(b"BOOK", 0x801, &[(b"EDID", b"Empty\0"), (b"DESC", b"\0")]),
        rec(b"MESG", 0x802, &[(b"EDID", b"M\0"), (b"DESC", b"Sure?\0"), (b"ITXT", b"Yes\0"), (b"ITXT", b"No\0")]),
    ]);
    let b = texts(&s, &|_, _, _, _| None, Texts::Books).unwrap();
    assert_eq!((b.files, b.full), (vec![("Bk".to_string(), b"\"Text\"".to_vec())], b"\"Text\"\r\n\r\n".to_vec()));
    let m = texts(&s, &|_, _, _, _| None, Texts::Messages).unwrap();
    assert_eq!(m.files, [("M".to_string(), b"Sure?\r\n---\r\nYes\r\nNo\r\n".to_vec())]);
}
