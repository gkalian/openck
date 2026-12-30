//! Our archive against the one Archive.exe made of the same files. Samples: `2026-12-30-archive` in the
//! `OPENCK_CK_SAMPLES` folder (`Data` + `falmer archive.bsa`, packed from the CK; `mixed` — 20 kinds of files,
//! packed by script); without it the test is skipped.

use std::path::{Path, PathBuf};

use openck_data::bsa::{Archive, ArchiveBuilder, archive_flags::COMPRESSED};

fn files_in(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() { files_in(&p, out) } else { out.push(p) }
    }
}

fn check(root: &Path, sample: &Path) {
    let theirs = Archive::open(sample).unwrap();
    assert_ne!(theirs.header.archive_flags & COMPRESSED, 0);
    let mut b = ArchiveBuilder::new(theirs.header.archive_flags, theirs.header.file_flags);
    let mut files = Vec::new();
    files_in(root, &mut files);
    for p in &files {
        let data = std::fs::read(p).unwrap();
        // Archive.exe leaves empty files out and compresses all the others, sound too.
        if !data.is_empty() {
            let path = p.strip_prefix(root).unwrap().to_str().unwrap();
            b.add_with(path.as_bytes(), openck_data::bsa::Payload::Data(data), Some(true)).unwrap();
        }
    }
    let out = std::env::temp_dir().join(format!("openck-archive-exe-{}-{}", std::process::id(), theirs.files.len()));
    b.write(&mut std::io::BufWriter::new(std::fs::File::create(&out).unwrap())).unwrap();
    let ours = Archive::open(&out).unwrap();
    let (a, z) = (std::fs::read(&out).unwrap(), std::fs::read(sample).unwrap());

    assert_eq!(ours.files.len(), theirs.files.len());
    let mut same = 0;
    for i in 0..ours.files.len() {
        let name = String::from_utf8_lossy(&ours.path_of(i)).into_owned();
        assert_eq!(ours.path_of(i), theirs.path_of(i), "order of files");
        assert!(theirs.is_compressed(i), "{name}");
        assert_eq!(ours.read(i).unwrap(), theirs.read(i).unwrap(), "{name}");
        let (x, y) = (ours.read_stored(i).unwrap(), theirs.read_stored(i).unwrap());
        assert_eq!(x[..10], y[..10], "{name}: LZ4 frame header");
        if x == y { same += 1 } else { eprintln!("{name}: {} vs {}", x.len(), y.len()) }
    }
    // The header holds no sizes of bodies, so it is the same byte for byte.
    assert_eq!(a[..36], z[..36]);
    let diff = a.iter().zip(&z).filter(|(x, y)| x != y).count();
    eprintln!("{}: {same} of {} bodies byte-exact, {diff} bytes differ, {} vs {}", sample.display(), ours.files.len(), a.len(), z.len());
    assert!(a.len() as f64 <= z.len() as f64 * 1.01);
    std::fs::remove_file(&out).ok();
}

#[test]
fn same_as_archive_exe() {
    let Some(dir) = openck_testdata::ck_sample("2026-12-30-archive") else { return };
    check(&dir.join("Data"), &dir.join("falmer archive.bsa"));
    check(&dir.join("mixed/Data"), &dir.join("mixed/mixed.bsa"));
}
