use super::*;

use openck_esp::{Field, RecordHeader, Sig};

fn header() -> Record {
    let mut hedr = Vec::new();
    hedr.extend_from_slice(&1.7f32.to_le_bytes());
    hedr.extend_from_slice(&0u32.to_le_bytes());
    hedr.extend_from_slice(&0x900u32.to_le_bytes());
    Record::new(
        RecordHeader::new(Sig(*b"TES4"), FormId(0)),
        vec![Field::new(Sig(*b"HEDR"), hedr)],
    )
}

fn rec(sig: &[u8; 4], id: u32, edid: &str) -> Record {
    let mut z = edid.as_bytes().to_vec();
    z.push(0);
    Record::new(
        RecordHeader::new(Sig(*sig), FormId(id)),
        vec![Field::new(Sig(*b"EDID"), z)],
    )
}

fn plugin() -> Plugin {
    let mut p = Plugin {
        header: header(),
        entries: Vec::new(),
    };
    p.insert_record(rec(b"GLOB", 0x800, "A")).unwrap();
    p.insert_record(rec(b"GLOB", 0x801, "B")).unwrap();
    p.insert_record(rec(b"KYWD", 0x802, "K")).unwrap();
    p
}

#[test]
fn undo_redo_bytes() {
    let mut p = plugin();
    let orig = p.to_bytes();
    let mut h = History::new();
    assert!(!h.is_modified());
    h.replace(&mut p, FormId(0x800), rec(b"GLOB", 0x800, "A2")).unwrap();
    h.remove(&mut p, FormId(0x802)).unwrap(); // the KYWD top group goes away too
    h.insert_record(&mut p, rec(b"MISC", 0x803, "M")).unwrap(); // a new top group
    let after = p.to_bytes();
    assert!(h.is_modified());
    assert_eq!(h.labels().0, ["Новая запись", "Удаление записи", "Правка записи"]);
    assert_eq!(
        h.changed_since_save().unwrap().into_iter().collect::<Vec<_>>(),
        [FormId(0x800), FormId(0x802), FormId(0x803)]
    );
    while h.undo(&mut p).is_some() {}
    assert_eq!(p.to_bytes(), orig);
    assert!(!h.is_modified());
    while h.redo(&mut p).is_some() {}
    assert_eq!(p.to_bytes(), after);
    assert!(matches!(h.remove(&mut p, FormId(0x999)), Err(Error::NotFound(_))));
}

#[test]
fn steps_and_save_point() {
    let mut p = plugin();
    let mut h = History::new();
    h.begin("Переименовать");
    for id in [0x800, 0x801] {
        h.modify(&mut p, FormId(id), |r| {
            let mut f = r.fields()?;
            f[0].data = b"X\0".to_vec().into();
            r.set_fields(f);
            Ok::<_, openck_esp::Error>(())
        })
        .unwrap()
        .unwrap();
    }
    // An edit without changes does not add a step.
    h.modify(&mut p, FormId(0x802), |_| Ok::<_, ()>(())).unwrap().unwrap();
    assert!(h.commit());
    assert_eq!(h.labels().0, ["Переименовать"]);
    h.mark_saved();
    assert!(!h.is_modified());
    assert_eq!(h.changed_since_save().unwrap().len(), 0);
    let saved = p.to_bytes();

    h.remove(&mut p, FormId(0x801)).unwrap();
    h.undo(&mut p);
    h.undo(&mut p);
    // The saved state is ahead, among the undone ones.
    assert!(h.is_modified());
    assert_eq!(h.changed_since_save().unwrap().len(), 2);
    h.redo(&mut p);
    assert!(!h.is_modified());
    assert_eq!(p.to_bytes(), saved);
    // A new edit on top of an undo: the saved state is unreachable.
    h.undo(&mut p);
    h.remove(&mut p, FormId(0x802)).unwrap();
    assert!(!h.can_redo());
    assert_eq!(h.changed_since_save(), None);

    // Undoing the open step.
    let before = p.to_bytes();
    h.begin("Сломалось");
    h.remove(&mut p, FormId(0x800)).unwrap();
    h.rollback(&mut p);
    assert_eq!(p.to_bytes(), before);
    assert!(!h.commit());
}

#[test]
fn limit_and_header() {
    let mut p = plugin();
    let mut h = History::new();
    h.limit = 2;
    let mut hd = p.header.clone();
    hd.header.flags.set(openck_esp::RecordFlags::ESM, true);
    h.set_header(&mut p, hd.clone());
    h.set_header(&mut p, hd); // the same, without a step
    h.remove(&mut p, FormId(0x800)).unwrap();
    h.remove(&mut p, FormId(0x801)).unwrap();
    assert_eq!(h.labels().0.len(), 2);
    assert_eq!(h.changed_since_save(), None); // the first step fell out
    while h.undo(&mut p).is_some() {}
    assert!(p.flags().has(openck_esp::RecordFlags::ESM)); // the header step fell out of limit
}
