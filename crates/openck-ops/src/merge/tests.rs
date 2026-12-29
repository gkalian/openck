use super::*;

use openck_esp::{Field, Record, RecordHeader};
use openck_plugins::{LoadEntry, Slot};

fn zs(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

fn header(masters: &[&str]) -> Record {
    let mut hedr = Vec::new();
    hedr.extend_from_slice(&1.7f32.to_le_bytes());
    hedr.extend_from_slice(&0u32.to_le_bytes());
    hedr.extend_from_slice(&0x900u32.to_le_bytes());
    let mut f = vec![Field::new(Sig(*b"HEDR"), hedr)];
    for m in masters {
        f.push(Field::new(Sig(*b"MAST"), zs(m)));
        f.push(Field::new(Sig(*b"DATA"), vec![0; 8]));
    }
    Record::new(RecordHeader::new(Sig(*b"TES4"), FormId(0)), f)
}

fn rec(sig: &[u8; 4], id: u32, edid: &str, kw: &[u32]) -> Record {
    let mut f = vec![Field::new(Sig(*b"EDID"), zs(edid))];
    if !kw.is_empty() {
        f.push(Field::new(
            Sig(*b"KSIZ"),
            (kw.len() as u32).to_le_bytes().to_vec(),
        ));
        f.push(Field::new(
            Sig(*b"KWDA"),
            kw.iter().flat_map(|k| k.to_le_bytes()).collect::<Vec<u8>>(),
        ));
    }
    Record::new(RecordHeader::new(Sig(*sig), FormId(id)), f)
}

fn plugin(masters: &[&str], records: Vec<Record>, infos: Vec<(u32, Record)>) -> Plugin {
    let mut p = Plugin {
        header: header(masters),
        entries: Vec::new(),
    };
    for r in records {
        p.insert_record(r).unwrap();
    }
    for (dial, r) in infos {
        p.insert_info(FormId(dial), r, None).unwrap();
    }
    p
}

fn entry(name: &str, slot: u8, masters: &[&str]) -> LoadEntry {
    LoadEntry {
        name: name.into(),
        master: name.ends_with(".esm"),
        light: false,
        slot: Slot::Full(slot),
        masters: masters.iter().map(|s| s.to_string()).collect(),
    }
}

/// M.esm: KYWD 800. A.esp: MISC 800 (keyword M), KYWD 801, DIAL 802 + INFO 803, an edit of KYWD M.
/// B.esp: its own MISC 800 and DIAL 802 + INFO 803 (numbers taken by A); edits of MISC A and KYWD M.
fn sample() -> PluginSet {
    let m = plugin(&[], vec![rec(b"KYWD", 0x800, "MKw", &[])], vec![]);
    let a = plugin(
        &["M.esm"],
        vec![
            rec(b"KYWD", 0x0000_0800, "MKwByA", &[]),
            rec(b"MISC", 0x0100_0800, "AMisc", &[0x0000_0800]),
            rec(b"KYWD", 0x0100_0801, "AKw", &[]),
            rec(b"DIAL", 0x0100_0802, "ATopic", &[]),
        ],
        vec![(0x0100_0802, rec(b"INFO", 0x0100_0803, "", &[]))],
    );
    let b = plugin(
        &["M.esm", "A.esp"],
        vec![
            rec(b"KYWD", 0x0000_0800, "MKwByB", &[]),
            rec(b"MISC", 0x0100_0800, "AMiscByB", &[0x0100_0801]),
            rec(b"MISC", 0x0200_0800, "BMisc", &[0x0100_0801, 0x0000_0800]),
            rec(b"DIAL", 0x0200_0802, "BTopic", &[]),
        ],
        vec![(0x0200_0802, rec(b"INFO", 0x0200_0803, "", &[]))],
    );
    PluginSet::from_plugins(vec![
        (entry("M.esm", 0, &[]), m),
        (entry("A.esp", 1, &["M.esm"]), a),
        (entry("B.esp", 2, &["M.esm", "A.esp"]), b),
    ])
    .unwrap()
}

fn opts() -> Options {
    Options {
        name: "Merged.esp".into(),
        esm: false,
        description: None,
    }
}

fn edid(p: &Plugin, id: u32) -> Option<String> {
    let r = p.find_record(FormId(id))?;
    let f = r.fields().unwrap();
    let e = f.iter().find(|f| f.sig == Sig(*b"EDID"))?;
    Some(String::from_utf8_lossy(e.data.strip_suffix(b"\0").unwrap()).into_owned())
}

fn keywords(p: &Plugin, id: u32) -> Vec<u32> {
    let r = p.find_record(FormId(id)).unwrap();
    let f = r.fields().unwrap();
    f.iter()
        .find(|f| f.sig == Sig(*b"KWDA"))
        .map(|k| {
            k.data
                .chunks(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn ids_refs_and_overrides() {
    let set = sample();
    let m = merge(&set, &[2, 1], &opts()).unwrap();
    assert_eq!(m.members, [1, 2]);
    assert_eq!(m.masters, [0]);
    assert_eq!(m.plugin.masters(), ["M.esm"]);
    // A's own numbers stay; B's taken numbers get 804 onwards in order.
    assert_eq!(m.new_object(1, 0x800), Some(0x800));
    assert_eq!(m.new_object(2, 0x800), Some(0x804));
    assert_eq!(m.new_object(2, 0x802), Some(0x805));
    assert_eq!(m.new_object(2, 0x803), Some(0x806));
    assert_eq!(m.renumbered.len(), 3);
    // B's references: to A (index 1) → the result's own index, to M unchanged.
    assert_eq!(m.map_local(2, 0x0100_0801), 0x0100_0801);
    assert_eq!(m.map_local(2, 0x0200_0800), 0x0100_0804);
    assert_eq!(m.map_local(2, 0x0000_0800), 0x0000_0800);

    let p = &m.plugin;
    // The later one wins: B's edits.
    assert_eq!(edid(p, 0x0000_0800).as_deref(), Some("MKwByB"));
    assert_eq!(edid(p, 0x0100_0800).as_deref(), Some("AMiscByB"));
    assert_eq!(keywords(p, 0x0100_0800), [0x0100_0801]);
    assert_eq!(edid(p, 0x0100_0804).as_deref(), Some("BMisc"));
    assert_eq!(keywords(p, 0x0100_0804), [0x0100_0801, 0x0000_0800]);
    assert_eq!(edid(p, 0x0100_0805).as_deref(), Some("BTopic"));
    // B's INFO is in B's topic under a new number, A's INFO stays in place.
    let mut infos = Vec::new();
    p.visit(|g, r| {
        if r.sig() == Sig(*b"INFO") {
            infos.push((g.last().unwrap().label_form_id().0, r.form_id().0));
        }
    });
    infos.sort();
    assert_eq!(
        infos,
        [(0x0100_0802, 0x0100_0803), (0x0100_0805, 0x0100_0806)]
    );
    assert_eq!(p.index().duplicates.len(), 0);
    assert_eq!(p.index().by_id.len(), 8);

    // HEDR: number of records and groups, next number.
    let h = p.hedr().unwrap();
    assert_eq!(h.num_records, p.count_records_and_groups());
    assert_eq!(h.next_object_id, 0x807);
    assert!(!p.is_master());

    // Conflicts: both edited KYWD M, B edits MISC A.
    assert_eq!(m.conflicts.len(), 2);
    let kw = m.conflicts.iter().find(|c| c.sig == Sig(*b"KYWD")).unwrap();
    assert!(kw.master_form && !kw.identical);
    assert_eq!((kw.winner, kw.losers.clone()), (2, vec![1]));
    let misc = m.conflicts.iter().find(|c| c.sig == Sig(*b"MISC")).unwrap();
    assert!(!misc.master_form);
    assert!(m.dependents.is_empty());
    let s = conflict_summary(&m);
    assert_eq!(s["a form of a master, the edits differ"], 1);
}

#[test]
fn errors_and_dependents() {
    let set = sample();
    assert!(matches!(merge(&set, &[1], &opts()), Err(Error::TooFew)));
    // Merging M and A: B depends on them.
    let m = merge(&set, &[0, 1], &opts()).unwrap();
    assert_eq!(m.dependents, ["B.esp"]);
    assert!(m.masters.is_empty());
    // A edits KYWD M: a member's form, edited by the later one.
    assert_eq!(edid(&m.plugin, 0x800).as_deref(), Some("MKwByA"));
}

#[test]
fn asset_names() {
    let set = sample();
    let m = merge(&set, &[1, 2], &opts()).unwrap();
    let dir = std::env::temp_dir().join(format!("openck-merge-unit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |rel: &str, data: &[u8]| {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    };
    put(
        "Sound/Voice/B.esp/MaleNord/btopicq_btopic_00000803_1.fuz",
        b"FUZE",
    );
    put(
        "Sound/Voice/A.esp/MaleNord/atopicq_atopic_00000803_1.fuz",
        b"FUZE",
    );
    put(
        "Meshes/Actors/Character/FaceGenData/FaceGeom/B.esp/00000800.nif",
        b"nif",
    );
    put(
        "Meshes/Actors/Character/FaceGenData/FaceGeom/B.esp/00000999.nif",
        b"nif",
    );
    put("Seq/B.seq", b"");
    let fs = openck_data::DataFs::open(&dir, &[]).unwrap();
    let plan = assets::plan(&set, &fs, &m);
    let to: Vec<(&str, bool)> = plan
        .moves
        .values()
        .map(|mv| (mv.to.as_str(), mv.renamed))
        .collect();
    assert!(to.contains(&(
        "sound\\voice\\merged.esp\\malenord\\btopicq_btopic_00000806_1.fuz",
        true
    )));
    assert!(to.contains(&(
        "sound\\voice\\merged.esp\\malenord\\atopicq_atopic_00000803_1.fuz",
        false
    )));
    assert!(to.contains(&(
        "meshes\\actors\\character\\facegendata\\facegeom\\merged.esp\\00000804.nif",
        true
    )));
    // B has no form 999: the old name, among the orphans.
    assert_eq!(
        plan.orphans,
        ["meshes\\actors\\character\\facegendata\\facegeom\\b.esp\\00000999.nif"]
    );
    assert!(plan.notes.iter().any(|n| n.path == "seq\\b.seq"));
    let out = dir.join("out");
    let (n, bytes) = assets::write(&fs, &plan, &out).unwrap();
    assert_eq!((n, bytes), (4, 14));
    assert!(
        out.join("sound/voice/merged.esp/malenord/btopicq_btopic_00000806_1.fuz")
            .is_file()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn navi_combined() {
    let nvmi = |id: u32, tag: u8| {
        let mut d = id.to_le_bytes().to_vec();
        d.extend_from_slice(&[tag; 8]);
        Field::new(Sig(*b"NVMI"), d)
    };
    let navi =
        |fields: Vec<Field>| Record::new(RecordHeader::new(Sig(*b"NAVI"), FormId(0x12FB4)), fields);
    let ver = Field::new(Sig(*b"NVER"), 12u32.to_le_bytes().to_vec());
    let pp = |b: u8| Field::new(Sig(*b"NVPP"), vec![b; 8]);
    let si = |ids: &[u32]| {
        Field::new(
            Sig(*b"NVSI"),
            ids.iter()
                .flat_map(|x| x.to_le_bytes())
                .collect::<Vec<u8>>(),
        )
    };
    let old = navi(vec![
        ver.clone(),
        nvmi(1, 0xA),
        nvmi(2, 0xA),
        pp(1),
        si(&[7]),
    ]);
    let new = navi(vec![
        ver.clone(),
        nvmi(2, 0xB),
        nvmi(3, 0xB),
        pp(2),
        si(&[7, 8]),
    ]);
    let mut w = Vec::new();
    let r = build::navi_union(&old, &new, &mut w).unwrap();
    let f = r.fields().unwrap();
    let sigs: Vec<Sig> = f.iter().map(|x| x.sig).collect();
    assert_eq!(
        sigs,
        [b"NVER", b"NVMI", b"NVMI", b"NVMI", b"NVPP", b"NVSI"].map(|s| Sig(*s))
    );
    // Navmesh 2 is the later version, 1 the earlier one, 3 is new.
    assert_eq!(f[1].data, nvmi(1, 0xA).data);
    assert_eq!(f[2].data, nvmi(2, 0xB).data);
    assert_eq!(f[3].data, nvmi(3, 0xB).data);
    assert_eq!(f[4].data, pp(2).data);
    assert_eq!(f[5].data, si(&[7, 8]).data);
    assert_eq!(w.len(), 1, "NVPP разные — предупреждение");
}
