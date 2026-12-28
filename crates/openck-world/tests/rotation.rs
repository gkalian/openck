//! The order of a reference's rotations, from object LOD. In BTO (`Meshes\Terrain\Tamriel\Objects`) the LOD models
//! of references already stand in their places: Bethesda's LOD generator transformed them the same way the engine does.
//! We place a reference's LOD model by its `DATA` in each of the orders and see which one matches the BTO.

use std::collections::HashMap;

use openck_data::DataFs;
use openck_mesh::nif::blocks::Transform as NifTransform;
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_world::transform::{Order, rotation_with};
use openck_world::*;

fn apply_nif(t: &NifTransform, v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| {
        t.translation[i] + t.scale * (0..3).map(|k| t.rotation[i][k] * v[k]).sum::<f32>()
    })
}

/// Vertices of all meshes of a model in its coordinate system.
fn model_vertices(fs: &DataFs, path: &str) -> Option<Vec<[f32; 3]>> {
    let b = fs.read(path).ok()??;
    let nif = openck_mesh::nif::Nif::parse(&b).ok()?;
    let sc = openck_mesh::nif::scene::scene(&nif).ok()?;
    let mut out = Vec::new();
    for m in &sc.meshes {
        out.extend(
            m.shape
                .vertices
                .positions
                .iter()
                .map(|v| apply_nif(&m.world, *v)),
        );
    }
    Some(out)
}

const BUCKET: f32 = 64.0;

struct Cloud {
    cells: HashMap<(i32, i32, i32), Vec<[f32; 3]>>,
}

impl Cloud {
    fn key(v: [f32; 3]) -> (i32, i32, i32) {
        (
            (v[0] / BUCKET).floor() as i32,
            (v[1] / BUCKET).floor() as i32,
            (v[2] / BUCKET).floor() as i32,
        )
    }
    fn nearest(&self, v: [f32; 3]) -> f32 {
        let (x, y, z) = Self::key(v);
        let mut best = f32::MAX;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    for p in self
                        .cells
                        .get(&(x + dx, y + dy, z + dz))
                        .into_iter()
                        .flatten()
                    {
                        let d = (0..3).map(|i| (p[i] - v[i]).powi(2)).sum::<f32>();
                        best = best.min(d);
                    }
                }
            }
        }
        best.sqrt()
    }
}

#[test]
fn rotation_order() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = vec![("Skyrim.esm".into(), true)];
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let world = World::build(&set).unwrap();
    let tamriel = GlobalId(0x3C);

    // References to STATs with LOD, noticeably rotated around at least two axes.
    let mut lod_of: HashMap<GlobalId, Option<String>> = HashMap::new();
    let mut picked = Vec::new();
    let mut ids: Vec<&RefInfo> = world.refs.values().collect();
    ids.sort_by_key(|r| r.id);
    for r in ids {
        let Some(w) = world.cells.get(&r.cell).and_then(|c| c.kind.world()) else {
            continue;
        };
        if w != tamriel || r.deleted || r.sig.0 != *b"REFR" {
            continue;
        }
        let big = r.transform.rot.iter().filter(|a| {
            let m = a.rem_euclid(std::f32::consts::FRAC_PI_2);
            m > 0.15 && m < std::f32::consts::FRAC_PI_2 - 0.15
        });
        if big.count() < 2 {
            continue;
        }
        let Some(base) = r.base else { continue };
        let lod = lod_of.entry(base).or_insert_with(|| {
            let rec = set.winner(base)?.1;
            if rec.sig().0 != *b"STAT" {
                return None;
            }
            let f = rec.fields().ok()?;
            let m = f.iter().find(|f| f.sig.0 == *b"MNAM")?;
            let s = m.data.get(..260)?;
            let s = &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())];
            (!s.is_empty())
                .then(|| format!("meshes\\{}", String::from_utf8_lossy(s).to_lowercase()))
        });
        if let Some(l) = lod.clone() {
            picked.push((r, l));
        }
    }
    eprintln!("кандидатов {}", picked.len());

    let orders = [Order::XYZ, Order::ZYX, Order::XYZccw, Order::ZYXccw];
    let mut wins = [0usize; 4];
    let mut tried = 0;
    let mut clouds: HashMap<(i32, i32), Option<Cloud>> = HashMap::new();
    let mut models: HashMap<String, Option<Vec<[f32; 3]>>> = HashMap::new();
    for (r, lod) in picked.iter().take(4000) {
        let (cx, cy) = grid_of(r.transform.pos[0], r.transform.pos[1]);
        let (bx, by) = (cx.div_euclid(4) * 4, cy.div_euclid(4) * 4);
        let cloud = clouds.entry((bx, by)).or_insert_with(|| {
            let p = format!("meshes\\terrain\\tamriel\\objects\\tamriel.4.{bx}.{by}.bto");
            let b = fs.read(&p).ok()??;
            let nif = openck_mesh::nif::Nif::parse(&b).ok()?;
            let sc = openck_mesh::nif::scene::scene(&nif).ok()?;
            let mut cells: HashMap<(i32, i32, i32), Vec<[f32; 3]>> = HashMap::new();
            for m in &sc.meshes {
                for v in &m.shape.vertices.positions {
                    let w = apply_nif(&m.world, *v);
                    cells.entry(Cloud::key(w)).or_default().push(w);
                }
            }
            Some(Cloud { cells })
        });
        let Some(cloud) = cloud else { continue };
        let Some(verts) = models
            .entry(lod.clone())
            .or_insert_with(|| model_vertices(&fs, lod))
        else {
            continue;
        };
        if verts.len() < 8 {
            continue;
        }
        let t = r.transform;
        let score: Vec<f32> = orders
            .iter()
            .map(|&o| {
                let m = rotation_with(t.rot, o);
                let mut d: Vec<f32> = verts
                    .iter()
                    .step_by((verts.len() / 64).max(1))
                    .map(|v| {
                        let w: [f32; 3] = std::array::from_fn(|i| {
                            t.pos[i] + t.scale * (0..3).map(|k| m[i][k] * v[k]).sum::<f32>()
                        });
                        cloud.nearest(w)
                    })
                    .collect();
                d.sort_by(f32::total_cmp);
                d[d.len() / 2]
            })
            .collect();
        tried += 1;
        let best = (0..4)
            .min_by(|&a, &b| score[a].total_cmp(&score[b]))
            .unwrap();
        // A win counts only if the best is noticeably better than the second and almost exact.
        let mut s = score.clone();
        s.sort_by(f32::total_cmp);
        if s[0] < 8.0 && s[1] > 3.0 * s[0].max(1.0) {
            wins[best] += 1;
        }
    }
    eprintln!(
        "проверено {tried}, побед: {:?}",
        orders.iter().zip(wins).collect::<Vec<_>>()
    );
    assert!(tried > 100);
    let others = wins[0] + wins[2] + wins[3];
    assert!(wins[1] > 10 * others.max(1), "движку соответствует не ZYX");
    // Transform::rotation uses the same order.
    let t = picked[0].0.transform;
    assert_eq!(t.rotation(), rotation_with(t.rot, Order::ZYX));
}
