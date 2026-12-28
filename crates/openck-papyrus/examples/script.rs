//! A summary of a script from the test set's Data: the `extends` chain, properties, functions.
//!
//! `cargo run --release -p openck-papyrus --example script -- <script name> [--functions]`

use openck_data::DataFs;
use openck_papyrus::pex::Library;
use openck_plugins::{LoadOrder, parse_ccc};

fn main() {
    let mut args = std::env::args().skip(1);
    let name = args.next().expect("имя скрипта");
    let functions = args.next().as_deref() == Some("--functions");
    let data = openck_testdata::data_dir().expect("нужен OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let lib = Library::new(&fs);
    let (chain, complete) = lib.chain(&name);
    if chain.is_empty() {
        println!("нет {}", openck_papyrus::pex::pex_path(&name));
        return;
    }
    let path: Vec<&str> = chain.iter().map(|s| s.name.as_str()).collect();
    let src = fs.source(&openck_papyrus::pex::pex_path(&name)).unwrap();
    println!(
        "{} ({}){}",
        path.join(" → "),
        fs.describe(src),
        if complete {
            ""
        } else {
            " → ? (PEX родителя нет)"
        }
    );
    for s in &chain {
        if !s.flags.is_empty() {
            println!("{}: флаги {:?}", s.name, s.flags);
        }
        for p in &s.properties {
            let kind = if p.auto {
                "Auto"
            } else if p.read_only {
                "только чтение"
            } else {
                "get/set"
            };
            let flags = if p.flags.is_empty() {
                String::new()
            } else {
                format!(" {}", p.flags.join(" "))
            };
            println!("  {}.{}: {} {kind}{flags}", s.name, p.name, p.ty);
        }
        if functions {
            for f in &s.functions {
                let params: Vec<String> =
                    f.params.iter().map(|(n, t)| format!("{t} {n}")).collect();
                let state = if f.state.is_empty() {
                    String::new()
                } else {
                    format!("[{}] ", f.state)
                };
                println!(
                    "  {state}{} {}({}){}{}",
                    f.ret,
                    f.name,
                    params.join(", "),
                    if f.global { " global" } else { "" },
                    if f.native { " native" } else { "" }
                );
            }
        }
    }
}
