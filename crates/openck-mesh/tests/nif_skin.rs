//! Skinned meshes in the pose of the file's bones on the vanilla models.

use openck_data::bsa::Archive;
use openck_mesh::nif::{BS_VERSION_SSE, Mesh, Nif, scene, scene_posed};

fn bounds(m: &Mesh) -> ([f32; 3], [f32; 3]) {
    let mut b = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in m.shape.vertices.positions.iter().map(|&p| m.world.apply(p)) {
        for (k, x) in p.into_iter().enumerate() {
            b.0[k] = b.0[k].min(x);
            b.1[k] = b.1[k].max(x);
        }
    }
    b
}

fn away(a: &Mesh, b: &Mesh) -> f32 {
    let (a, b) = (bounds(a), bounds(b));
    (0..3).map(|k| (a.0[k] - b.0[k]).abs().max((a.1[k] - b.1[k]).abs())).fold(0.0, f32::max)
}

#[test]
fn parts_meet() {
    let paths = openck_testdata::existing(&["Skyrim - Meshes0.bsa"]);
    for path in paths {
        let a = Archive::open(&path).unwrap();
        let (mut skinned, mut moved, mut blended, mut far) = (0, 0, 0, Vec::new());
        let mut seen = 0;
        for i in 0..a.files.len() {
            let full = String::from_utf8_lossy(&a.path_of(i)).to_lowercase();
            // The faces of actors are thousands of files alike.
            if !full.ends_with(".nif") || !full.contains("actors") && !full.contains("armor") || full.contains("facegendata") {
                continue;
            }
            let nif = Nif::parse(&a.read(i).unwrap()).unwrap();
            if nif.header.bs_version != BS_VERSION_SSE {
                continue;
            }
            let (raw, posed) = (scene(&nif).unwrap(), scene_posed(&nif).unwrap());
            for (r, p) in raw.meshes.iter().zip(&posed.meshes).filter(|(r, _)| r.is_skinned() && r.has_geometry()) {
                skinned += 1;
                blended += usize::from(r.shape.vertices.positions != p.shape.vertices.positions);
                let d = away(r, p);
                assert!(d.is_finite(), "{full} {}", r.name);
                moved += usize::from(d > 1.0);
                if d > 300.0 {
                    far.push(format!("{full} {} {d}", r.name));
                }
            }
            if full.ends_with("actors\\bear\\character assets\\bear.nif") {
                seen += 1;
                let of = |s: &str| bounds(posed.meshes.iter().find(|m| m.name == s).unwrap());
                let (eyes, body) = (of("Eyes"), of("BearNew"));
                assert!((0..3).all(|k| eyes.0[k] > body.0[k] && eyes.1[k] < body.1[k]), "{eyes:?} {body:?}");
            }
            if full.ends_with("actors\\character\\character assets\\malebody_1.nif") {
                seen += 1;
                assert!(raw.meshes.iter().zip(&posed.meshes).all(|(r, p)| away(r, p) < 1.0));
            }
        }
        eprintln!("со скиннингом {skinned}: сдвинуто {moved}, согнуто {blended}; далеко: {far:#?}");
        assert_eq!(seen, 2);
    }
}
