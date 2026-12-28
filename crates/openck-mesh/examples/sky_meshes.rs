//! The shapes of the sky models: sizes, colours, texture coordinates, materials.
//! `cargo run --release -p openck-mesh --example sky_meshes -- meshes/sky/clouds.nif…`
use openck_data::DataFs;
use openck_mesh::nif::{Nif, scene};

fn main() {
    let data = std::path::PathBuf::from(std::env::var("OPENCK_SKYRIM_DIR").expect("OPENCK_SKYRIM_DIR")).join("Data");
    let archives = std::fs::read_dir(&data).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok());
    let archives: Vec<String> = archives.filter(|n| n.starts_with("Skyrim - ") && n.ends_with(".bsa")).collect();
    let fs = DataFs::open(&data, &archives).unwrap();
    for p in std::env::args().skip(1) {
        println!("== {p}");
        let Some(bytes) = fs.read(&p).unwrap() else { continue };
        let n = Nif::parse(&bytes).unwrap();
        for m in scene(&n).unwrap().meshes {
            let v = &m.shape.vertices;
            let mut b = [[f32::MAX; 3], [f32::MIN; 3]];
            for q in &v.positions {
                for (i, x) in q.iter().enumerate() {
                    (b[0][i], b[1][i]) = (b[0][i].min(*x), b[1][i].max(*x));
                }
            }
            println!("{} vertices {} triangles {} box {b:?} at {:?} scale {}", m.name, v.positions.len(), m.shape.triangles.len(), m.world.translation, m.world.scale);
            for i in (0..v.positions.len()).step_by((v.positions.len() / 10).max(1)) {
                println!("   {:?} uv {:?} colour {:?}", v.positions[i], v.uvs.get(i), v.colors.get(i));
            }
            println!("   hidden {} {:?} {:?}", m.hidden, m.material, m.alpha);
        }
    }
}
