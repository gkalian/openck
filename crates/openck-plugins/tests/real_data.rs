//! A plugin set on real files. Without `OPENCK_SKYRIM_DIR`, SKIP.

use openck_esp::FormId;
use openck_plugins::{LoadOrder, PluginSet, Slot, parse_ccc, parse_plugins_txt};

/// plugins.txt for the test: mods mixed up, a master mod after an ESP must move earlier.
const TXT: &str = "# test\n*Dwarfsphere.esp\n*ccBGSSSE001-Fish.esm\n*ccQDRSSE001-SurvivalMode.esl\n\
                   *_ResourcePack.esl\n*legacyorsinium.esm\nNotActive.esp\n";

fn order() -> Option<(std::path::PathBuf, LoadOrder)> {
    let data = openck_testdata::data_dir()?;
    let lo = LoadOrder::build(&data, &parse_plugins_txt(TXT), &[]).unwrap();
    Some((data, lo))
}

#[test]
fn load_order_and_slots() {
    if !openck_testdata::whole_set() {
        return;
    }
    let Some((_, lo)) = order() else { return };
    let got: Vec<(&str, Slot)> = lo
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.slot))
        .collect();
    assert_eq!(
        got,
        [
            ("Skyrim.esm", Slot::Full(0)),
            ("Update.esm", Slot::Full(1)),
            ("Dawnguard.esm", Slot::Full(2)),
            ("HearthFires.esm", Slot::Full(3)),
            ("Dragonborn.esm", Slot::Full(4)),
            ("ccBGSSSE001-Fish.esm", Slot::Full(5)),
            ("ccQDRSSE001-SurvivalMode.esl", Slot::Light(0)),
            ("_ResourcePack.esl", Slot::Light(1)),
            ("legacyorsinium.esm", Slot::Full(6)),
            ("Dwarfsphere.esp", Slot::Full(7)),
        ]
    );
    let sub = lo.with_masters_of("Dwarfsphere.esp").unwrap();
    assert_eq!(sub.entries.len(), 6); // 5 Bethesda masters + itself
}

/// Files from Skyrim.ccc are "early", as in libloadorder: they come right after the five masters in ccc order,
/// are active without `*`, and their line in plugins.txt does not change their position; those missing from Data are
/// skipped.
#[test]
fn ccc_plugins_load_early() {
    if !openck_testdata::whole_set() {
        return;
    }
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let txt = "*_ResourcePack.esl\n*legacyorsinium.esm\n*ccBGSSSE001-Fish.esm\nccQDRSSE001-SurvivalMode.esl\n";
    let ccc = parse_ccc("ccMissing.esl\nccQDRSSE001-SurvivalMode.esl\nccBGSSSE001-Fish.esm\n");
    let lo = LoadOrder::build(&data, &parse_plugins_txt(txt), &ccc).unwrap();
    let names: Vec<&str> = lo.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names[5..],
        [
            "ccQDRSSE001-SurvivalMode.esl",
            "ccBGSSSE001-Fish.esm",
            "_ResourcePack.esl",
            "legacyorsinium.esm"
        ]
    );
}

/// The user's real plugins.txt and Skyrim.ccc parse and give a correct order.
#[test]
fn user_load_order_builds() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let txt = std::path::Path::new(&local).join("Skyrim Special Edition/Plugins.txt");
    let Ok(txt) = std::fs::read(&txt) else { return };
    let ccc = std::fs::read(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let lo = LoadOrder::build(
        &data,
        &parse_plugins_txt(&String::from_utf8_lossy(&txt)),
        &parse_ccc(&String::from_utf8_lossy(&ccc)),
    )
    .unwrap();
    let names: Vec<&str> = lo.entries.iter().map(|e| e.name.as_str()).collect();
    eprintln!("порядок пользователя: {names:?}");
    assert_eq!(names[0], "Skyrim.esm");
}

fn onam(p: &openck_esp::Plugin) -> Vec<u32> {
    p.header
        .fields()
        .unwrap()
        .iter()
        .filter(|f| f.sig == openck_esp::Sig::new(b"ONAM"))
        .flat_map(|f| {
            f.data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn describe(set: &PluginSet, p: usize, id: u32) -> String {
    let id = FormId(id);
    let g = set.to_global(p, id);
    let chain: Vec<String> = set
        .chain(g)
        .iter()
        .map(|&i| {
            let r = set.record(i, g).unwrap();
            format!(
                "{}:{} fl{:x}",
                set.plugins[i].entry.name,
                r.sig(),
                r.header.flags.0
            )
        })
        .collect();
    format!("{id} {chain:?}")
}

#[test]
fn global_ids_overrides_and_onam() {
    let Some((data, lo)) = order() else { return };
    let mut set = PluginSet::load(&data, &lo).unwrap();
    let pos = |n: &str| set.position(n).unwrap();

    // round-trip translation for all records of all plugins; FormIDs with a master index larger than the
    // number of MAST (broken, but they occur even in Skyrim.esm) are treated by the game as its own; they translate
    // back with the correct index, so we only count them
    for p in 0..set.plugins.len() {
        let own = set.plugins[p].masters.len() as u8;
        let bad: Vec<_> = set.plugins[p]
            .index
            .by_id
            .keys()
            .filter(|id| id.master_index() > own)
            .collect();
        eprintln!(
            "{}: FormID с индексом за пределами MAST: {} {:?}",
            set.plugins[p].entry.name,
            bad.len(),
            &bad[..bad.len().min(5)]
        );
        for &id in set.plugins[p].index.by_id.keys() {
            if id.master_index() > own {
                continue;
            }
            let g = set.to_global(p, id);
            assert_eq!(
                set.to_local(p, g),
                Some(id),
                "{} {id}",
                set.plugins[p].entry.name
            );
        }
    }

    // light: own form _ResourcePack 0x...001 → FE001001
    let rp = pos("_ResourcePack.esl");
    let own = FormId((set.plugins[rp].masters.len() as u32) << 24 | 0x001);
    assert_eq!(set.to_global(rp, own).0, 0xFE00_1001);
    assert!(set.record(rp, set.to_global(rp, own)).is_some());

    // Update.esm: every record with master index 0 is an override of a Skyrim.esm form
    let up = pos("Update.esm");
    let mut n = 0;
    for &id in set.plugins[up].index.by_id.keys() {
        if id.master_index() == 0 {
            let g = set.to_global(up, id);
            let chain = set.chain(g);
            assert!(chain.contains(&up));
            if chain[0] == 0 {
                n += 1;
            }
        }
    }
    eprintln!(
        "Update.esm: override форм Skyrim.esm: {n}; всего перекрытых форм в наборе: {}",
        set.overridden_count()
    );
    assert!(n > 1000);

    // orphans: in Dawnguard, 8 deleted references to forms of the former Update.esm
    let dg = pos("Dawnguard.esm");
    let orphans = set.orphans(dg);
    eprintln!("Dawnguard.esm: сироты {orphans:X?}");
    for id in [
        0x0100_30F5,
        0x0100_30F6,
        0x0100_30F7,
        0x0100_30F8,
        0x0100_30FB,
        0x0100_30FC,
        0x0100_30FD,
        0x0100_30FE,
    ] {
        assert!(orphans.contains(&FormId(id)), "{id:08X}");
    }

    // ONAM taking masters into account: for all Bethesda files it matches what the CK wrote
    for p in 0..set.plugins.len() {
        let name = set.plugins[p].entry.name.clone();
        eprintln!("{name}: сироты {}", set.orphans(p).len());
        let before = set.plugins[p].plugin.to_bytes();
        let onam_before: Vec<u32> = onam(&set.plugins[p].plugin);
        let ch = set.refresh_header(p);
        if ch.onam {
            let after: Vec<u32> = onam(&set.plugins[p].plugin);
            let only_before: Vec<String> = onam_before
                .iter()
                .filter(|x| !after.contains(x))
                .map(|x| describe(&set, p, *x))
                .collect();
            let only_after: Vec<String> = after
                .iter()
                .filter(|x| !onam_before.contains(x))
                .map(|x| describe(&set, p, *x))
                .collect();
            eprintln!("{name}: ONAM только в файле {only_before:?}\n  только у нас {only_after:?}");
        }
        if name == "legacyorsinium.esm" {
            // ONAM was not made by the CK (no DIAL/INFO/SCEN): a mismatch is expected
            assert!(
                ch.onam && !ch.num_records && !ch.interior_cells,
                "{name}: {ch:?}"
            );
            continue;
        }
        assert!(!ch.any(), "{name}: {ch:?}");
        assert!(set.plugins[p].plugin.to_bytes() == before, "{name}");
    }
}
