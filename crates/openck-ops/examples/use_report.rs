//! Use Report from the command line: `cargo run --release -p openck-ops --example use_report -- <FormID hex>
//! [plugin…]`
//! with OPENCK_SKYRIM_DIR. The set is the implicit masters, Creation Club and the listed plugins (as in the game).

use openck_esp::Sig;
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_ops::refs::{RefIndex, Scope};

fn edid(r: &openck_esp::Record) -> String {
    r.fields()
        .ok()
        .and_then(|f| f.into_iter().find(|f| f.sig == Sig(*b"EDID")))
        .map(|f| String::from_utf8_lossy(f.data.strip_suffix(&[0]).unwrap_or(&f.data)).into_owned())
        .unwrap_or_default()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(id) = args
        .next()
        .and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok())
    else {
        eprintln!("use_report <FormID hex> [плагин…]");
        std::process::exit(2);
    };
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let plugins: Vec<(String, bool)> = args.map(|n| (n, true)).collect();
    let order = LoadOrder::build(&data, &plugins, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let idx = RefIndex::build(&set, Scope::Winners);
    let target = GlobalId(id);
    match set.winner(target) {
        Some((p, r)) => println!(
            "{target} {} \"{}\" ({})",
            r.sig(),
            edid(r),
            set.plugins[p].entry.name
        ),
        None => println!("{target}: такой формы в наборе нет"),
    }
    let users = idx.uses(target);
    println!("ссылаются: {}", users.len());
    for u in users {
        let (_, r) = set.winner(u.form).unwrap();
        println!(
            "  {} {} \"{}\" ({})",
            u.form,
            r.sig(),
            edid(r),
            set.plugins[u.plugin as usize].entry.name
        );
    }
}
