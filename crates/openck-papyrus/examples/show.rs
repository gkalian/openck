//! VMAD of a test set record: scripts, properties, fragments, problems.
//!
//! `cargo run --release -p openck-papyrus --example show -- <plugin> <FormID in hex | editor ID>`

use openck_conditions::{EditorIds, Names, SetNames};
use openck_data::DataFs;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_papyrus::vmad::*;

fn scripts(list: &[Script], names: &dyn Names, ind: &str) {
    for s in list {
        println!("{ind}{} (флаги {})", show(&s.name), s.flags);
        for p in &s.properties {
            let mark = if p.flags == property_flag::REMOVED {
                " [removed]"
            } else {
                ""
            };
            println!(
                "{ind}  {} {} = {}{mark}",
                p.value.type_name(),
                show(&p.name),
                p.value.to_text(names)
            );
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let plugin = args.next().expect("имя плагина");
    let what = args.next().expect("FormID или editor ID");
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
    let ids = EditorIds::build(&set);
    let lib = openck_papyrus::pex::Library::new(&fs);
    let p = set
        .plugins
        .iter()
        .position(|l| l.entry.name.eq_ignore_ascii_case(&plugin))
        .expect("плагина нет в наборе");
    let sn = SetNames {
        set: &set,
        plugin: p,
        ids: &ids,
    };
    let want = u32::from_str_radix(what.trim_start_matches("0x"), 16)
        .ok()
        .or_else(|| sn.find(&what))
        .expect("нет такой формы");
    set.plugins[p].plugin.visit(|_, rec| {
        if rec.form_id().0 != want {
            return;
        }
        let fields = rec.fields().unwrap();
        for f in fields.iter().filter(|f| f.sig == VMAD) {
            let v = Vmad::decode(&f.data, rec.sig()).unwrap();
            println!(
                "{} {:08X}: VMAD версия {}, формат объектов {}",
                rec.sig(),
                want,
                v.version,
                v.object_format
            );
            scripts(&v.scripts, &sn, "  ");
            if let Some(fr) = &v.fragments {
                println!("  фрагменты: {}", show(fr.file()));
                for (s, func) in fr.functions() {
                    println!("    {}.{}", show(s), show(func));
                }
                if let Fragments::Quest(q) = fr {
                    for a in q.aliases.iter().flatten() {
                        println!("  алиас {}:", a.object.alias);
                        scripts(&a.scripts, &sn, "    ");
                    }
                }
            }
            let mut problems = check(&v, &sn, &|n| fs.exists(&pex_path(n)));
            problems.extend(check_properties(&v, &sn, &lib));
            for pr in problems {
                println!("  ! {pr}");
            }
        }
    });
}
