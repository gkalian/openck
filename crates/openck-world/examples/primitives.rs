//! What the CK writes for references with a primitive (XPRM): the subrecords, the shape, the colour and the flags, by the
//! base object. `cargo run --release -p openck-world --example primitives -- Skyrim.esm`
use std::collections::BTreeMap;

use openck_esp::{Plugin, REF_TYPES};

fn main() {
    let d = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let names: Vec<String> = std::env::args().skip(1).collect();
    for name in names {
        let p = Plugin::parse(std::fs::read(d.join(&name)).unwrap().into()).unwrap();
        let mut base = BTreeMap::new();
        for r in p.records() {
            if matches!(&r.sig().0, b"ACTI" | b"STAT" | b"TXST" | b"SOUN" | b"ASPC" | b"MSTT") {
                let f = r.fields().unwrap();
                let e = f.iter().find(|f| f.sig.0 == *b"EDID").map(|f| String::from_utf8_lossy(&f.data).trim_end_matches('\0').to_string());
                base.insert(r.form_id().0, (r.sig().to_string(), e.unwrap_or_default()));
            }
        }
        // By the base: engine objects one by one, the others by type.
        let mut all: BTreeMap<String, Vec<(String, u32)>> = BTreeMap::new();
        for r in p.records().iter().filter(|r| REF_TYPES.contains(&r.sig())) {
            let f = r.fields().unwrap();
            let Some(x) = f.iter().find(|f| f.sig.0 == *b"XPRM") else { continue };
            let id = f.iter().find(|f| f.sig.0 == *b"NAME").map_or(0, |f| u32::from_le_bytes(f.data[..4].try_into().unwrap()));
            let (sig, edid) = base.get(&id).cloned().unwrap_or(("?".into(), "?".into()));
            let key = if id < 0x800 { format!("{id:08X} {sig} {edid}") } else { sig };
            let v = |i: usize| f32::from_le_bytes(x.data[i * 4..i * 4 + 4].try_into().unwrap());
            let shape = u32::from_le_bytes(x.data[28..32].try_into().unwrap());
            let seq: Vec<String> = f.iter().map(|f| f.sig.to_string()).collect();
            let layer = f.iter().find(|f| f.sig.0 == *b"XTRI").map(|f| format!("{:?}", f.data.as_ref()));
            let l = all.entry(key).or_default();
            l.push((format!("shape {shape} colour {:.3} {:.3} {:.3} last {:.3} layer {layer:?} flags {:08X}", v(3), v(4), v(5), v(6), r.header.flags.0), 0));
            l.push((format!("  {}", seq.join(" ")), 1));
        }
        println!("===== {name}");
        for (k, v) in all {
            println!("--- {k}: {}", v.len() / 2);
            for kind in 0..2 {
                let mut n: BTreeMap<&str, usize> = BTreeMap::new();
                v.iter().filter(|x| x.1 == kind).for_each(|x| *n.entry(&x.0).or_default() += 1);
                let mut n: Vec<_> = n.into_iter().collect();
                n.sort_by_key(|x| std::cmp::Reverse(x.1));
                n.iter().take(5).for_each(|(k, c)| println!("{c:6} {k}"));
            }
        }
    }
}
