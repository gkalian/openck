//! Real plugins: hundreds of edits of all kinds; full undo gives the same bytes, redo gives the same again.

use openck_esp::{FormId, GroupType, Plugin, RefGroup, Sig};
use openck_history::History;

fn run(name: &str) {
    let Some(path) = openck_testdata::data_file(name) else { return };
    let mut p = Plugin::open(&path).unwrap();
    let orig = p.to_bytes();
    let own = (p.masters().len() as u32) << 24;
    let mut h = History::new();
    h.limit = usize::MAX;

    // What to edit: every 40th record of own types.
    let mut picks: Vec<(Sig, FormId)> = Vec::new();
    let mut cells = Vec::new();
    let mut dials = Vec::new();
    let mut plain = None;
    let mut n = 0usize;
    p.visit(|groups, r| {
        n += 1;
        if r.sig() == Sig(*b"CELL") && groups.iter().any(|g| g.group_type == GroupType::InteriorSubBlock) {
            cells.push(r.form_id());
        }
        if r.sig() == Sig(*b"DIAL") {
            dials.push(r.form_id());
        }
        if plain.is_none() && groups.len() == 1 && r.sig() == Sig(*b"GLOB") {
            plain = Some(r.clone());
        }
        if n.is_multiple_of(40) {
            picks.push((r.sig(), r.form_id()));
        }
    });
    let (mut edits, mut removed, mut inserted) = (0, 0, 0);
    for (i, (sig, id)) in picks.iter().enumerate() {
        if i % 2 == 0 {
            // An edit: the Ignored flag set and cleared changes the record bytes.
            if h.modify(&mut p, *id, |r| {
                let on = r.header.flags.has(openck_esp::RecordFlags::IGNORED);
                r.header.flags.set(openck_esp::RecordFlags::IGNORED, !on);
                Ok::<_, ()>(())
            })
            .is_ok()
            {
                edits += 1;
            }
        } else if *sig != Sig(*b"WRLD") && h.remove(&mut p, *id).is_ok() {
            // Records already removed with their parent give NotFound, which is fine.
            removed += 1;
        }
    }
    // A step of several insertions: new GLOBs, references in interiors, responses.
    h.begin("Вставки");
    let mut next = own | 0x00FF_F000;
    let mut fresh = || {
        next += 1;
        FormId(next)
    };
    if let Some(g) = &plain {
        for _ in 0..5 {
            let mut r = g.clone();
            r.header.form_id = fresh();
            h.insert_record(&mut p, r).unwrap();
            inserted += 1;
        }
    }
    let refr = {
        let mut f = None;
        p.visit(|_, r| {
            if f.is_none() && r.sig() == Sig(*b"REFR") {
                f = Some(r.clone());
            }
        });
        f
    };
    if let Some(rf) = &refr {
        for c in cells.iter().step_by(cells.len().max(1).div_ceil(10).max(1)) {
            let mut r = rf.clone();
            r.header.form_id = fresh();
            if h.insert_ref(&mut p, *c, RefGroup::Temporary, r).is_ok() {
                inserted += 1;
            }
        }
    }
    let info = {
        let mut f = None;
        p.visit(|_, r| {
            if f.is_none() && r.sig() == Sig(*b"INFO") {
                f = Some(r.clone());
            }
        });
        f
    };
    if let Some(inf) = &info {
        for d in dials.iter().take(5) {
            let mut r = inf.clone();
            r.header.form_id = fresh();
            if h.insert_info(&mut p, *d, r, None).is_ok() {
                inserted += 1;
            }
        }
    }
    h.commit();
    let after = p.to_bytes();
    assert_ne!(after, orig);
    let changed = h.changed_since_save().unwrap().len();
    eprintln!(
        "{name}: записей {n}, правок {edits}, удалений {removed}, вставок {inserted}, шагов {}, затронуто форм {changed}",
        h.labels().0.len()
    );
    let t = std::time::Instant::now();
    while h.undo(&mut p).is_some() {}
    assert!(p.to_bytes() == orig, "{name}: после отката байты другие");
    assert!(!h.is_modified());
    while h.redo(&mut p).is_some() {}
    assert!(p.to_bytes() == after, "{name}: после повтора байты другие");
    eprintln!("{name}: откат и повтор всех шагов — {:?}", t.elapsed());
    // The plugin reads back after the edits.
    Plugin::parse(after.into()).unwrap();
}

#[test]
fn dwarfsphere() {
    run("Dwarfsphere.esp");
}

#[test]
fn legacyorsinium() {
    run("legacyorsinium.esm");
}
