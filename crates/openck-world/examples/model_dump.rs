//! Debugging: a model's meshes (bounds, sphere, shader), blocks with animation parts, rigid bodies and particle systems —
//! `cargo run --release -p openck-world --example model_dump -- <meshes path> [plugin]` with OPENCK_SKYRIM_DIR.

use openck_data::DataFs;
use openck_plugins::{LoadOrder, parse_ccc};

fn main() {
    let path = std::env::args().nth(1).expect("путь к модели");
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    // The plugin whose archives hold the model.
    let plugin = std::env::args().nth(2).unwrap_or_else(|| "Skyrim.esm".into());
    let order = LoadOrder::build(&data, &[(plugin, true)], &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let b = fs.read(&path).unwrap().unwrap();
    let nif = openck_mesh::nif::Nif::parse(&b).unwrap();
    let sc = openck_mesh::nif::scene::scene_from_root(&nif).unwrap();
    println!("меши: {:?}", openck_world::bounds::scene_bounds(&sc));
    for m in &sc.meshes {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let (mut llo, mut lhi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &m.shape.vertices.positions {
            let q = m.world.apply(*p);
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
                llo[k] = llo[k].min(p[k]);
                lhi[k] = lhi[k].max(p[k]);
            }
        }
        println!("  локально {llo:?}..{lhi:?}, сдвиг {:?}, поворот {:?}", m.world.translation, m.world.rotation);
        let mat = match &m.material {
            Some(openck_mesh::nif::scene::Material::Lighting { .. }) => "lighting",
            Some(_) => "другой",
            None => "-",
        };
        println!(
            "меш {} {:?} скрыт {} контроллер {} {mat} сфера {:?} масштаб {} вершины {lo:?}..{hi:?}",
            m.block, m.name, m.hidden, m.shape.av.net.controller, m.shape.bound, m.world.scale
        );
    }
    for (i, bl) in nif.blocks.iter().enumerate() {
        match openck_mesh::nif::animation::part(bl) {
            Ok(Some(p)) => {
                let t = format!("{p:?}");
                println!("блок {i} {} {}", bl.type_name, &t[..t.len().min(300)]);
            }
            _ => {
                if let Ok(Some(b)) = openck_mesh::nif::collision::rigid_body(&nif, i) {
                    println!("блок {i} {} движение {} масса {} t {:?} r {:?}", bl.type_name, b.motion, b.mass, b.translation, b.rotation);
                } else if let Ok(Some(openck_mesh::nif::blocks::Parsed::Node(n))) = openck_mesh::nif::blocks::parse_block(bl, nif.header.bs_version) {
                    let name = nif.string(n.av.net.name).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
                    println!("блок {i} {} {name:?} дети {:?} {:?} коллизия {}", bl.type_name, n.children, n.av.transform, n.av.collision);
                } else {
                    println!("блок {i} {}", bl.type_name)
                }
            }
        }
    }
    for (i, t) in &sc.skipped {
        println!("пропущен {i} {t}");
    }
    for s in openck_mesh::nif::particles::systems(&nif).unwrap() {
        println!("система {} скрыта {} world {:?} сфера {:?}", s.block, s.hidden, s.world, s.system.bound);
        for m in &s.modifiers {
            match &m.action {
                openck_mesh::nif::particles::Action::Emit(e) => println!("  emit скорость {:?} радиус {:?} жизнь {:?} форма {:?}", e.speed, e.radius, e.life, e.shape),
                a => println!("  {a:?}"),
            }
        }
    }
}
