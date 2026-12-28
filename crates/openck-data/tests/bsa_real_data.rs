//! Checks on vanilla archives (docs/formats/bsa.md). Without OPENCK_SKYRIM_DIR: SKIP.

use openck_data::bsa::{Archive, hash_file, hash_folder};

const ARCHIVES: &[&str] = &[
    "Skyrim - Meshes0.bsa",
    "Skyrim - Meshes1.bsa",
    "Skyrim - Textures0.bsa",
    "Skyrim - Interface.bsa",
    "Skyrim - Misc.bsa",
    "Skyrim - Sounds.bsa",
    "Skyrim - Voices_en0.bsa",
    "Skyrim - Animations.bsa",
    "Skyrim - Shaders.bsa",
    "Dwarfsphere.bsa",
];

#[test]
fn hashes_match_for_every_folder_and_file() {
    for path in openck_testdata::existing(ARCHIVES) {
        let a = Archive::open(&path).unwrap();
        assert_eq!(a.files.len(), a.header.file_count as usize);
        for f in &a.folders {
            assert_eq!(
                hash_folder(&f.name),
                f.hash,
                "{}: папка {}",
                path.display(),
                String::from_utf8_lossy(&f.name)
            );
        }
        for fe in &a.files {
            assert_eq!(
                hash_file(&fe.name),
                fe.hash,
                "{}: файл {}",
                path.display(),
                String::from_utf8_lossy(&fe.name)
            );
        }
        // The game uses binary search, so hash order is required.
        assert!(
            a.folders.windows(2).all(|w| w[0].hash < w[1].hash),
            "папки не отсортированы"
        );
        for f in &a.folders {
            let fs = &a.files[f.files.clone()];
            assert!(
                fs.windows(2).all(|w| w[0].hash < w[1].hash),
                "файлы папки не отсортированы"
            );
        }
        eprintln!(
            "{}: {} папок, {} файлов, хэши совпали",
            path.display(),
            a.folders.len(),
            a.files.len()
        );
    }
}

/// Unpack all files of compressed mesh/texture archives and all files of uncompressed ones: sizes match.
#[test]
fn every_file_reads() {
    for path in openck_testdata::existing(&[
        "Skyrim - Meshes0.bsa",
        "Skyrim - Textures0.bsa",
        "Skyrim - Interface.bsa",
        "Skyrim - Misc.bsa",
        "Skyrim - Animations.bsa",
    ]) {
        let a = Archive::open(&path).unwrap();
        let mut total = 0usize;
        for i in 0..a.files.len() {
            let data = a
                .read(i)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            total += data.len();
        }
        eprintln!(
            "{}: прочитано {} файлов, {} МБ",
            path.display(),
            a.files.len(),
            total >> 20
        );
    }
}

#[test]
fn find_known_files() {
    let Some(p) = openck_testdata::data_file("Skyrim - Misc.bsa") else {
        return;
    };
    let a = Archive::open(p).unwrap();
    let i = a.find("Scripts/Actor.pex").expect("scripts\\actor.pex");
    let pex = a.read(i).unwrap();
    assert_eq!(&pex[0..4], &[0xFA, 0x57, 0xC0, 0xDE]);

    let Some(p) = openck_testdata::data_file("Skyrim - Meshes0.bsa") else {
        return;
    };
    let a = Archive::open(p).unwrap();
    let i = a
        .files
        .iter()
        .position(|f| f.name.ends_with(b".nif"))
        .unwrap();
    let nif = a.read(i).unwrap();
    assert!(nif.starts_with(b"Gamebryo File Format, Version 20.2.0.7\n"));
}
