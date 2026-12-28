//! Conditions with a function by name in all plugins of the test set: text and raw fields.
//!
//! `cargo run --release -p openck-conditions --example find -- GetQuestVariable [how many]`

use openck_conditions::*;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn main() {
    let mut args = std::env::args().skip(1);
    let func = args.next().expect("имя функции");
    let limit: usize = args.next().map_or(20, |s| s.parse().unwrap());
    let data = openck_testdata::data_dir().expect("нужен OPENCK_SKYRIM_DIR");
    let ccc =
        std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let ids = EditorIds::build(&set);
    let mut shown = 0;
    let mut total = 0;
    for (p, l) in set.plugins.iter().enumerate() {
        let sn = SetNames {
            set: &set,
            plugin: p,
            ids: &ids,
        };
        l.plugin.visit(|_, rec| {
            let fields = rec.fields().unwrap();
            for list in lists(&fields).unwrap() {
                for c in &list.conditions {
                    if !c.function_name().eq_ignore_ascii_case(&func) {
                        continue;
                    }
                    total += 1;
                    if shown < limit {
                        shown += 1;
                        println!(
                            "{} {} {:08X}: {}\n    params {:08X} {:08X}, ref {:08X}, p3 {:?}, CIS {:?}, unused {:02X?}",
                            l.entry.name,
                            rec.sig(),
                            rec.form_id().0,
                            c.to_text(&sn),
                            c.params[0],
                            c.params[1],
                            c.reference,
                            c.param3,
                            c.strings.iter().map(|s| s.as_ref().map(|s| String::from_utf8_lossy(s).into_owned())).collect::<Vec<_>>(),
                            c.unused,
                        );
                    }
                }
            }
        });
    }
    println!("всего: {total}");
}
