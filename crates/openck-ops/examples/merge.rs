//! Merge plugins of the test set into a mod folder (Data is not touched).
//!
//! `cargo run --release -p openck-ops --example merge -- <folder> <plugin> <plugin>... [--name Name.esp] [--esm]
//! [--assets] [--delocalize language]`
//!
//! The resulting plugin is written into the folder; if the members are localized, also `Strings\<name>_<language>.*`
//! (with `--delocalize english` the text of this language is embedded into the plugin). With `--assets`, also files:
//! voice and FaceGen with new FormIDs, the contents of the members' archives as loose files. The report goes to the
//! console.

use std::collections::BTreeMap;
use std::path::PathBuf;

use openck_data::DataFs;
use openck_ops::merge::{Mode, Options, assets, conflict_summary, merge_localized};
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn main() {
    let mut args = std::env::args().skip(1);
    let out: PathBuf = args.next().expect("папка результата").into();
    let mut names = Vec::new();
    let mut opts = Options {
        name: "Merged.esp".into(),
        esm: false,
        description: None,
    };
    let mut with_assets = false;
    let mut mode = Mode::Auto;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--name" => opts.name = args.next().expect("имя после --name"),
            "--esm" => opts.esm = true,
            "--assets" => with_assets = true,
            "--delocalize" => mode = Mode::Delocalize(args.next().expect("язык после --delocalize")),
            _ => names.push(a),
        }
    }
    let data = openck_testdata::data_dir().expect("нужен OPENCK_SKYRIM_DIR");
    assert!(
        !out.starts_with(&data),
        "папка результата внутри Data — так нельзя"
    );
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let all: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &all, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let members: Vec<usize> = names
        .iter()
        .map(|n| {
            set.position(n)
                .unwrap_or_else(|| panic!("{n} нет в наборе"))
        })
        .collect();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let m = merge_localized(&set, &fs, &members, &opts, &mode).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let path = out.join(&m.name);
    std::fs::write(&path, m.plugin.to_bytes()).unwrap();
    if let Some(s) = &m.strings {
        let files = s.write(&out, &m.name).unwrap();
        println!("таблиц строк: {} (языки: {:?})", files.len(), s.tables.keys().collect::<Vec<_>>());
    }
    for w in &m.warnings {
        println!("внимание: {w}");
    }
    let name = |p: usize| set.plugins[p].entry.name.as_str();
    println!(
        "{} — записей {}",
        path.display(),
        m.plugin.index().by_id.len()
    );
    println!(
        "мастера: {}",
        m.masters
            .iter()
            .map(|&p| name(p))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for r in &m.renumbered {
        *by.entry(name(r.member)).or_default() += 1;
    }
    println!("перенумеровано: {by:?}");
    for (k, v) in conflict_summary(&m) {
        println!("конфликтов «{k}»: {v}");
    }
    for c in m.conflicts.iter().filter(|c| c.master_form && !c.identical) {
        println!(
            "  {} {}: осталась правка {}, потеряны {}",
            c.sig,
            c.form,
            name(c.winner),
            c.losers
                .iter()
                .map(|&p| name(p))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if !m.dependents.is_empty() {
        println!(
            "зависят от участников (надо перевести на результат): {:?}",
            m.dependents
        );
    }

    let plan = assets::plan(&set, &fs, &m);
    let mut kinds: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for mv in plan.moves.values() {
        let e = kinds.entry(format!("{:?}", mv.kind)).or_default();
        e.0 += 1;
        e.1 += mv.renamed as usize;
    }
    for (k, (n, r)) in &kinds {
        println!("файлы {k}: {n}, с новым FormID {r}");
    }
    println!("файлов без формы (имя прежнее): {}", plan.orphans.len());
    for n in &plan.notes {
        println!("проверить: {} — {}", n.path, n.text);
    }
    if with_assets {
        let (n, bytes) = assets::write(&fs, &plan, &out).unwrap();
        println!("записано файлов {n}, {} МБ", bytes >> 20);
    }
}
