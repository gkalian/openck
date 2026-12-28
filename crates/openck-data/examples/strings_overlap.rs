//! Debugging: whether string IDs overlap between .STRINGS/.DLSTRINGS/.ILSTRINGS of one plugin —
//! `cargo run -p openck-data --example strings_overlap` with OPENCK_SKYRIM_DIR.

use std::collections::HashSet;

use openck_data::DataFs;
use openck_plugins::{LoadOrder, parse_ccc};
use openck_data::stringtable::{Kind, StringTable};

fn main() {
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[], &parse_ccc(&ccc)).unwrap();
    let (fs, settings) = DataFs::for_game(root, &order).unwrap();
    for e in &order.entries {
        let stem = e.name.rsplit_once('.').unwrap().0.to_lowercase();
        let mut sets = Vec::new();
        for (kind, ext) in [
            (Kind::Strings, "strings"),
            (Kind::DlStrings, "dlstrings"),
            (Kind::IlStrings, "ilstrings"),
        ] {
            let path = format!("strings\\{stem}_{}.{ext}", settings.language);
            let ids: HashSet<u32> = match fs.read(&path).unwrap() {
                Some(b) => StringTable::parse(kind, &b)
                    .unwrap()
                    .iter()
                    .map(|(id, _)| id)
                    .collect(),
                None => HashSet::new(),
            };
            sets.push((ext, ids));
        }
        let mut overlaps = Vec::new();
        for i in 0..3 {
            for j in i + 1..3 {
                let n = sets[i].1.intersection(&sets[j].1).count();
                if n > 0 {
                    overlaps.push(format!("{}∩{} = {n}", sets[i].0, sets[j].0));
                }
            }
        }
        println!(
            "{}: {} / {} / {} строк; пересечения: {}",
            e.name,
            sets[0].1.len(),
            sets[1].1.len(),
            sets[2].1.len(),
            if overlaps.is_empty() {
                "нет".to_string()
            } else {
                overlaps.join(", ")
            }
        );
    }
}
