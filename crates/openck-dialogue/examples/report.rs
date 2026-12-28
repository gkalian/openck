//! A voice report for a plugin of the test set: which files are missing and which are extra.
//!
//! `cargo run --release -p openck-dialogue --example report -- <plugin> [--all]`
//!
//! Without `--all`, the first 40 lines of each list.

use std::collections::BTreeMap;

use openck_data::DataFs;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_dialogue::voice::{Report, Speakers};

fn main() {
    let mut args = std::env::args().skip(1);
    let name = args.next().expect("имя плагина");
    let all = args.next().as_deref() == Some("--all");
    let limit = if all { usize::MAX } else { 40 };
    let data = openck_testdata::data_dir().expect("нужен OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let p = set.position(&name).expect("плагина нет в наборе");
    let sp = Speakers::build(&set);
    let r = Report::build(&set, &fs, &sp, Some(&[p]));
    let vt = |g: &openck_plugins::GlobalId| {
        sp.voice_types
            .get(g)
            .map(|v| v.edid.clone())
            .unwrap_or_else(|| g.to_string())
    };

    let voiced = r.lines.iter().filter(|l| !l.responses.is_empty()).count();
    let open = r
        .lines
        .iter()
        .filter(|l| !l.responses.is_empty() && !l.restricted)
        .count();
    println!(
        "{name}: INFO {}, с озвучкой {voiced}, из них без ограничения говорящих {open}",
        r.lines.len()
    );
    let mut by_voice: BTreeMap<String, usize> = BTreeMap::new();
    for m in &r.missing {
        *by_voice.entry(vt(&m.voice)).or_default() += 1;
    }
    println!("нет файлов: {}", r.missing.len());
    for (v, n) in &by_voice {
        println!("  {n:>5}  {v}");
    }
    for m in r.missing.iter().take(limit) {
        let l = &r.lines[m.line];
        println!(
            "  {} ответ {} — {}  ({} / {})",
            l.info,
            m.response,
            m.path,
            l.quest,
            if l.topic.is_empty() { "—" } else { &l.topic }
        );
    }
    println!(
        "лишние файлы (ни одна реплика их не ждёт): {}",
        r.extra.len()
    );
    for e in r.extra.iter().take(limit) {
        println!("  {e}");
    }
    println!(".xwm/.wav без .lip: {}", r.no_lip.len());
    for e in r.no_lip.iter().take(limit) {
        println!("  {e}");
    }
}
