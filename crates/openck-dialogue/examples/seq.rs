//! Generate or check a plugin's SEQ.
//!
//! `seq <plugin.esp> [<output folder>]`: without a folder, compares with `Seq\<plugin>.seq` next to the
//! plugin; with a folder, writes `<folder>\Seq\<plugin>.seq`. A folder inside the game's Data is not accepted.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(plugin) = args.first().map(PathBuf::from) else {
        eprintln!("использование: seq <плагин> [<папка для записи>]");
        std::process::exit(2);
    };
    let name = plugin.file_name().unwrap().to_string_lossy().into_owned();
    let p = openck_esp::Plugin::open(&plugin).expect("плагин не читается");
    let want = openck_dialogue::seq::quests(&p).expect("квесты не разбираются");
    println!("{name}: SGE-квестов {}", want.len());
    for f in &want {
        println!("  {:08X}", f.0);
    }
    match args.get(1).map(PathBuf::from) {
        Some(out) => {
            if out
                .components()
                .any(|c| c.as_os_str().eq_ignore_ascii_case("Data"))
            {
                eprintln!("в папку Data не пишем: укажи папку вне игры");
                std::process::exit(2);
            }
            match openck_dialogue::seq::write(&out, &name, &want).expect("запись") {
                Some(p) => println!("записан {}", p.display()),
                None => println!("SGE-квестов нет — SEQ не нужен"),
            }
        }
        None => {
            let seq = plugin.with_file_name(openck_dialogue::seq::path(&name));
            match std::fs::read(&seq) {
                Ok(b) => {
                    let d = openck_dialogue::seq::diff(&want, &openck_dialogue::seq::decode(&b).expect("SEQ"));
                    if d.is_current() {
                        println!("{}: актуален", seq.display());
                    } else {
                        println!("{}: устарел — {d:?}", seq.display());
                    }
                }
                Err(_) => println!("{}: нет файла (возможно, лежит в архиве)", seq.display()),
            }
        }
    }
}
