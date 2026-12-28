//! How the CK keeps rooms, portals and flat primitives: the engine's statics, XMBO against XPRM, the flat axis of planes, on
//! which side of a portal its first room is, XRMR. `cargo run --release -p openck-world --example portals`
use std::collections::BTreeMap;

use openck_esp::{Plugin, REF_TYPES};
use openck_world::Transform;

fn main() {
    let d = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let p = Plugin::parse(std::fs::read(d.join("Skyrim.esm")).unwrap().into()).unwrap();
    let mut rooms = BTreeMap::new();
    let mut portals = Vec::new();
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let u = |b: &[u8], i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
    let fl = |b: &[u8]| (0..3).map(|i| f32::from_bits(u(b, i))).collect::<Vec<_>>();
    for r in p.records() {
        let f = r.fields().unwrap();
        let get = |s: &[u8; 4]| f.iter().find(|f| f.sig.0 == *s).map(|f| f.data.to_vec());
        if r.form_id().0 < 0x800 && matches!(&r.sig().0, b"STAT" | b"ACTI" | b"DOOR" | b"TXST") {
            println!("{} {} {}", r.form_id(), r.sig(), String::from_utf8_lossy(&get(b"EDID").unwrap_or_default()));
        }
        let (true, Some(x), Some(name)) = (REF_TYPES.contains(&r.sig()), get(b"XPRM"), get(b"NAME")) else { continue };
        let (h, base) = (fl(&x), u(&name, 0));
        let t = Transform::from_fields(get(b"DATA").as_deref(), get(b"XSCL").as_deref());
        if let Some(m) = get(b"XMBO") {
            *n.entry(format!("{base:X} XMBO==XPRM {}", fl(&m) == h)).or_default() += 1;
        }
        let shape = u(&x, 7);
        if shape == 3 { *n.entry(format!("plane half y {base:X} {:.2}", h[1])).or_default() += 1; }
        if shape >= 3 {
            let flat: Vec<usize> = (0..3).filter(|&i| h[i] == 0.0).collect();
            *n.entry(format!("{base:X} shape {shape} zero axes {flat:?}").replace(&format!("{base:X}"), if base < 0x800 { "engine" } else { "own" })).or_default() += 1;
            if shape == 4 && n.values().sum::<usize>() % 97 == 0 { println!("shape 4 half {h:?}"); }
        }
        if let Some(x) = get(b"XRMR") {
            *n.entry(format!("XRMR bytes {:?} links {}", x, f.iter().filter(|f| f.sig.0 == *b"XLRM").count())).or_default() += 1;
        }
        for s in [b"XCVL", b"XCZC", b"XCZA", b"XCVR", b"XORD"] {
            if let Some(b) = get(s) { *n.entry(format!("{base:X} {} {:?}", String::from_utf8_lossy(s), b)).or_default() += 1; }
        }
        match base {
            0x1F => { rooms.insert(r.form_id().0, t); }
            0x20 => portals.push((t, get(b"XPOD").map(|b| [u(&b, 0), u(&b, 1)]))),
            _ => {}
        }
    }
    let (mut front, mut back) = ([0, 0], [0, 0]);
    for (t, pod) in portals {
        let Some(pod) = pod else { continue };
        let (o, y) = (t.apply([0.0; 3]), t.apply([0.0, 1.0, 0.0]));
        for k in 0..2 {
            let Some(r) = rooms.get(&pod[k]) else { continue };
            let dot: f32 = (0..3).map(|i| (y[i] - o[i]) * (r.pos[i] - o[i])).sum();
            if dot > 0.0 { front[k] += 1 } else { back[k] += 1 }
        }
    }
    println!("rooms along +Y of the portal: {front:?}, along -Y: {back:?}");
    let mut n: Vec<_> = n.into_iter().collect();
    n.sort_by_key(|x| std::cmp::Reverse(x.1));
    n.iter().take(45).for_each(|(k, c)| println!("{c:6} {k}"));
}
