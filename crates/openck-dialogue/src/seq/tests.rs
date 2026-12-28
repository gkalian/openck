use super::*;

use openck_esp::{Field, Record, RecordHeader};

fn header(masters: &[&str]) -> Record {
    let mut hedr = Vec::new();
    hedr.extend_from_slice(&1.7f32.to_le_bytes());
    hedr.extend_from_slice(&0u32.to_le_bytes());
    hedr.extend_from_slice(&0x900u32.to_le_bytes());
    let mut f = vec![Field::new(Sig(*b"HEDR"), hedr)];
    for m in masters {
        let mut z = m.as_bytes().to_vec();
        z.push(0);
        f.push(Field::new(Sig(*b"MAST"), z));
        f.push(Field::new(Sig(*b"DATA"), vec![0; 8]));
    }
    Record::new(RecordHeader::new(Sig(*b"TES4"), FormId(0)), f)
}

fn quest(id: u32, flags: u16, deleted: bool) -> Record {
    let mut dnam = flags.to_le_bytes().to_vec();
    dnam.extend_from_slice(&[0; 10]);
    let mut r = Record::new(
        RecordHeader::new(QUST, FormId(id)),
        vec![Field::new(DNAM, dnam)],
    );
    r.header.flags.set(RecordFlags::DELETED, deleted);
    r
}

fn plugin(records: Vec<Record>) -> Plugin {
    let mut p = Plugin {
        header: header(&["Skyrim.esm"]),
        entries: Vec::new(),
    };
    for r in records {
        p.insert_record(r).unwrap();
    }
    p
}

#[test]
fn own_sge_in_file_order() {
    let p = plugin(vec![
        quest(0x0100_0900, 0x0111, false),
        quest(0x0100_0800, 0x0011, false), // own, file order, not by number
        quest(0x0100_0A00, 0x0101, false), // only bit 0x0001: the CK does not take it
        quest(0x0100_0C00, 0x0010, false), // only bit 0x0010: taken
        quest(0x0000_1234, 0x0011, false), // an override of a master's quest
        quest(0x0100_0B00, 0x0011, true),  // deleted
    ]);
    let ids = quests(&p).unwrap();
    assert_eq!(ids, [FormId(0x0100_0900), FormId(0x0100_0800), FormId(0x0100_0C00)]);
    let b = encode(&ids);
    assert_eq!(b, [0x00, 0x09, 0, 1, 0x00, 0x08, 0, 1, 0x00, 0x0C, 0, 1]);
    assert_eq!(decode(&b).unwrap(), ids);
    assert!(matches!(decode(&b[..5]), Err(Error::Length(5))));
}

#[test]
fn diff_and_path() {
    let a = FormId(1);
    let b = FormId(2);
    let c = FormId(3);
    assert!(diff(&[a, b], &[a, b]).is_current());
    let d = diff(&[a, b], &[b, a]);
    assert!(d.reordered && d.missing.is_empty() && !d.is_current());
    let d = diff(&[a, b], &[b, c]);
    assert_eq!((d.missing, d.extra, d.reordered), (vec![a], vec![c], false));
    assert_eq!(path("Dwarfsphere.esp"), "Seq\\Dwarfsphere.seq");
    assert_eq!(path("ccBGSSSE001-Fish.esm"), "Seq\\ccBGSSSE001-Fish.seq");
    assert_eq!(path("A.B.esp"), "Seq\\A.seq");
}

#[test]
fn write_skips_empty() {
    let dir = std::env::temp_dir().join(format!("openck-seq-{}", std::process::id()));
    assert_eq!(write(&dir, "A.esp", &[]).unwrap(), None);
    let p = write(&dir, "A.esp", &[FormId(0x0100_0800)]).unwrap().unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), [0x00, 0x08, 0, 1]);
    std::fs::remove_dir_all(&dir).unwrap();
}
