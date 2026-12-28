//! Debugging: meshes without a material in an archive, `cargo run -p openck-mesh --example no_material --
//! <archive.bsa>`:
//! by file extension and by what the shader refers to (−1 or a block of which type).

use std::collections::BTreeMap;

use openck_data::bsa::Archive;
use openck_mesh::nif::{Nif, scene};

fn main() {
    let path = std::env::args().nth(1).expect("архив");
    let a = Archive::open(&path).unwrap();
    let mut by: BTreeMap<(String, String), (usize, String)> = BTreeMap::new();
    for i in 0..a.files.len() {
        let name = String::from_utf8_lossy(&a.files[i].name).to_lowercase();
        let ext = name.rsplit('.').next().unwrap_or("").to_string();
        if !matches!(ext.as_str(), "nif" | "btr" | "bto") {
            continue;
        }
        let nif = Nif::parse(&a.read(i).unwrap()).unwrap();
        let Ok(sc) = scene(&nif) else { continue };
        for m in sc.meshes.iter().filter(|m| m.material.is_none()) {
            let target = usize::try_from(m.shape.shader)
                .ok()
                .and_then(|s| nif.blocks.get(s))
                .map_or("нет (−1)".to_string(), |b| b.type_name.clone());
            let e = by
                .entry((ext.clone(), target))
                .or_insert((0, String::new()));
            e.0 += 1;
            if e.1.is_empty() {
                e.1 = String::from_utf8_lossy(&a.path_of(i)).into_owned();
            }
        }
    }
    for ((ext, t), (n, ex)) in by {
        println!("{n:>6}  .{ext}  shader → {t}  (пример: {ex})");
    }
}
