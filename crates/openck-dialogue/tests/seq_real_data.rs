//! SEQ of the test set: our rule against `seq\*.seq` from archives and loose files.

use openck_data::DataFs;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

/// For these plugins the SEQ must match ours byte for byte.
const EXACT: &[&str] = &["Dawnguard.esm", "Dragonborn.esm", "Dwarfsphere.esp"];
/// Skyrim.seq is outdated: it has `000770C0`, which no longer has bit 0x0010 (only 0x0001).
const SKYRIM_EXTRA: u32 = 0x0007_70C0;

#[test]
fn seq_files() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let mut exact = 0;
    for l in &set.plugins {
        let name = &l.entry.name;
        let want = openck_dialogue::seq::quests(&l.plugin).unwrap();
        let have = fs.read(&openck_dialogue::seq::path(name)).unwrap();
        let Some(have) = have else {
            eprintln!("{name}: SEQ нет, SGE-квестов {}", want.len());
            continue;
        };
        let ids = openck_dialogue::seq::decode(&have).unwrap();
        let d = openck_dialogue::seq::diff(&want, &ids);
        eprintln!(
            "{name}: SEQ {}, у нас {}, нет {:?}, лишние {}, порядок другой {}",
            ids.len(),
            want.len(),
            d.missing.iter().map(|f| format!("{:08X}", f.0)).collect::<Vec<_>>(),
            d.extra.len(),
            d.reordered
        );
        if EXACT.contains(&name.as_str()) {
            assert_eq!(openck_dialogue::seq::encode(&want), have, "{name}");
            exact += 1;
        }
        if name == "Skyrim.esm" {
            let mut with_stale = want.clone();
            let at = ids.iter().position(|f| f.0 == SKYRIM_EXTRA).expect("000770C0 в Skyrim.seq");
            with_stale.insert(at, openck_esp::FormId(SKYRIM_EXTRA));
            assert_eq!(openck_dialogue::seq::encode(&with_stale), have, "{name}");
            exact += 1;
        }
    }
    if set.plugins.len() >= openck_testdata::PLUGINS.len() {
        assert_eq!(exact, EXACT.len() + 1);
    }
}
