//! Writing BSA on real archives: repacking without changes is byte-exact; a new archive built from unpacked
//! files reads back without loss.

use std::fs::File;
use std::io::{BufReader, Read, Write};

use openck_data::bsa::{Archive, ArchiveBuilder, presets};

/// A writer that compares the stream with a file (without loading gigabytes into memory).
struct Compare {
    file: BufReader<File>,
    pos: u64,
    mismatch: Option<u64>,
    buf: Vec<u8>,
}

impl Write for Compare {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.mismatch.is_none() {
            self.buf.resize(data.len(), 0);
            let n = read_up_to(&mut self.file, &mut self.buf)?;
            if let Some(i) = (0..n).find(|&i| self.buf[i] != data[i]) {
                self.mismatch = Some(self.pos + i as u64);
            } else if n < data.len() {
                self.mismatch = Some(self.pos + n as u64);
            }
        }
        self.pos += data.len() as u64;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn read_up_to(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

#[test]
fn rebuild_without_changes_is_byte_exact() {
    for path in openck_testdata::existing(&[
        "Skyrim - Meshes0.bsa",
        "Skyrim - Meshes1.bsa",
        "Skyrim - Textures0.bsa",
        "Skyrim - Interface.bsa",
        "Skyrim - Misc.bsa",
        "Skyrim - Sounds.bsa",
        "Skyrim - Animations.bsa",
        "Skyrim - Shaders.bsa",
        "Dwarfsphere.bsa",
        "Dwarfsphere - Textures.bsa",
        "legacyorsinium.bsa",
        "ccBGSSSE001-Fish.bsa",
        "_ResourcePack.bsa",
    ]) {
        let a = Archive::open(&path).unwrap();
        let b = ArchiveBuilder::from_archive(&a).unwrap();
        let mut cmp = Compare {
            file: BufReader::with_capacity(1 << 20, File::open(&path).unwrap()),
            pos: 0,
            mismatch: None,
            buf: Vec::new(),
        };
        b.write(&mut cmp).unwrap();
        let len = std::fs::metadata(&path).unwrap().len();
        assert_eq!(
            cmp.mismatch,
            None,
            "{}: первое отличие на байте",
            path.display()
        );
        assert_eq!(cmp.pos, len, "{}: другая длина", path.display());
        eprintln!("{}: {} файлов — байт в байт", path.display(), a.files.len());
    }
}

#[test]
fn new_archive_reads_back() {
    let tmp = std::env::temp_dir().join(format!("openck-bsa-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    // (source, flags of the new archive, how many files to take)
    for (src, flags, take) in [
        ("Skyrim - Meshes0.bsa", presets::MESHES, 2000),
        ("Skyrim - Textures0.bsa", presets::TEXTURES, 300),
        ("Skyrim - Sounds.bsa", presets::MESHES, 200), // sound in a compressed archive: the toggle bit
        ("Skyrim - Misc.bsa", presets::UNCOMPRESSED, 2000),
    ] {
        let Some(p) = openck_testdata::data_file(src) else {
            continue;
        };
        let a = Archive::open(&p).unwrap();
        let mut files = Vec::new();
        let mut b = ArchiveBuilder::new(flags, a.header.file_flags);
        // Take files from the end: otherwise they all come from one or two folders.
        for i in (0..a.files.len())
            .rev()
            .step_by((a.files.len() / take).max(1))
        {
            let path = a.path_of(i);
            let data = a.read(i).unwrap();
            b.add(&path, data.clone()).unwrap();
            files.push((path, data, a.files[i].stored_size()));
        }
        let out = tmp.join(src);
        let mut f = std::io::BufWriter::new(File::create(&out).unwrap());
        b.write(&mut f).unwrap();
        f.flush().unwrap();
        drop(f);

        let n = Archive::open(&out).unwrap();
        assert_eq!(n.files.len(), files.len());
        assert!(n.folders.windows(2).all(|w| w[0].hash < w[1].hash));
        let (mut ours, mut theirs) = (0u64, 0u64);
        for (path, data, stored) in &files {
            let i = n.find(&String::from_utf8_lossy(path)).unwrap();
            assert_eq!(
                &n.read(i).unwrap(),
                data,
                "{}",
                String::from_utf8_lossy(path)
            );
            let is_sound = path.ends_with(b".wav") || path.ends_with(b".xwm");
            assert_eq!(n.is_compressed(i), flags & 4 != 0 && !is_sound);
            ours += n.files[i].stored_size() as u64;
            theirs += *stored as u64;
        }
        // Compression as Bethesda's (LZ4 HC 9): the size is at most 1 % larger than the original.
        assert!(
            ours as f64 <= theirs as f64 * 1.01,
            "{src}: сжатие хуже ванили: {ours} против {theirs}"
        );
        eprintln!(
            "{src}: {} файлов прочитаны обратно; объём наш/исходный = {:.3}",
            files.len(),
            ours as f64 / theirs as f64
        );
    }
    std::fs::remove_dir_all(&tmp).ok();
}
