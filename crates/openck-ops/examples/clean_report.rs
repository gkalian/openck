//! Debugging: Clean report for a plugin — `cargo run --release -p openck-ops --example clean_report -- <plugin>`.

use std::collections::BTreeMap;

use openck_ops::clean::analyze;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn main() {
    let name = std::env::args().nth(1).expect("плагин");
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[(name.clone(), true)], &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let p = set.position(&name).unwrap();
    let r = analyze(&set, p);
    let count = |hs: &mut dyn Iterator<Item = &openck_ops::clean::Hit>| {
        let mut m: BTreeMap<String, usize> = BTreeMap::new();
        for h in hs {
            *m.entry(h.sig.to_string()).or_default() += 1;
        }
        m
    };
    println!("ITM: {:?}", count(&mut r.itm.iter()));
    for h in &r.itm {
        println!("  {} {}", h.sig, h.form);
    }
    println!(
        "оставлено: {:?}",
        count(&mut r.itm_kept.iter().map(|(h, _)| h))
    );
}
