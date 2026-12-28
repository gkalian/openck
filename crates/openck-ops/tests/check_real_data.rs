//! Checks on game plugins. Bethesda plugins must have no errors except the known ones: deleted navmeshes
//! in `Update.esm` and `Dawnguard.esm` (LOOT reports them too). Everything found is printed as a summary.

use openck_ops::check::{Options, Problem, Severity, check};
use openck_data::{DataFs, PluginStrings};
use openck_esp::RecordFlags;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

#[test]
fn game_plugins() {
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
    let (fs, settings) = DataFs::for_game(root, &order).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    for p in 0..set.plugins.len() {
        let name = &set.plugins[p].entry.name;
        let strings = set.plugins[p]
            .plugin
            .flags()
            .has(RecordFlags::LOCALIZED)
            .then(|| PluginStrings::load(&fs, name, &settings.language).unwrap());
        let t = std::time::Instant::now();
        let r = check(
            &set,
            p,
            &Options {
                strings: strings.as_ref(),
                editor_ids: true,
            },
        );
        eprintln!(
            "{name}: записей {}, ошибок {}, предупреждений {}, сведений {} ({:.1} с)",
            r.records,
            r.count(Severity::Error),
            r.count(Severity::Warning),
            r.count(Severity::Info),
            t.elapsed().as_secs_f32()
        );
        for (s, k, n) in r.summary() {
            let example = r
                .issues
                .iter()
                .find(|i| i.severity() == s && format!("{:?}", i.problem).starts_with(k))
                .unwrap();
            eprintln!("    {s:?} {k}: {n}  (пример: {example})");
        }
        for i in &r.issues {
            if i.severity() == Severity::Error {
                // Known in vanilla: a GMST with master index 01 in Skyrim.esm (xEdit warns about it
                // too), deleted navmeshes in Update and Dawnguard (LOOT reports them too).
                let known = i.problem == Problem::DeletedNavmesh
                    || (name == "Skyrim.esm"
                        && i.problem == Problem::BadMasterIndex
                        && i.form.map(|f| f.0) == Some(0x0123_C00E));
                assert!(known, "{name}: неожиданная ошибка {i}");
            }
        }
    }
}
