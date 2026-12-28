//! The Recast grid of exterior navmeshes built by the current CK: vertex coordinate remainders modulo 8 relative to the
//! cell corner, and the share of vertices on the cell boundary itself.
//! `cargo run --release -p openck-world --example ext_grid -- legacyorsinium.esm`
use openck_world::navmesh::nvnm::Parent;
use std::collections::BTreeMap;

fn main() {
    let name = std::env::args().nth(1).unwrap_or("legacyorsinium.esm".into());
    let d = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let p = openck_esp::Plugin::parse(std::fs::read(d.join(&name)).unwrap().into()).unwrap();
    let (mut rx, mut ry): (BTreeMap<i32, usize>, BTreeMap<i32, usize>) = Default::default();
    let (mut all, mut edge, mut out, mut meshes) = (0, 0, 0, 0);
    let (mut on8, mut on64, mut on128) = (0, 0, 0);
    for r in p.records().iter().filter(|r| r.sig().0 == *b"NAVM") {
        let Ok(Some(g)) = openck_world::navmesh::geometry_of(r) else { continue };
        let Parent::Grid { x, y, .. } = g.parent else { continue };
        meshes += 1;
        let (x0, y0) = (f32::from(x) * 4096.0, f32::from(y) * 4096.0);
        for v in &g.vertices {
            all += 1;
            let (dx, dy) = (v[0] - x0, v[1] - y0);
            let on = |d: f32| d.abs() < 0.01 || (d - 4096.0).abs() < 0.01;
            if on(dx) || on(dy) {
                edge += 1;
                continue;
            }
            if !(0.0..=4096.0).contains(&dx) || !(0.0..=4096.0).contains(&dy) {
                out += 1;
            }
            let g = |d: f32, m: f32| (d / m - (d / m).round()).abs() < 0.001;
            if g(dx, 8.0) && g(dy, 8.0) {
                on8 += 1;
                on64 += usize::from(g(dx, 64.0) && g(dy, 64.0));
                on128 += usize::from(g(dx, 128.0) && g(dy, 128.0));
            }
            *rx.entry((dx.rem_euclid(8.0) * 4.0).round() as i32 % 32).or_default() += 1;
            *ry.entry((dy.rem_euclid(8.0) * 4.0).round() as i32 % 32).or_default() += 1;
        }
    }
    let top = |m: &BTreeMap<i32, usize>| {
        let mut v: Vec<_> = m.iter().map(|(k, n)| (*n, *k as f32 / 4.0)).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().take(6).map(|(n, k)| format!("{k}:{n}")).collect::<Vec<_>>().join(" ")
    };
    println!("{name}: навмешей экстерьера {meshes}, вершин {all}, на границе ячейки {edge}, за ней {out}");
    println!("внутри: на решётке 8 по обеим осям {on8}, из них на 64 — {on64}, на 128 — {on128}");
    println!("x mod 8 от угла ячейки: {}", top(&rx));
    println!("y mod 8 от угла ячейки: {}", top(&ry));
}
