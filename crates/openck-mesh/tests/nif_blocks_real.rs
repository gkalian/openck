//! Parsing render blocks on all vanilla and mod models: every supported block parses exactly to the
//! end, the scene builds, triangle indices are within the vertices, rotation matrices are orthonormal.

use std::collections::BTreeMap;

use openck_data::bsa::Archive;
use openck_mesh::nif::blocks::{SUPPORTED, attr};
use openck_mesh::nif::{BS_VERSION_SSE, Nif, parse_block, scene};

#[derive(Default, Debug)]
struct Stats {
    files: usize,
    le: usize,
    meshes: usize,
    drawable: usize,
    skinned: usize,
    hidden: usize,
    no_material: usize,
    triangles: usize,
    bad_transforms: usize,
    partitions: usize,
    copy_mismatch: usize,
}

#[test]
fn render_blocks_parse_exactly() {
    let paths = openck_testdata::existing(&[
        "Skyrim - Meshes0.bsa",
        "Skyrim - Meshes1.bsa",
        "Dwarfsphere.bsa",
    ]);
    for path in paths {
        let a = Archive::open(&path).unwrap();
        let mut st = Stats::default();
        let mut by_type: BTreeMap<&str, usize> = BTreeMap::new();
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        let mut shader_types: BTreeMap<u32, usize> = BTreeMap::new();
        let mut attrs: BTreeMap<u16, usize> = BTreeMap::new();
        for i in 0..a.files.len() {
            let name = String::from_utf8_lossy(&a.files[i].name).to_lowercase();
            if !(name.ends_with(".nif") || name.ends_with(".btr") || name.ends_with(".bto")) {
                continue;
            }
            let full = String::from_utf8_lossy(&a.path_of(i)).into_owned();
            let nif = Nif::parse(&a.read(i).unwrap()).unwrap();
            st.files += 1;
            if nif.header.bs_version != BS_VERSION_SSE {
                st.le += 1;
                continue;
            }
            for b in &nif.blocks {
                if let Some(p) =
                    parse_block(b, BS_VERSION_SSE).unwrap_or_else(|e| panic!("{full}: {e}"))
                {
                    *by_type
                        .entry(SUPPORTED.iter().find(|t| **t == b.type_name).unwrap())
                        .or_default() += 1;
                    if let openck_mesh::nif::Parsed::Lighting(l) = &p {
                        *shader_types.entry(l.shader_type).or_default() += 1;
                    }
                    // SSE: partition triangles are already in shared buffer indices and equal the copy.
                    if let openck_mesh::nif::Parsed::SkinPartition(sp) = &p {
                        for part in &sp.partitions {
                            st.partitions += 1;
                            let local: Vec<[u16; 3]> = if part.strips.is_empty() {
                                part.triangles.clone()
                            } else {
                                part.strips
                                    .iter()
                                    .flat_map(|s| openck_mesh::nif::blocks::strip_triangles(s))
                                    .collect()
                            };
                            if local != part.triangles_copy {
                                st.copy_mismatch += 1;
                            }
                        }
                    }
                }
            }
            let sc = scene(&nif).unwrap_or_else(|e| panic!("{full}: {e}"));
            st.bad_transforms += sc.bad_transforms.len();
            for (_, t) in &sc.skipped {
                *skipped.entry(t.clone()).or_default() += 1;
            }
            for m in &sc.meshes {
                st.meshes += 1;
                *attrs.entry(m.shape.attributes()).or_default() += 1;
                let r = m.world.rotation;
                for (x, row) in r.iter().enumerate() {
                    for y in 0..3 {
                        let dot: f32 = (0..3).map(|k| row[k] * r[y][k]).sum();
                        let want = if x == y { 1.0 } else { 0.0 };
                        assert!(
                            (dot - want).abs() < 2e-2,
                            "{full}: {} поворот не ортонормирован: {r:?}",
                            m.name
                        );
                    }
                }
                if m.hidden {
                    st.hidden += 1;
                }
                if m.material.is_none() {
                    st.no_material += 1;
                }
                if m.is_skinned() {
                    st.skinned += 1;
                }
                if m.has_geometry() {
                    st.drawable += 1;
                    st.triangles += m.shape.triangles.len();
                    let n = m.shape.vertices.positions.len() as u16;
                    assert!(
                        m.shape.triangles.iter().flatten().all(|&v| v < n),
                        "{full}: {} — индекс вершины вне {n}",
                        m.name
                    );
                    let v = &m.shape.vertices;
                    if m.shape.attributes() & attr::UVS != 0 {
                        assert_eq!(v.uvs.len(), v.positions.len());
                    }
                }
            }
        }
        eprintln!("{}: {st:?}", path.display());
        eprintln!("  блоки: {by_type:?}");
        eprintln!("  типы BSLightingShaderProperty: {shader_types:?}");
        eprintln!(
            "  атрибуты вершин: {:?}",
            attrs
                .iter()
                .map(|(k, v)| format!("{k:#05x}:{v}"))
                .collect::<Vec<_>>()
        );
        eprintln!("  в дереве, но не разобраны: {skipped:?}");
        assert!(st.drawable > 0);
        assert_eq!(
            st.copy_mismatch, 0,
            "треугольники разделов не совпали с копией"
        );
    }
}
