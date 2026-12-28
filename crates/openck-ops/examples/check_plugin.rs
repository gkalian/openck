//! Check a plugin from Data the way it is checked before saving:
//! `cargo run --release -p openck-ops --example check_plugin -- <plugin> [--all]` with OPENCK_SKYRIM_DIR.
//! Prints a summary by kind, a breakdown of references by record/subrecord and (with `--all`) every finding.

use std::collections::BTreeMap;

use openck_ops::check::{Options, Problem, check};
use openck_data::{DataFs, PluginStrings};
use openck_esp::RecordFlags;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn main() {
    let name = std::env::args().nth(1).expect("плагин");
    let all = std::env::args().any(|a| a == "--all");
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[(name.clone(), true)], &parse_ccc(&ccc))
        .unwrap()
        .with_masters_of(&name)
        .unwrap();
    let (fs, settings) = DataFs::for_game(root, &order).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let p = set.position(&name).unwrap();
    let strings = set.plugins[p]
        .plugin
        .flags()
        .has(RecordFlags::LOCALIZED)
        .then(|| PluginStrings::load(&fs, &name, &settings.language).unwrap());
    let t = std::time::Instant::now();
    let r = check(
        &set,
        p,
        &Options {
            strings: strings.as_ref(),
            editor_ids: true,
        },
    );
    println!(
        "{name}: записей {}, подзаписей байтами {}, можно сохранять: {} ({:.1} с)",
        r.records,
        r.raw_subrecords,
        r.can_save(),
        t.elapsed().as_secs_f32()
    );
    for (s, k, n) in r.summary() {
        println!("  {s:?} {k}: {n}");
    }
    let mut by_sub: BTreeMap<String, usize> = BTreeMap::new();
    for i in &r.issues {
        let sub = match &i.problem {
            Problem::BrokenRef { sig, .. }
            | Problem::BadMasterRef { sig, .. }
            | Problem::RefToDeleted { sig, .. }
            | Problem::MissingString { sig, .. } => sig,
            _ => continue,
        };
        let kind = format!("{:?}", i.problem);
        let kind = kind.split([' ', '{']).next().unwrap();
        let k = format!(
            "{kind} {}/{}",
            i.sig.map(|s| s.to_string()).unwrap_or_default(),
            String::from_utf8_lossy(sub)
        );
        *by_sub.entry(k).or_default() += 1;
    }
    if !by_sub.is_empty() {
        println!("по подзаписям:");
        for (k, n) in by_sub {
            println!("  {n:>6}  {k}");
        }
    }
    let show = if all { usize::MAX } else { 15 };
    for i in r.issues.iter().take(show) {
        println!("  {:?}: {i}", i.severity());
    }
}
