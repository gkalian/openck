//! Collision of all game models: blocks parse to the last byte, compressed mesh triangles lie within the bounds
//! Havok wrote.

use std::collections::BTreeMap;

use openck_data::bsa::Archive;
use openck_mesh::nif::collision::{SCALE, Shape, collision, rigid_body, shape};
use openck_mesh::nif::{BS_VERSION_SSE, Nif};

#[test]
fn all_models() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut blocks: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    let mut errors: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let (mut models, mut with, mut tris, mut skipped) = (0, 0, 0usize, BTreeMap::<String, usize>::new());
    let (mut meshes, mut inside, mut tight) = (0, 0, 0);
    let mut layers: BTreeMap<u8, usize> = BTreeMap::new();
    let (mut near, mut compared) = (0, 0);
    let mut far = Vec::new();
    for name in ["Skyrim - Meshes0.bsa", "Skyrim - Meshes1.bsa", "Dwarfsphere.bsa", "legacyorsinium.bsa"] {
        let Ok(a) = Archive::open(data.join(name)) else { continue };
        for i in 0..a.files.len() {
            let path = String::from_utf8_lossy(&a.path_of(i)).into_owned();
            if !path.ends_with(".nif") {
                continue;
            }
            let b = a.read(i).unwrap();
            let Ok(n) = Nif::parse(&b) else { continue };
            if n.header.bs_version != BS_VERSION_SSE {
                continue;
            }
            models += 1;
            for (k, b) in n.blocks.iter().enumerate() {
                let is = b.type_name.starts_with("bhk");
                let r = match rigid_body(&n, k) {
                    Ok(Some(_)) => Ok(true),
                    Ok(None) => shape(b).map(|s| s.is_some()),
                    Err(e) => Err(e),
                };
                match r {
                    Ok(true) => blocks.entry(b.type_name.clone()).or_default()[0] += 1,
                    Ok(false) if is => blocks.entry(b.type_name.clone()).or_default()[1] += 1,
                    Ok(false) => {}
                    Err(e) => {
                        let x = errors.entry(b.type_name.clone()).or_insert((0, format!("{path}: {e}")));
                        x.0 += 1;
                    }
                }
                if let Ok(Some(Shape::CompressedData(d))) = shape(b) {
                    meshes += 1;
                    let t = d.triangles();
                    let mut lo = [f32::MAX; 3];
                    let mut hi = [f32::MIN; 3];
                    for v in t.iter().flat_map(|t| t.1) {
                        for c in 0..3 {
                            lo[c] = lo[c].min(v[c]);
                            hi[c] = hi[c].max(v[c]);
                        }
                    }
                    // Margin: the mesh step and the hull thickness.
                    let e = 0.02;
                    inside += (0..3).all(|c| t.is_empty() || lo[c] >= d.min[c] - e && hi[c] <= d.max[c] + e) as usize;
                    tight += (0..3).all(|c| t.is_empty() || (lo[c] - d.min[c]).abs() < e && (hi[c] - d.max[c]).abs() < e) as usize;
                }
            }
            let Ok(c) = collision(&n) else { continue };
            for (_, t) in &c.skipped {
                *skipped.entry(t.clone()).or_default() += 1;
            }
            if c.meshes.is_empty() {
                continue;
            }
            with += 1;
            tris += c.triangles();
            for m in &c.meshes {
                *layers.entry(m.layer).or_default() += 1;
            }
            // Fixed collision must lie where the visible model is: otherwise there is a units or rotation error.
            let fixed = c.meshes.iter().all(|m| m.fixed);
            let Ok(s) = openck_mesh::nif::scene(&n) else { continue };
            let seen: Vec<[f32; 3]> = s
                .meshes
                .iter()
                .filter(|m| !m.hidden && m.shape.skin < 0)
                .flat_map(|m| m.shape.vertices.positions.iter().map(|p| m.world.apply(*p)))
                .collect();
            if let (true, Some((lo, hi)), false) = (fixed, c.bounds(), seen.len() < 4) {
                let ext = |i: usize, f: fn(f32, f32) -> f32, z: f32| seen.iter().map(|v| v[i]).fold(z, f);
                compared += 1;
                let ok = (0..3).all(|k| {
                    let (a, b) = (ext(k, f32::min, f32::MAX), ext(k, f32::max, f32::MIN));
                    let size = (b - a).max(hi[k] - lo[k]).max(32.0);
                    (lo[k] - a).abs() < size * 0.5 && (hi[k] - b).abs() < size * 0.5
                });
                near += ok as usize;
                if !ok && far.len() < 12 {
                    far.push(format!("{path} {lo:?} {hi:?}"));
                }
            }
        }
    }
    for (t, [n, no]) in &blocks {
        eprintln!("  {t}: разобрано {n}, не умеем {no}");
    }
    for (t, (n, e)) in &errors {
        eprintln!("  ОШИБКА {t}: {n}, {e}");
    }
    eprintln!("моделей {models}, с коллизией {with}, треугольников {tris}, пропущено {skipped:?}; единица {SCALE}");
    eprintln!("сжатых сеток {meshes}: в габаритах Havok {inside}, ровно по ним {tight}");
    eprintln!("слои {layers:?}");
    eprintln!("коллизия там же, где модель: {near} из {compared}");
    far.iter().for_each(|f| eprintln!("   {f}"));
    assert!(errors.is_empty(), "{errors:?}");
    assert!(inside * 100 >= meshes * 99);
    assert!(near * 100 >= compared * 90);
}
