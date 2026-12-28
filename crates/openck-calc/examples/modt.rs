//! Report: how the MODT of a plugin's records differs from the one computed from the model.
//! `cargo run --release -p openck-calc --example modt -- Skyrim.esm [how many to show]`

use openck_calc::modt;
use openck_data::DataFs;
use openck_mesh::nif::Nif;
use openck_plugins::{LoadOrder, parse_ccc};

fn main() {
    let name = std::env::args().nth(1).unwrap_or("Skyrim.esm".into());
    let limit: usize = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(20);
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[(name.clone(), true)], &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let plugin = openck_esp::Plugin::open(data.join(&name)).unwrap();
    let (mut all, mut empty, mut same, mut dir) = (0, 0, 0, 0);
    let mut shown = 0;
    for r in plugin.records() {
        if r.header.form_version < 40 || openck_esp::is_nested_type(r.sig()) {
            continue;
        }
        let Ok(fields) = r.fields() else { continue };
        for w in fields.windows(2) {
            if w[0].sig.0 != *b"MODL" || w[1].sig.0 != *b"MODT" {
                continue;
            }
            let Some(have) = modt::Modt::decode(&w[1].data) else { continue };
            let path = String::from_utf8_lossy(&w[0].data);
            let path = format!("meshes\\{}", path.trim_end_matches('\0').to_lowercase());
            let Ok(Some(b)) = fs.read(&path) else { continue };
            let Ok(nif) = Nif::parse(&b) else { continue };
            let want = modt::Modt::of_nif(&nif);
            all += 1;
            empty += have.textures.is_empty() as usize;
            same += want.same_set(&have) as usize;
            dir += (want.textures.iter().collect::<std::collections::HashSet<_>>().len() == have.textures.len()) as usize;
            if want.same_set(&have) || have.textures.is_empty() || shown >= limit {
                continue;
            }
            shown += 1;
            println!("{} {} v{} {path} (bs {})", r.sig(), r.form_id(), r.header.form_version, nif.header.bs_version);
            for t in nif.texture_refs() {
                let h = modt::hash(&t.path);
                let n = have.textures.iter().filter(|x| **x == h).count();
                println!("   {n} {} {}", nif.blocks[t.block].type_name, String::from_utf8_lossy(&t.path));
            }
            let alien = have.textures.iter().filter(|x| !want.textures.contains(x)).count();
            println!("   чужих {alien}, узлы CK {:?} / мы {:?}", have.addons, want.addons);
        }
    }
    println!("всего {all}, пустых {empty}, тот же состав {same}, то же число {dir}");
}
