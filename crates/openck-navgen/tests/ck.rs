//! "As in the CK": the CK's own raw Recast output among the game navmeshes (vertices on a grid of 8, origin from the
//! collision bounds) against our build with the same parameters. The old parameters and step order are the control.
include!("common/mod.rs");
use openck_navgen::ck::Settings;
use openck_navgen::{Area, build_ck};

#[test]
fn prefs() {
    let s = Settings::from_prefs("[navmesh]\nfrecastcellsize=1\n[recast]\r\nfrecastagentradius=16.0000\nurecastregionminsize=8\nfrecastagentheight=зря\n[x]\nfrecastcellsize=2");
    assert_eq!(s, Settings { radius: 16.0, min_region: 8, ..Settings::default() });
    let Some(data) = openck_testdata::data_dir() else { return };
    let Ok(t) = std::fs::read(data.parent().unwrap().join("CreationKitPrefs.ini")) else { return };
    let s = Settings::from_prefs(&String::from_utf8_lossy(&t));
    eprintln!("{s:?}");
    assert!(s.cell_size > 0.0);
}

/// The share of Bethesda vertices lying on the grid that we have (±1 in plan, ±20 in height), and their count.
fn same(theirs: &[[f32; 3]], ours: &[[f32; 3]]) -> f64 {
    let mut at: HashMap<[i32; 2], Vec<f32>> = HashMap::new();
    for p in ours {
        at.entry([p[0].round() as i32, p[1].round() as i32]).or_default().push(p[2]);
    }
    let hit = |p: &&[f32; 3]| {
        let k = [p[0].round() as i32, p[1].round() as i32];
        (-1..=1).any(|a| (-1..=1).any(|b| at.get(&[k[0] + a, k[1] + b]).is_some_and(|z| z.iter().any(|z| (z - p[2]).abs() < 20.0))))
    };
    theirs.iter().filter(hit).count() as f64 / theirs.len().max(1) as f64
}

#[test]
fn raw_recast_of_bethesda() {
    let Some(g) = Game::load() else { return };
    let col = Collider::new(&g.set, &g.fs, &g.world);
    let (mut got, mut old, mut by_code) = (Vec::new(), Vec::new(), Vec::new());
    // The design of the old Recast was tuned on these five; the following ones took no part in tuning.
    // The radius is a dialog field and the author set their own: for both builds the best of four is taken.
    for name in ["Mistwatch01", "Mzulft04z", "Yngvild02", "DLC2AbandonedLodge", "WarehouseTraps", "Volunruud02", "KarthwastenSanuarachMine", "BlackreachZcell03", "WhiterunHouseBattleBorn", "WindhelmHouseofClanCruelSea", "WindhelmHalloftheDead", "WindhelmClanShatterShieldOffice", "WindhelmWarehouse", "WindhelmEastEmpireCompany", "WindhelmStables"] {
        let c = g.world.interiors().into_iter().find(|c| c.edid == name).unwrap();
        let (soup, _) = col.cell(c.id).unwrap();
        let mut soup = soup;
        let mut v: Vec<[f32; 3]> = Vec::new();
        for n in g.world.navmeshes_in(c.id) {
            let Some(Ok(Some(q))) = g.set.winner(*n).map(|(_, r)| openck_world::navmesh::geometry_of(r)) else { continue };
            v.extend(q.vertices);
        }
        let total = v.len();
        // Collision bounds the grid starts from: X and Z from below, Y from above. Where the cell has been changed
        // since, they
        // are shifted: the grid is taken from the vertices, and the bounds are widened with a degenerate triangle.
        let bound = |k: usize, up: bool| soup.triangles.iter().flatten().map(|p| p[k]).fold(if up { f32::MIN } else { f32::MAX }, |a, b| if up { a.max(b) } else { a.min(b) });
        let mut corner = [bound(0, false), bound(1, true), bound(2, false)];
        let mut moved = 0;
        for k in 0..3 {
            let mut count: HashMap<i32, usize> = HashMap::new();
            v.iter().for_each(|p| *count.entry((p[k].rem_euclid(8.0) * 16.0).round() as i32 % 128).or_default() += 1);
            let off = count.into_iter().max_by_key(|x| (x.1, x.0)).unwrap().0 as f32 / 16.0;
            let d = (off - corner[k]).rem_euclid(8.0);
            if d > 0.2 && d < 7.8 {
                corner[k] += if k == 1 { d } else { d - 8.0 };
                moved += 1;
            }
        }
        soup.triangles.push([corner; 3]);
        soup.source.push(None);
        v.retain(|p| (0..3).all(|k| (p[k] - corner[k] + 0.3).rem_euclid(8.0) < 0.6));
        let mut now = Vec::new();
        let tries = [8.0, 16.0, 24.0, 32.0].map(|radius| {
            let m = build_ck(&soup, Area::All, &Settings { radius, ..Settings::default() }).unwrap();
            let o = openck_navgen::build(&soup, Area::All, &[], &Params { cell_height: 8.0, height: 128.0, radius, slope: 45.0, error: 1.3, min_region: 2500, tight: None, gap: 0.0, island: 0.0, off: 1000.0, edge: 4096.0, ..Params::default() }).unwrap();
            let code = build_ck(&soup, Area::All, &Settings { radius, version: openck_navgen::ck::Version::Current, ..Settings::default() }).unwrap();
            now.push(same(&v, &code.vertices));
            (radius, same(&v, &m.vertices), same(&v, &o.vertices))
        });
        let (radius, a, _) = tries.into_iter().max_by(|x, y| x.1.total_cmp(&y.1)).unwrap();
        by_code.push(now.into_iter().fold(0.0, f64::max));
        let b = tries.iter().map(|t| t.2).fold(0.0, f64::max);
        eprintln!("{name} (радиус {radius}, границ сдвинуто {moved}): вершин {total}, на решётке {}; совпало {a:.3}, тем же Recast новой версии {b:.3}", v.len());
        assert!(v.len() * 10 > total * 6, "вершины на решётке");
        got.push(a);
        old.push(b);
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    eprintln!("правила текущего CK: {:.3} и {:.3}", mean(&by_code[..5]), mean(&by_code[5..]));
    eprintln!("подбор: {:.3} против {:.3}; не участвовавшие: {:.3} против {:.3}", mean(&got[..5]), mean(&old[..5]), mean(&got[5..]), mean(&old[5..]));
    assert!(mean(&got[..5]) > 0.45 && mean(&got[..5]) > mean(&old[..5]) + 0.1);
    assert!(mean(&got[5..]) > 0.3 && mean(&got[5..]) > mean(&old[5..]) + 0.1);
}

#[test]
fn odd_settings() {
    let floor = |z: f32| [[[0.0, 0.0, z], [512.0, 0.0, z], [0.0, 512.0, z]], [[512.0, 0.0, z], [512.0, 512.0, z], [0.0, 512.0, z]]];
    let mut soup = openck_world::collision::Soup::default();
    soup.triangles.extend(floor(0.0));
    soup.source.resize(soup.triangles.len(), None);
    let s = Settings { radius: 16.0, min_region: 8, ..Settings::default() };
    let m = build_ck(&soup, Area::All, &s).unwrap();
    assert!(!m.triangles.is_empty());
    let (a, b) = m.vertices.iter().fold((f32::MAX, f32::MIN), |r, p| (r.0.min(p[0]), r.1.max(p[0])));
    assert!(a >= 8.0 && b <= 504.0, "{a} {b}");
    assert!((0..m.triangles.len()).all(|t| { let c = m.corners(t); openck_world::navmesh::mesh::area2(c[0], c[1], c[2]) > 0.0 }));
    for bad in [Settings { cell_size: f32::NAN, ..s }, Settings { slope: 90.0, ..s }, Settings { min_region: 300, ..s }] {
        assert!(build_ck(&soup, Area::All, &bad).is_err());
    }
    assert!(build_ck(&openck_world::collision::Soup::default(), Area::All, &s).unwrap().triangles.is_empty());
}

/// The current CK's finishing (finish.rs): long edges are cut and collapsed again, bottlenecks and steep parts go away.
#[test]
fn finish_like_ck() {
    let quad = |soup: &mut openck_world::collision::Soup, x0: f32, y0: f32, x1: f32, y1: f32, z0: f32, z1: f32| {
        soup.triangles.push([[x0, y0, z0], [x1, y0, z1], [x1, y1, z1]]);
        soup.triangles.push([[x0, y0, z0], [x1, y1, z1], [x0, y1, z0]]);
        soup.source.resize(soup.triangles.len(), None);
    };
    let now = |radius: f32| Settings { radius, version: openck_navgen::ck::Version::Current, ..Settings::default() };
    let edges = |m: &openck_navgen::Mesh| (0..m.triangles.len()).flat_map(|t| { let c = m.corners(t); (0..3).map(move |i| { let (a, b) = (c[i], c[(i + 1) % 3]); ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() }) }).fold(0f32, f32::max);
    let tilt = |m: &openck_navgen::Mesh| (0..m.triangles.len()).map(|t| { let c = m.corners(t); let (u, v) = ([c[1][0] - c[0][0], c[1][1] - c[0][1], c[1][2] - c[0][2]], [c[2][0] - c[0][0], c[2][1] - c[0][1], c[2][2] - c[0][2]]); let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]; (n[2] / (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()).acos().to_degrees() }).fold(0f32, f32::max);
    // A flat floor: inner vertices collapsed, no edges longer than 512.
    let mut floor = openck_world::collision::Soup::default();
    quad(&mut floor, 0.0, 0.0, 1024.0, 1024.0, 0.0, 0.0);
    let old = build_ck(&floor, Area::All, &Settings { radius: 16.0, ..Settings::default() }).unwrap();
    let m = build_ck(&floor, Area::All, &now(16.0)).unwrap();
    eprintln!("пол: было {} треуг., стало {}, ребро до {}", old.triangles.len(), m.triangles.len(), edges(&m));
    assert!(edges(&m) <= 512.0 && m.triangles.len() < 40, "{}", m.triangles.len());
    assert!((0..m.triangles.len()).all(|t| { let c = m.corners(t); openck_world::navmesh::mesh::area2(c[0], c[1], c[2]) > 0.0 }));
    // A dead end 56 wide (40 walkable with margin 8) goes away; 200 wide stays.
    for (w, stays) in [(56.0, false), (200.0, true)] {
        let mut s = openck_world::collision::Soup::default();
        quad(&mut s, 0.0, 0.0, 512.0, 512.0, 0.0, 0.0);
        quad(&mut s, 512.0, 200.0, 912.0, 200.0 + w, 0.0, 0.0);
        let far = |m: &openck_navgen::Mesh| m.vertices.iter().map(|p| p[0]).fold(0f32, f32::max);
        let skyrim = build_ck(&s, Area::All, &Settings { radius: 8.0, ..Settings::default() }).unwrap();
        let m = build_ck(&s, Area::All, &now(8.0)).unwrap();
        eprintln!("тупик {w}: дальняя вершина {} (старый Recast — {})", far(&m), far(&skyrim));
        assert!(far(&skyrim) > 800.0);
        assert_eq!(far(&m) > 800.0, stays, "{w}");
    }
    // A 50° slope with a dialog slope of 60°: the old Recast keeps it, in the current CK nothing steeper than 45°
    // stays.
    let mut s = openck_world::collision::Soup::default();
    quad(&mut s, 0.0, 0.0, 512.0, 512.0, 0.0, 0.0);
    let rise = 400.0 * 50f32.to_radians().tan();
    quad(&mut s, 512.0, 0.0, 912.0, 512.0, 0.0, rise);
    let skyrim = build_ck(&s, Area::All, &Settings { radius: 8.0, slope: 60.0, ..Settings::default() }).unwrap();
    let m = build_ck(&s, Area::All, &Settings { slope: 60.0, ..now(8.0) }).unwrap();
    eprintln!("склон: наклон до {:.1}° (старый Recast — {:.1}°)", tilt(&m), tilt(&skyrim));
    assert!(tilt(&skyrim) > 46.0 && tilt(&m) <= 45.0);
}

/// A current CK exterior: a floor under the cell's ground (a cave without an entrance) goes away entirely, the ground
/// stays.
#[test]
fn buried_floor() {
    let mut soup = openck_world::collision::Soup::default();
    let p = |r: usize, c: usize| [c as f32 * 128.0, r as f32 * 128.0, 0.0];
    for r in 0..32 {
        for c in 0..32 {
            let (a, b, d, e) = (p(r, c), p(r, c + 1), p(r + 1, c), p(r + 1, c + 1));
            let pair = if (r + c) % 2 == 0 { [[a, b, e], [a, e, d]] } else { [[a, b, d], [b, e, d]] };
            pair.into_iter().for_each(|t| soup.push(t, None));
        }
    }
    let (lo, hi, z) = (1000.0, 2000.0, -600.0);
    soup.push([[lo, lo, z], [hi, lo, z], [hi, hi, z]], Some(openck_plugins::GlobalId(1)));
    soup.push([[lo, lo, z], [hi, hi, z], [lo, hi, z]], Some(openck_plugins::GlobalId(1)));
    let s = Settings { version: openck_navgen::ck::Version::Current, finish: Some(true), ..Settings::default() };
    let m = build_ck(&soup, Area::Cell { x: 0, y: 0 }, &s).unwrap();
    assert!(!m.triangles.is_empty());
    assert!(m.vertices.iter().all(|v| v[2] > -100.0), "пол под землёй остался");
    // Without ground the same floor stays.
    let mut cave = openck_world::collision::Soup::default();
    cave.push([[lo, lo, z], [hi, lo, z], [hi, hi, z]], Some(openck_plugins::GlobalId(1)));
    cave.push([[lo, lo, z], [hi, hi, z], [lo, hi, z]], Some(openck_plugins::GlobalId(1)));
    let m = build_ck(&cave, Area::Cell { x: 0, y: 0 }, &s).unwrap();
    assert!(m.vertices.iter().any(|v| v[2] < -500.0));
}

/// The current CK's Recast output (sample 2026-12-04, `2026-12-04-edits`, default dialog): interior
/// `DwaSpSaKeSeltriHouse` from Dwarfsphere.esp in Data. A measure only for now, no threshold.
#[test]
fn ck_output_seltri_house() {
    let Some(g) = Game::load() else { return };
    let Some(c) = g.world.interiors().into_iter().find(|c| c.edid == "DwaSpSaKeSeltriHouse") else { return };
    let mut theirs: Vec<[f32; 3]> = Vec::new();
    let (mut n, mut tris) = (0, 0);
    let mut geoms = Vec::new();
    for id in g.world.navmeshes_in(c.id) {
        let Some(Ok(Some(q))) = g.set.winner(*id).map(|(_, r)| openck_world::navmesh::geometry_of(r)) else { continue };
        n += 1;
        tris += q.triangles.len();
        theirs.extend(q.vertices.iter().copied());
        geoms.push(q);
    }
    if n == 0 {
        return;
    }
    let col = Collider::new(&g.set, &g.fs, &g.world);
    let (soup, _) = col.cell(c.id).unwrap();
    // The CK's grid is the same as ours: X from the lower collision bound, Y from the upper one (checked on this
    // sample).
    eprintln!("CK: навмешей {n}, вершин {}, треугольников {tris}", theirs.len());
    for (name, version, finish) in [
        ("Skyrim", openck_navgen::ck::Version::Skyrim, Some(false)),
        ("Skyrim + доводка", openck_navgen::ck::Version::Skyrim, Some(true)),
        ("Current без доводки", openck_navgen::ck::Version::Current, Some(false)),
        ("Current", openck_navgen::ck::Version::Current, Some(true)),
    ] {
        let m = build_ck(&soup, Area::All, &Settings { version, finish, ..Settings::default() }).unwrap();
        eprintln!(
            "{name}: вершин {}, треугольников {}; их у нас {:.3}, наших у них {:.3}",
            m.vertices.len(),
            m.triangles.len(),
            same(&theirs, &m.vertices),
            same(&m.vertices, &theirs)
        );
        if name == "Current" {
            let near = |p: &[f32; 3]| m.vertices.iter().map(|q| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()).fold(f32::MAX, f32::min);
            let mut d: Vec<f32> = theirs.iter().map(near).collect();
            d.sort_by(f32::total_cmp);
            eprintln!("  до ближайшей нашей (в плане): медиана {:.1}, 75 % {:.1}, 90 % {:.1}, макс {:.1}", d[d.len() / 2], d[d.len() * 3 / 4], d[d.len() * 9 / 10], d[d.len() - 1]);
        }
    }
    // Cover (Find Cover Edges) on the CK mesh: their edge value against ours.
    let walls = openck_navgen::cover::Walls::new(&soup);
    let (mut edges, mut theirs_cover, mut ours_cover, mut both, mut exact, mut near) = (0, 0, 0, 0, 0, 0);
    let mut pairs = std::collections::BTreeMap::new();
    for q in &geoms {
        let mesh = openck_navgen::Mesh { vertices: q.vertices.clone(), triangles: q.triangles.iter().map(|t| t.vertices).collect() };
        for (i, t) in q.triangles.iter().enumerate() {
            let c = mesh.corners(i);
            for e in (0..2).filter(|e| !t.is_link(*e) && t.edges[*e] == -1) {
                let v = t.cover >> (6 * e) & 15;
                let o = openck_navgen::cover::edge(&walls, c[e], c[(e + 1) % 3]);
                edges += 1;
                theirs_cover += usize::from(v != 0);
                ours_cover += usize::from(o != 0);
                both += usize::from(v != 0 && o != 0);
                exact += usize::from(v != 0 && o == v);
                near += usize::from(v != 0 && o.abs_diff(v) <= 1);
                *pairs.entry((v, o)).or_insert(0) += 1;
            }
        }
    }
    eprintln!("укрытия: свободных рёбер 0–1 {edges}, у CK {theirs_cover}, у нас {ours_cover}, у обоих {both}, точно {exact}, ±1 {near}");
    eprintln!("  (CK, мы) → число: {pairs:?}");
}

/// The current CK's Recast output on an exterior (sample 2026-12-05, `2026-12-04-edits/ext-E.esp`):
/// AngasMillExterior02
/// (26, 8), Include Landscape, the rest default. The CK replaced the master's 4 navmeshes with 49 of its own. A measure
/// only for now, no threshold.
#[test]
fn ck_output_angas_mill() {
    let Some(g) = Game::load() else { return };
    let Some(c) = g.world.cells.values().find(|c| c.edid == "AngasMillExterior02").map(|c| c.id) else { return };
    let mut theirs: Vec<[[f32; 3]; 3]> = Vec::new();
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut n = 0;
    for id in g.world.navmeshes_in(c) {
        if g.world.navmeshes[id].deleted {
            continue;
        }
        let Some(Ok(Some(q))) = g.set.winner(*id).map(|(_, r)| openck_world::navmesh::geometry_of(r)) else { continue };
        n += 1;
        theirs.extend(q.triangles.iter().map(|t| t.vertices.map(|v| q.vertices[v as usize])));
        verts.extend(q.vertices.iter().copied());
    }
    // Skyrim.esm has 4 navmeshes here; the CK sample has 49.
    if n < 10 {
        return;
    }
    let col = Collider::new(&g.set, &g.fs, &g.world);
    let (soup, area, _) = openck_navgen::cell(&col, &g.world, &g.set, c).unwrap();
    let a = Index::new(theirs.clone());
    let area_of = |t: &[[f32; 3]; 3]| openck_world::navmesh::mesh::area2(t[0], t[1], t[2]).abs() / 2.0;
    eprintln!("CK: навмешей {n}, вершин {}, треугольников {}, площадь {:.0}", verts.len(), theirs.len(), theirs.iter().map(area_of).sum::<f64>());
    for (name, version) in [("Skyrim", openck_navgen::ck::Version::Skyrim), ("Current", openck_navgen::ck::Version::Current)] {
        let m = build_ck(&soup, area, &Settings { version, ..Settings::default() }).unwrap();
        let ours: Vec<[[f32; 3]; 3]> = (0..m.triangles.len()).map(|i| m.corners(i)).collect();
        let b = Index::new(ours.clone());
        let cover = |x: &Index, from: &[[[f32; 3]; 3]]| {
            let p: Vec<_> = from.iter().flat_map(points).collect();
            p.iter().filter(|q| x.covers(**q, 48.0)).count() as f64 / p.len().max(1) as f64
        };
        eprintln!(
            "{name}: вершин {}, треугольников {}, площадь {:.0}; вершин CK у нас {:.3}, наших у CK {:.3}; площади CK покрыто {:.3}, нашей покрыто CK {:.3}",
            m.vertices.len(),
            m.triangles.len(),
            ours.iter().map(area_of).sum::<f64>(),
            same(&verts, &m.vertices),
            same(&m.vertices, &verts),
            cover(&b, &theirs),
            cover(&a, &ours)
        );
        let mut r: std::collections::BTreeMap<(i32, i32), usize> = std::collections::BTreeMap::new();
        m.vertices.iter().for_each(|p| *r.entry(((p[0].rem_euclid(8.0) * 4.0).round() as i32, (p[1].rem_euclid(8.0) * 4.0).round() as i32)).or_default() += 1);
        let mut r: Vec<_> = r.into_iter().collect();
        r.sort_by_key(|x| std::cmp::Reverse(x.1));
        eprintln!("  остатки (X, Y) по 8, ×4: {:?}", &r[..5.min(r.len())]);
    }
}

/// Recast of the current CK with two agent radii (samples 2027-01-01): the same house, 32 and 16. A measure only.
#[test]
fn ck_output_radius() {
    let Some(dir) = openck_testdata::ck_sample("2027-01-01-edits") else { return };
    for radius in [32.0, 16.0] {
        let Some(g) = Game::with(Some(&dir.join(format!("recast-{radius}.esp")))) else { return };
        let c = g.world.interiors().into_iter().find(|c| c.edid == "DwaSpSaKeSeltriHouse").unwrap().id;
        let geoms = geometries(&g, c);
        let theirs: Vec<[f32; 3]> = geoms.iter().flat_map(|q| q.vertices.iter().copied()).collect();
        let tris: usize = geoms.iter().map(|q| q.triangles.len()).sum();
        let col = Collider::new(&g.set, &g.fs, &g.world);
        let (soup, _) = col.cell(c).unwrap();
        let version = openck_navgen::ck::Version::Current;
        let m = build_ck(&soup, Area::All, &Settings { version, radius, ..Settings::default() }).unwrap();
        eprintln!(
            "радиус {radius}: CK {} навмешей, {} вершин, {tris} треугольников; мы {} и {}; их у нас {:.3}, наших у них {:.3}",
            geoms.len(),
            theirs.len(),
            m.vertices.len(),
            m.triangles.len(),
            same(&theirs, &m.vertices),
            same(&m.vertices, &theirs)
        );
        assert!(!theirs.is_empty());
    }
}

fn geometries(g: &Game, cell: openck_plugins::GlobalId) -> Vec<openck_world::navmesh::Geometry> {
    let live = g.world.navmeshes_in(cell).iter().filter(|n| !g.world.navmeshes[*n].deleted);
    live.filter_map(|n| openck_world::navmesh::geometry_of(g.set.winner(*n)?.1).ok()?).collect()
}

/// Find Cover Edges of the current CK outdoors (samples: `ext-E.esp` before, `cover-E.esp` after), on its own mesh.
#[test]
fn ck_cover_exterior() {
    let (Some(a), Some(b)) = (openck_testdata::ck_sample("2026-12-04-edits/ext-E.esp"), openck_testdata::ck_sample("2027-01-01-edits/cover-E.esp")) else {
        return;
    };
    let Some(g) = Game::with(Some(&b)) else { return };
    let c = g.world.cells.values().find(|c| c.edid == "AngasMillExterior02").unwrap().id;
    let col = Collider::new(&g.set, &g.fs, &g.world);
    let (soup, _, _) = openck_navgen::cell(&col, &g.world, &g.set, c).unwrap();
    let walls = openck_navgen::cover::Walls::new(&soup);
    let (mut edges, mut both) = (0, 0);
    let (mut ck, mut ours, mut exact, mut near) = (0, 0, 0, 0);
    let mut pairs = std::collections::BTreeMap::new();
    for q in geometries(&g, c) {
        let mesh = openck_navgen::Mesh { vertices: q.vertices.clone(), triangles: q.triangles.iter().map(|t| t.vertices).collect() };
        for (i, t) in q.triangles.iter().enumerate() {
            let p = mesh.corners(i);
            for e in (0..2).filter(|e| !t.is_link(*e) && t.edges[*e] == -1) {
                let v = t.cover >> (6 * e) & 15;
                let o = openck_navgen::cover::edge(&walls, p[e], p[(e + 1) % 3]);
                edges += 1;
                ck += usize::from(v != 0);
                ours += usize::from(o != 0);
                both += usize::from(v != 0 && o != 0);
                exact += usize::from(v != 0 && o == v);
                near += usize::from(v != 0 && o.abs_diff(v) <= 1);
                *pairs.entry((v, o)).or_insert(0) += 1;
            }
        }
    }
    eprintln!("укрытия: свободных рёбер 0–1 {edges}, у CK {ck}, у нас {ours}, у обоих {both}, точно {exact}, ±1 {near}");
    eprintln!("  (CK, мы) → число: {pairs:?}");
    // Cutting of edges with different cover along them.
    let count = |v: &[openck_world::navmesh::Geometry]| v.iter().map(|q| q.triangles.len()).sum::<usize>();
    let before = geometries(&Game::with(Some(&a)).unwrap(), c);
    let mut cut = 0;
    for q in &before {
        let mut m = openck_navgen::Mesh { vertices: q.vertices.clone(), triangles: q.triangles.iter().map(|t| t.vertices).collect() };
        openck_navgen::cover::split(&mut m, &soup);
        cut += m.triangles.len() - q.triangles.len();
    }
    eprintln!("разрезано: у CK +{} треугольников, у нас +{cut}", count(&geometries(&g, c)) - count(&before));
    assert!(ck > 0);
}
