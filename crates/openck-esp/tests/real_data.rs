//! Invariants on real game files (docs/environment.md#тестовые-данные).
//! Without `OPENCK_SKYRIM_DIR` the tests print SKIP and pass.

use std::collections::HashMap;

use bytes::Bytes;
use openck_esp::{Backups, Entry, Plugin, Record, Sig, encode_fields, save_atomic, top_group_rank};

/// Expected record count (without TES4), from docs/data/esp_stats.json.
const EXPECTED_RECORDS: &[(&str, usize)] = &[
    ("Skyrim.esm", 869_687),
    ("Update.esm", 16_487),
    ("Dawnguard.esm", 95_717),
    ("HearthFires.esm", 18_036),
    ("Dragonborn.esm", 178_715),
    ("ccQDRSSE001-SurvivalMode.esl", 673),
    ("_ResourcePack.esl", 373),
    ("Dwarfsphere.esp", 48_798),
    ("legacyorsinium.esm", 42_235),
];

fn count_groups(entries: &[Entry]) -> usize {
    entries
        .iter()
        .map(|e| match e {
            Entry::Group(g) => 1 + count_groups(&g.entries),
            Entry::Record(_) => 0,
        })
        .sum()
}

/// The main invariant: read → write without changes = the same bytes.
#[test]
fn roundtrip_is_byte_identical() {
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let original = std::fs::read(&path).unwrap();
        let plugin = Plugin::parse(Bytes::from(original.clone())).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        if let Some(&(_, n)) = EXPECTED_RECORDS.iter().find(|(f, _)| *f == name) {
            assert_eq!(plugin.records().len(), n, "{name}: число записей");
        }
        let written = plugin.to_bytes();
        assert!(written == original, "{name}: байты после записи отличаются");
        eprintln!(
            "{name}: {} записей, {} групп — байт в байт",
            plugin.records().len(),
            count_groups(&plugin.entries)
        );
    }
}

/// HEDR: the number of records + groups matches the actual one (docs/formats/plugin.md#tes4).
#[test]
fn hedr_counts_records_and_groups() {
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let plugin = Plugin::open(&path).unwrap();
        let hedr = plugin
            .header
            .fields()
            .unwrap()
            .into_iter()
            .find(|f| f.sig == Sig::new(b"HEDR"))
            .unwrap();
        let declared = u32::from_le_bytes(hedr.data[4..8].try_into().unwrap()) as usize;
        let actual = plugin.records().len() + count_groups(&plugin.entries);
        let name = path.file_name().unwrap().to_string_lossy();
        assert_eq!(declared, actual, "{name}: HEDR");
        assert_eq!(plugin.count_records_and_groups() as usize, actual, "{name}");
        assert_eq!(
            plugin.hedr().unwrap().num_records as usize,
            declared,
            "{name}"
        );
    }
}

/// A compressed record rebuilt from subrecords gives exactly the CK bytes: stock zlib, level 9.
///
/// Known exceptions (docs/formats/plugin.md#сжатие): in `Skyrim.esm` some LAND with an old
/// form version (< 44) is compressed at level 6, so it was not compressed by the SE CK; `legacyorsinium.esm` was not
/// built in the CK and has mixed levels, so it is report only.
#[test]
fn recompressed_records_match_ck() {
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let plugin = Plugin::open(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (mut total, mut excused, mut differ) = (0usize, 0usize, Vec::new());
        for rec in plugin.records().into_iter().filter(|r| r.is_compressed()) {
            let mut orig = Vec::new();
            rec.write(&mut orig);
            let rebuilt = Record::new(rec.header, rec.fields().unwrap());
            let mut again = Vec::new();
            rebuilt.write(&mut again);
            total += 1;
            if again == orig {
                continue;
            }
            let old_land = name == "Skyrim.esm"
                && rec.sig() == Sig::new(b"LAND")
                && rec.header.form_version < 44;
            if old_land || name == "legacyorsinium.esm" {
                excused += 1;
            } else {
                differ.push(format!(
                    "{} {} v{}",
                    rec.sig(),
                    rec.form_id(),
                    rec.header.form_version
                ));
            }
        }
        eprintln!(
            "{name}: сжатых {total}, совпало {}, известные исключения {excused}",
            total - excused - differ.len()
        );
        assert!(
            differ.is_empty(),
            "{name}: {} отличий: {:?}",
            differ.len(),
            &differ[..differ.len().min(10)]
        );
    }
}

/// Recomputing TES4 of an untouched file changes nothing, except ONAM where it cannot be
/// reproduced without masters: `Dawnguard.esm` (8 overrides of forms missing from the current Update.esm; checked
/// in openck-plugins with masters loaded) and `legacyorsinium.esm` (ONAM from xEdit: without
/// DIAL/INFO/SCEN).
#[test]
fn refresh_header_keeps_untouched_files() {
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let original = std::fs::read(&path).unwrap();
        let mut plugin = Plugin::parse(Bytes::from(original.clone())).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let ch = plugin.refresh_header(|_| true);
        eprintln!("{name}: {ch:?}");
        assert!(!ch.num_records && !ch.interior_cells && !ch.offsets, "{name}: {ch:?}");
        if matches!(name.as_str(), "Dawnguard.esm" | "legacyorsinium.esm") {
            assert!(ch.onam, "{name}: ожидалось расхождение ONAM");
        } else {
            assert!(!ch.any(), "{name}: {ch:?}");
            assert!(plugin.to_bytes() == original, "{name}: байты изменились");
        }
    }
}

/// Top group order in CK files does not contradict [`TOP_GROUP_ORDER`] (except the second HAZD in
/// Skyrim.esm and the file from xEdit).
#[test]
fn top_groups_follow_canonical_order() {
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let plugin = Plugin::open(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut seen = std::collections::HashSet::new();
        let ranks: Vec<usize> = plugin
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Group(g) if seen.insert(g.header.label_sig()) => {
                    Some(top_group_rank(g.header.label_sig()))
                }
                _ => None,
            })
            .collect();
        let sorted = ranks.windows(2).all(|w| w[0] < w[1]);
        eprintln!("{name}: порядок top-групп канонический: {sorted}");
        if name != "legacyorsinium.esm" {
            assert!(sorted, "{name}: {ranks:?}");
        }
    }
}

/// Saving via save_atomic: the file on disk = to_bytes, the backup = the old file.
#[test]
fn atomic_save_of_real_plugin() {
    let Some(src) = openck_testdata::data_file("_ResourcePack.esl") else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("openck-esp-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("_ResourcePack.esl");
    std::fs::write(&target, b"old").unwrap();
    let plugin = Plugin::open(&src).unwrap();
    let bytes = plugin.to_bytes();
    let backups = Backups {
        dir: dir.join("Backups"),
        keep: 3,
    };
    let bk = save_atomic(&target, &bytes, Some(&backups))
        .unwrap()
        .unwrap();
    assert_eq!(
        std::fs::read(&target).unwrap(),
        std::fs::read(&src).unwrap()
    );
    assert_eq!(std::fs::read(&bk).unwrap(), b"old");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every record decompresses and parses into subrecords; re-encoding the subrecords
/// gives exactly the decompressed body.
#[test]
fn all_records_decode_and_reencode() {
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let plugin = Plugin::open(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut compressed = 0usize;
        let mut mismatched: HashMap<Sig, usize> = HashMap::new();
        for rec in plugin.records() {
            let plain = rec.decompressed().unwrap_or_else(|e| panic!("{name}: {e}"));
            let fields = rec
                .fields()
                .unwrap_or_else(|e| panic!("{name}: {} {}: {e}", rec.sig(), rec.form_id()));
            let mut again = Vec::new();
            encode_fields(&fields, &mut again);
            if again != plain.as_ref() {
                *mismatched.entry(rec.sig()).or_default() += 1;
            }
            compressed += rec.is_compressed() as usize;
        }
        eprintln!("{name}: сжато {compressed}, перекодировано с отличиями: {mismatched:?}");
        assert!(
            mismatched.is_empty(),
            "{name}: подзаписи перекодируются не байт в байт: {mismatched:?}"
        );
    }
}

/// All cells are taken out and inserted again (in reverse order) via `insert_cell`: the layout
/// by blocks/subblocks and the cell order match the CK. Compared without empty blocks (leftovers of
/// deletions in the CK) and without the service fields of group headers.
#[test]
fn cell_layout_rebuild_matches_ck() {
    use openck_esp::{CellPlace, Group, GroupHeader, GroupType, cell_grid};

    fn is_block(t: GroupType) -> bool {
        matches!(
            t,
            GroupType::InteriorBlock
                | GroupType::InteriorSubBlock
                | GroupType::ExteriorBlock
                | GroupType::ExteriorSubBlock
        )
    }
    /// A copy of the tree without empty blocks and with vc/unknown of blocks zeroed.
    fn canon(es: &[Entry]) -> Vec<Entry> {
        es.iter()
            .filter_map(|e| match e {
                Entry::Group(g) if is_block(g.header.group_type) => {
                    let inner = canon(&g.entries);
                    (!inner.is_empty()).then(|| {
                        Entry::Group(Group {
                            header: GroupHeader::new(g.header.label, g.header.group_type),
                            entries: inner,
                        })
                    })
                }
                Entry::Group(g) if g.header.group_type != GroupType::CellChildren => {
                    Some(Entry::Group(Group {
                        header: g.header,
                        entries: canon(&g.entries),
                    }))
                }
                e => Some(e.clone()),
            })
            .collect()
    }
    /// (CELL, its G6) pairs from the cell list of a subblock or G1.
    fn take_cells(es: &[Entry], out: &mut Vec<(Record, Option<Group>)>) {
        let mut i = 0;
        while i < es.len() {
            if let Entry::Record(r) = &es[i] {
                let ch = match es.get(i + 1) {
                    Some(Entry::Group(g)) if g.header.group_type == GroupType::CellChildren => {
                        i += 1;
                        Some(g.clone())
                    }
                    _ => None,
                };
                out.push((r.clone(), ch));
            }
            i += 1;
        }
    }
    fn walk_blocks(es: &[Entry], out: &mut Vec<(Record, Option<Group>)>) {
        for e in es {
            if let Entry::Group(g) = e
                && is_block(g.header.group_type)
            {
                if matches!(
                    g.header.group_type,
                    GroupType::InteriorSubBlock | GroupType::ExteriorSubBlock
                ) {
                    take_cells(&g.entries, out);
                } else {
                    walk_blocks(&g.entries, out);
                }
            }
        }
    }

    let mut checked = 0;
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let orig = Plugin::open(&path).unwrap();
        let mut todo: Vec<(Record, Option<Group>, CellPlace)> = Vec::new();
        let mut rebuilt = orig.clone();
        for e in &mut rebuilt.entries {
            let Entry::Group(top) = e else { continue };
            match &top.header.label {
                b"CELL" => {
                    let mut cells = Vec::new();
                    walk_blocks(&top.entries, &mut cells);
                    todo.extend(cells.into_iter().map(|(r, c)| (r, c, CellPlace::Interior)));
                    top.entries.clear();
                }
                b"WRLD" => {
                    for e in &mut top.entries {
                        let Entry::Group(g1) = e else { continue };
                        let world = g1.header.label_form_id();
                        let mut pers = Vec::new();
                        take_cells(&g1.entries, &mut pers);
                        todo.extend(
                            pers.into_iter()
                                .map(|(r, c)| (r, c, CellPlace::WorldPersistent { world })),
                        );
                        let mut cells = Vec::new();
                        walk_blocks(&g1.entries, &mut cells);
                        for (r, c) in cells {
                            let (x, y) = cell_grid(&r).unwrap().expect("внешняя ячейка без XCLC");
                            todo.push((r, c, CellPlace::Exterior { world, x, y }));
                        }
                        g1.entries.clear();
                    }
                }
                _ => {}
            }
        }
        let n = todo.len();
        for (r, c, place) in todo.into_iter().rev() {
            rebuilt.insert_cell(r, c, place).unwrap();
        }
        let diff = first_diff(&canon(&rebuilt.entries), &canon(&orig.entries), "");
        assert!(
            diff.is_none(),
            "{name}: раскладка ячеек отличается от CK: {diff:?}"
        );
        eprintln!("{name}: {n} ячеек переложено, раскладка совпала");
        checked += n;
    }
    eprintln!("всего ячеек: {checked}");
}

/// The first difference between two trees: the path and a short description of the elements.
fn first_diff(a: &[Entry], b: &[Entry], at: &str) -> Option<String> {
    fn brief(e: Option<&Entry>) -> String {
        match e {
            None => "—".into(),
            Some(Entry::Record(r)) => format!("{} {:08X}", r.sig(), r.form_id().0),
            Some(Entry::Group(g)) => format!(
                "G{} {:?} ({} эл.)",
                g.header.group_type.to_raw(),
                g.header.label,
                g.entries.len()
            ),
        }
    }
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i), b.get(i));
        let here = format!("{at}/{i}");
        match (x, y) {
            (Some(Entry::Group(g)), Some(Entry::Group(h))) if g.header == h.header => {
                if let Some(d) = first_diff(&g.entries, &h.entries, &here) {
                    return Some(d);
                }
            }
            (Some(x), Some(y)) if x == y => {}
            _ => return Some(format!("{here}: получено {}, у CK {}", brief(x), brief(y))),
        }
    }
    None
}

/// Removal: all references of a mod cell one by one; groups are cleaned up, the file stays parseable.
#[test]
fn remove_refs_prunes_groups() {
    use openck_esp::{GroupType, RefGroup};
    let Some(path) = openck_testdata::data_file("Dwarfsphere.esp") else {
        return;
    };
    let mut p = Plugin::open(&path).unwrap();
    // the first cell with a G6
    let mut cell = None;
    p.visit(|groups, r| {
        if cell.is_none()
            && r.sig() == Sig::new(b"REFR")
            && let Some(g) = groups.last()
            && g.group_type == GroupType::CellTemporary
        {
            cell = Some(g.label_form_id());
        }
    });
    let cell = cell.unwrap();
    let ids: Vec<_> = p
        .cell_refs_mut(cell, RefGroup::Temporary)
        .unwrap()
        .entries
        .iter()
        .filter_map(|e| match e {
            Entry::Record(r) => Some(r.form_id()),
            Entry::Group(_) => None,
        })
        .collect();
    let before = p.records().len();
    for id in &ids {
        assert!(p.remove_record(*id).is_some());
    }
    assert_eq!(p.records().len(), before - ids.len());
    let again = Plugin::parse(Bytes::from(p.to_bytes())).unwrap();
    assert_eq!(again, p);
    // the temporary group is gone: it is created anew, empty
    assert!(
        p.cell_refs_mut(cell, RefGroup::Temporary)
            .unwrap()
            .entries
            .is_empty()
    );
    eprintln!(
        "Dwarfsphere: из ячейки {:08X} удалено {} ссылок",
        cell.0,
        ids.len()
    );
}
