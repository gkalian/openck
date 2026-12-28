//! All NIF/BTR/BTO from vanilla archives: parsing the container and writing byte for byte.

use std::collections::BTreeMap;

use openck_data::bsa::Archive;
use openck_mesh::nif::Nif;

#[test]
fn every_vanilla_mesh_roundtrips() {
    for path in openck_testdata::existing(&[
        "Skyrim - Meshes0.bsa",
        "Skyrim - Meshes1.bsa",
        "Skyrim - Animations.bsa",
        "Dwarfsphere.bsa",
    ]) {
        let a = Archive::open(&path).unwrap();
        let mut types: BTreeMap<String, usize> = BTreeMap::new();
        let mut bs: BTreeMap<u32, usize> = BTreeMap::new();
        let mut le_examples = Vec::new();
        for i in 0..a.files.len() {
            let name = String::from_utf8_lossy(&a.files[i].name).to_lowercase();
            if !(name.ends_with(".nif") || name.ends_with(".btr") || name.ends_with(".bto")) {
                continue;
            }
            let full = String::from_utf8_lossy(&a.path_of(i)).into_owned();
            let bytes = a.read(i).unwrap();
            let nif = Nif::parse(&bytes).unwrap_or_else(|e| panic!("{full}: {e}"));
            assert!(nif.to_bytes() == bytes, "{full}: не байт в байт");
            for b in &nif.blocks {
                *types.entry(b.type_name.clone()).or_default() += 1;
            }
            *bs.entry(nif.header.bs_version).or_default() += 1;
            if nif.header.bs_version != openck_mesh::nif::BS_VERSION_SSE && le_examples.len() < 3 {
                le_examples.push(full);
            }
        }
        eprintln!(
            "{}: BSVER {bs:?}, {} типов блоков — байт в байт; LE-примеры: {le_examples:?}",
            path.display(),
            types.len()
        );
    }
}
