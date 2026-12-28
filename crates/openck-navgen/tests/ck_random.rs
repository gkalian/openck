//! Building "as in the CK" on random meshes: no crashes and no invalid geometry.
use openck_world::collision::Soup;
use openck_navgen::ck::{Settings, Version};
use openck_navgen::{Area, build_ck, cover};

#[test]
fn random() {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut r = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    let (mut built, mut empty, mut errors, mut cuts) = (0, 0, 0, 0);
    for k in 0..600u64 {
        let mut soup = Soup::default();
        for _ in 0..r(40) + 1 {
            let o = [r(1500) as f32, r(1500) as f32, (r(12) * 40) as f32];
            let t = std::array::from_fn(|_| [o[0] + r(900) as f32, o[1] + r(900) as f32, o[2] + if r(3) == 0 { r(300) as f32 } else { 0.0 }]);
            soup.triangles.push(t);
            soup.source.push(None);
        }
        if k % 50 == 7 {
            soup.triangles[0][0] = [f32::NAN, f32::INFINITY, 0.0];
        }
        let s = Settings { radius: (r(5) * 8) as f32, min_region: r(12) as u16, merge_region: r(40) as u16, edge_error: r(4) as f32, edge_length: (r(4) * 100) as f32, version: if k % 2 == 0 { Version::Skyrim } else { Version::Current }, finish: (k % 3 == 0).then_some(true), ..Settings::default() };
        let area = if k % 4 < 2 { Area::Cell { x: 0, y: 0 } } else { Area::All };
        match build_ck(&soup, area, &s) {
            Ok(m) if m.triangles.is_empty() => empty += 1,
            Ok(mut m) => {
                built += 1;
                let n = m.triangles.len();
                for t in 0..n {
                    let c = m.corners(t);
                    assert!(openck_world::navmesh::mesh::area2(c[0], c[1], c[2]) > 0.0, "{k}");
                    assert!(area == Area::All || c.iter().flat_map(|p| [p[0], p[1]]).all(|v| (-1.0..=4097.0).contains(&v)), "{k}: за краем ячейки");
                }
                let area = |m: &openck_navgen::Mesh| (0..m.triangles.len()).map(|t| { let c = m.corners(t); openck_world::navmesh::mesh::area2(c[0], c[1], c[2]) }).sum::<f64>();
                let (old, parts) = (area(&m), { let mut p = m.parts(); p.sort(); p.dedup(); p.len() });
                cuts += cover::split(&mut m, &soup);
                assert!((area(&m) - old).abs() <= old * 1e-3 + 1.0, "разрез меняет площадь");
                assert_eq!({ let mut p = m.parts(); p.sort(); p.dedup(); p.len() }, parts, "разрез меняет связность");
                let n = m.triangles.len();
                let set = |m: &openck_navgen::Mesh| m.triangles.iter().map(|t| { let mut t = *t; t.sort(); t }).collect::<Vec<_>>();
                let before = set(&m);
                cover::turn(&mut m, &soup);
                assert_eq!(set(&m), before, "поворот не меняет треугольников");
                assert_eq!(cover::cover(&m, &soup).len(), n);
            }
            Err(openck_navgen::Error::Recast(e)) => {
                errors += 1;
                eprintln!("{k}: {e}");
            }
            Err(openck_navgen::Error::Size(..)) => errors += 1,
            Err(e) => panic!("{k}: {e}"),
        }
    }
    eprintln!("построено {built}, пусто {empty}, отказов {errors}, разрезов {cuts}");
    assert!(cuts > 100);
    assert!(built > 300 && errors < 40);
}
