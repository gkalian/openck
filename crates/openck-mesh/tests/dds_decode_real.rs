//! Decoding all vanilla DDS (Textures0, Textures3, Interface) and mods. A check of substance: mips are
//! downscaled copies, so the average color of the first mip is close to that of the last one. Broken decoding
//! (wrong block format, shifted data) fails this check.

use std::collections::BTreeMap;

use openck_data::bsa::Archive;
use openck_mesh::dds::{Dds, Image};

fn mean(img: &Image) -> [f64; 4] {
    let n = (img.width * img.height) as f64;
    let mut s = [0f64; 4];
    for p in img.rgba.as_chunks::<4>().0 {
        for c in 0..4 {
            s[c] += p[c] as f64;
        }
    }
    s.map(|v| v / n)
}

#[test]
fn every_texture_decodes_and_mips_agree() {
    let paths = openck_testdata::existing(&[
        "Skyrim - Textures0.bsa",
        "Skyrim - Textures3.bsa",
        "Skyrim - Interface.bsa",
        "Dwarfsphere - Textures.bsa",
        "legacyorsinium - textures.bsa",
        "ccBGSSSE025-AdvDSGS.bsa",
        "ccBGSSSE001-Fish.bsa",
        "_ResourcePack.bsa",
    ]);
    for path in paths {
        let a = Archive::open(&path).unwrap();
        // format → (files, with mips, mips mismatched)
        let mut st: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
        let mut bad_examples = Vec::new();
        for i in 0..a.files.len() {
            if !a.files[i].name.to_ascii_lowercase().ends_with(b".dds") {
                continue;
            }
            let name = String::from_utf8_lossy(&a.path_of(i)).into_owned();
            let bytes = a.read(i).unwrap();
            let d = Dds::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            let key = format!("{:?}{}", d.format, if d.signed { " signed" } else { "" });
            let e = st.entry(key).or_default();
            e.0 += 1;
            for face in 0..d.faces() {
                let top = d
                    .decode(&bytes, face, 0)
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(top.rgba.len(), (d.width * d.height * 4) as usize);
                // The last mip is at least 4×4: smaller ones have a BCn block for 1–2 pixels, so the comparison is
                // noisy.
                let last = (0..d.mip_count)
                    .rev()
                    .find(|&m| (d.width >> m) >= 4 && (d.height >> m) >= 4)
                    .unwrap_or(0);
                if face == 0 && last >= 3 {
                    e.1 += 1;
                    let small = d.decode(&bytes, face, last).unwrap();
                    let (x, y) = (mean(&top), mean(&small));
                    let diff = (0..4).map(|c| (x[c] - y[c]).abs()).fold(0.0, f64::max);
                    if diff > 24.0 {
                        e.2 += 1;
                        if bad_examples.len() < 5 {
                            bad_examples.push(format!("{name} {:?}: {x:.0?} / {y:.0?}", d.format));
                        }
                    }
                }
            }
        }
        eprintln!(
            "{}: формат → (файлов, с мипами, мипы не сошлись) {st:?}",
            path.display()
        );
        for b in &bad_examples {
            eprintln!("  {b}");
        }
        let (with_mips, bad): (usize, usize) =
            st.values().fold((0, 0), |a, v| (a.0 + v.1, a.1 + v.2));
        assert!(
            bad * 100 <= with_mips,
            "{}: мипы не сошлись у {bad} из {with_mips}",
            path.display()
        );
    }
}
