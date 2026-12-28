//! All DDS from vanilla archives: the header parses, the file size matches the mip layout.

use std::collections::BTreeMap;

use openck_data::bsa::Archive;
use openck_mesh::dds::Dds;

#[test]
fn every_vanilla_texture_layout_matches_file_size() {
    for path in openck_testdata::existing(&[
        "Skyrim - Textures0.bsa",
        "Skyrim - Textures3.bsa",
        "Skyrim - Interface.bsa",
    ]) {
        let a = Archive::open(&path).unwrap();
        let mut formats: BTreeMap<String, usize> = BTreeMap::new();
        let mut bad = Vec::new();
        for i in 0..a.files.len() {
            if !a.files[i].name.to_ascii_lowercase().ends_with(b".dds") {
                continue;
            }
            let bytes = a.read(i).unwrap();
            let name = String::from_utf8_lossy(&a.path_of(i)).into_owned();
            let d = Dds::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            *formats
                .entry(format!(
                    "{:?}{}",
                    d.format,
                    if d.cubemap { " cube" } else { "" }
                ))
                .or_default() += 1;
            if d.expected_len() != bytes.len() {
                bad.push((name, d.expected_len(), bytes.len()));
            }
        }
        eprintln!("{}: {formats:?}", path.display());
        assert!(
            bad.is_empty(),
            "{}: размер не сходится у {} файлов, первые: {:?}",
            path.display(),
            bad.len(),
            &bad[..bad.len().min(5)]
        );
    }
}
