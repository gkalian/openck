//! Use Report and broken references on the game set (masters, CC, the test set's mods).

use std::collections::BTreeMap;

use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_ops::refs::{RefIndex, Scope};

#[test]
fn use_report_on_game_set() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();

    let t = std::time::Instant::now();
    let idx = RefIndex::build(&set, Scope::Winners);
    eprintln!(
        "{:?}; форм-целей {}; битых {}; за {:?}",
        idx.stats,
        idx.targets(),
        idx.broken.len(),
        t.elapsed()
    );

    // Iron Sword (Skyrim.esm 00012EB7): lists, recipes and NPCs refer to it.
    let users = idx.uses(GlobalId(0x0001_2EB7));
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for u in users {
        let (_, r) = set.winner(u.form).unwrap();
        *kinds.entry(r.sig().to_string()).or_default() += 1;
    }
    eprintln!("IronSword: {} ссылок {kinds:?}", users.len());
    assert!(kinds.contains_key("LVLI") && kinds.contains_key("COBJ"));

    // Broken references by plugin and subrecord.
    let mut by: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for b in &idx.broken {
        let p = &set.plugins[b.from.plugin as usize].entry.name;
        let rec = set.winner(b.from.form).unwrap().1.sig().to_string();
        *by.entry((p.clone(), rec, String::from_utf8_lossy(&b.sig).into_owned()))
            .or_default() += 1;
    }
    for ((p, r, s), n) in &by {
        eprintln!("  битые: {p} {r} [{s}] — {n}");
    }
    let mut targets: BTreeMap<u32, usize> = BTreeMap::new();
    for b in &idx.broken {
        *targets.entry(b.target.0).or_default() += 1;
    }
    let mut top: Vec<_> = targets.into_iter().collect();
    top.sort_by_key(|t| std::cmp::Reverse(t.1));
    eprintln!(
        "  частые цели битых: {:?}",
        top.iter()
            .take(15)
            .map(|(t, n)| format!("{t:08X}:{n}"))
            .collect::<Vec<_>>()
    );
    assert!(idx.stats.refs > 1_000_000);
    // PlayerRef and other engine forms are not broken; there are about a hundred genuine flaws in the data.
    assert!(idx.stats.hardcoded_refs > 4000);
    assert!(
        idx.broken
            .iter()
            .all(|b| b.target.0 >= openck_ops::refs::HARDCODED_END)
    );
    assert!(idx.broken.len() < 500, "битых ссылок {}", idx.broken.len());
}
