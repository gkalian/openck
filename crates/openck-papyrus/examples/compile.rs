//! Compile a script with the installation's compiler and show errors by file.
//!
//! `cargo run --release -p openck-papyrus --example compile -- <file.psc | name | folder> [-o <folder>] [-i
//! <folder>]...`
//!
//! Without `-o` PEX files go into a temporary folder, `Data\Scripts` is not touched. `-i` adds the mod's source
//! folders (they come before SKSE and vanilla). A folder compiles all `.psc` (`-all`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use openck_papyrus::{Compiler, Target};

fn main() {
    let mut args = std::env::args().skip(1);
    let what = args.next().expect("файл, имя скрипта или папка");
    let mut out = std::env::temp_dir().join("openck-papyrus-out");
    let mut imports: Vec<PathBuf> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-o" => out = args.next().expect("папка после -o").into(),
            "-i" => imports.push(args.next().expect("папка после -i").into()),
            x => panic!("непонятный аргумент {x}"),
        }
    }
    let data = openck_testdata::data_dir().expect("нужен OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let p = PathBuf::from(&what);
    let target = if p.is_dir() {
        Target::Folder(p)
    } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("psc")) {
        if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            imports.insert(0, dir.to_path_buf());
        }
        Target::File(p)
    } else {
        Target::Name(what)
    };
    if let Target::Folder(d) = &target {
        imports.insert(0, d.clone());
    }
    let mut c = Compiler::for_game(root, &imports).unwrap();
    c.output = out;
    println!(
        "import: {}",
        c.imports
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("; ")
    );
    println!("вывод:  {}", c.output.display());
    let r = c.run(&target).unwrap();
    let o = &r.output;
    let mut by_file: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for d in &o.diagnostics {
        by_file
            .entry(d.file.clone().unwrap_or_else(|| "<без файла>".into()))
            .or_default()
            .push(d);
    }
    for (f, mut ds) in by_file {
        ds.sort_by_key(|d| (d.line, d.column));
        println!("{f}");
        for d in ds {
            let at = if d.whole_file() {
                "весь файл".to_string()
            } else {
                format!("{}:{}", d.line, d.column)
            };
            println!("  {at:>9}  {:?}: {}", d.kind, d.message);
        }
    }
    for l in &o.other {
        println!("? {l}");
    }
    match o.totals {
        Some((n, s, f)) => println!("файлов {n}: собрано {s}, с ошибками {f}; {:?}", r.elapsed),
        None => println!("итога нет; код выхода {:?}", r.exit_code),
    }
}
