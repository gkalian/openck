//! CK finishing after Recast (finish.rs) on samples of Bethesda's raw Recast output: vertex and triangle counts, recall
//! (the share of their grid vertices that we have) and precision (the share of ours that they have), without finishing
//! and with it.
//! `cargo run --release -p openck-navgen --example ck_finish`
include!("../tests/common/mod.rs");
use openck_navgen::ck::{Settings, Version};
use openck_navgen::{Area, build_ck};

fn hits(theirs: &[[f32; 3]], ours: &[[f32; 3]]) -> f64 {
    let mut at: HashMap<[i32; 2], Vec<f32>> = HashMap::new();
    for p in ours {
        at.entry([p[0].round() as i32, p[1].round() as i32])
            .or_default()
            .push(p[2]);
    }
    let hit = |p: &&[f32; 3]| {
        let k = [p[0].round() as i32, p[1].round() as i32];
        (-1..=1).any(|a| {
            (-1..=1).any(|b| {
                at.get(&[k[0] + a, k[1] + b])
                    .is_some_and(|z| z.iter().any(|z| (z - p[2]).abs() < 20.0))
            })
        })
    };
    theirs.iter().filter(hit).count() as f64 / theirs.len().max(1) as f64
}

/// Vertices on the edge and inside.
fn edge_inner(vs: usize, tris: &[[u16; 3]]) -> (usize, usize) {
    let mut e: HashMap<(u16, u16), u32> = HashMap::new();
    for t in tris {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            *e.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let mut edge = vec![false; vs];
    let mut used = vec![false; vs];
    for ((a, b), n) in e {
        used[a as usize] = true;
        used[b as usize] = true;
        if n == 1 {
            edge[a as usize] = true;
            edge[b as usize] = true;
        }
    }
    let k = edge.iter().filter(|x| **x).count();
    (k, used.iter().filter(|x| **x).count() - k)
}

/// The share of edge vertices on an almost straight edge (turn below ~26°: −cos ≥ 0.9) and their count.
fn straight(v: &[[f32; 3]], tris: &[[u16; 3]]) -> (usize, usize) {
    let mut e: HashMap<(u16, u16), u32> = HashMap::new();
    for t in tris {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            *e.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let mut nb: HashMap<u16, Vec<u16>> = HashMap::new();
    for ((a, b), n) in e {
        if n == 1 {
            nb.entry(a).or_default().push(b);
            nb.entry(b).or_default().push(a);
        }
    }
    let (mut s, mut all) = (0, 0);
    for (x, l) in nb {
        let [a, b] = l[..] else { continue };
        let p = v[x as usize];
        let (da, db) = (
            [v[a as usize][0] - p[0], v[a as usize][1] - p[1]],
            [v[b as usize][0] - p[0], v[b as usize][1] - p[1]],
        );
        let c = (da[0] * db[0] + da[1] * db[1])
            / ((da[0] * da[0] + da[1] * da[1]) * (db[0] * db[0] + db[1] * db[1])).sqrt();
        all += 1;
        if -c >= 0.9 {
            s += 1;
        }
    }
    (s, all)
}

fn main() {
    let Some(g) = Game::load() else { return };
    // ext: exteriors, time and integrity of the current CK's finishing.
    if std::env::args().any(|a| a == "ext") {
        let col = openck_world::collision::Collider::new(&g.set, &g.fs, &g.world);
        let ext = |c: &&openck_world::CellInfo| {
            !c.deleted
                && matches!(c.kind, CellKind::Exterior { .. })
                && !g.world.navmeshes_in(c.id).is_empty()
        };
        let mut cells: Vec<_> = g.world.cells.values().filter(ext).map(|c| c.id).collect();
        cells.sort();
        for id in cells.into_iter().step_by(400).take(12) {
            let (soup, area, _) = openck_navgen::cell(&col, &g.world, &g.set, id).unwrap();
            let t = std::time::Instant::now();
            let raw = build_ck(
                &soup,
                area,
                &Settings {
                    version: Version::Current,
                    finish: Some(false),
                    ..Settings::default()
                },
            )
            .unwrap();
            let t0 = t.elapsed();
            let m = build_ck(
                &soup,
                area,
                &Settings {
                    version: Version::Current,
                    ..Settings::default()
                },
            )
            .unwrap();
            let out = m
                .vertices
                .iter()
                .filter(|p| {
                    let Area::Cell { x, y } = area else {
                        return false;
                    };
                    p[0] < x as f32 * 4096.0 - 1.0
                        || p[0] > (x + 1) as f32 * 4096.0 + 1.0
                        || p[1] < y as f32 * 4096.0 - 1.0
                        || p[1] > (y + 1) as f32 * 4096.0 + 1.0
                })
                .count();
            let on = |m: &openck_navgen::Mesh| {
                let Area::Cell { x, y } = area else { return 0.0 };
                let (x0, y0) = (x as f32 * 4096.0, y as f32 * 4096.0);
                let edge = |p: &&[f32; 3]| [p[0] - x0, p[1] - y0].iter().any(|d| d.abs() < 0.01 || (d - 4096.0).abs() < 0.01);
                m.vertices.iter().filter(edge).count() as f64 / m.vertices.len().max(1) as f64
            };
            println!(
                "{} {:?}: без доводки {} тр. за {:?}, с доводкой {} тр. за {:?}, вершин за ячейкой {out}, на границе {:.1} %",
                g.world.cells[&id].edid,
                area,
                raw.triangles.len(),
                t0,
                m.triangles.len(),
                t.elapsed() - t0,
                100.0 * on(&m)
            );
        }
        return;
    }
    let col = openck_world::collision::Collider::new(&g.set, &g.fs, &g.world);
    let names = [
        "Mistwatch01",
        "Mzulft04z",
        "Yngvild02",
        "DLC2AbandonedLodge",
        "WarehouseTraps",
        "Volunruud02",
        "KarthwastenSanuarachMine",
        "BlackreachZcell03",
        "WhiterunHouseBattleBorn",
        "WindhelmHouseofClanCruelSea",
        "WindhelmHalloftheDead",
        "WindhelmClanShatterShieldOffice",
        "WindhelmWarehouse",
        "WindhelmEastEmpireCompany",
        "WindhelmStables",
    ];
    let mut sum = [[0.0f64; 4]; 3];
    for name in names {
        let c = g
            .world
            .interiors()
            .into_iter()
            .find(|c| c.edid == name)
            .unwrap();
        let (mut soup, _) = col.cell(c.id).unwrap();
        let (mut v, mut tris): (Vec<[f32; 3]>, usize) = (Vec::new(), 0);
        for n in g.world.navmeshes_in(c.id) {
            let Some(Ok(Some(q))) = g
                .set
                .winner(*n)
                .map(|(_, r)| openck_world::navmesh::geometry_of(r))
            else {
                continue;
            };
            tris += q.triangles.len();
            v.extend(q.vertices);
        }
        let total = v.len();
        let bound = |k: usize, up: bool| {
            soup.triangles.iter().flatten().map(|p| p[k]).fold(
                if up { f32::MIN } else { f32::MAX },
                |a, b| {
                    if up { a.max(b) } else { a.min(b) }
                },
            )
        };
        for n in g.world.navmeshes_in(c.id) {
            let Some(Ok(Some(q))) = g
                .set
                .winner(*n)
                .map(|(_, r)| openck_world::navmesh::geometry_of(r))
            else {
                continue;
            };
            let t: Vec<[u16; 3]> = q.triangles.iter().map(|t| t.vertices).collect();
            print!(
                "[их край/внутри {:?}, прямых {:?}] ",
                edge_inner(q.vertices.len(), &t),
                straight(&q.vertices, &t)
            );
        }
        let mut corner = [bound(0, false), bound(1, true), bound(2, false)];
        for k in 0..3 {
            let mut count: HashMap<i32, usize> = HashMap::new();
            v.iter().for_each(|p| {
                *count
                    .entry((p[k].rem_euclid(8.0) * 16.0).round() as i32 % 128)
                    .or_default() += 1
            });
            let off = count.into_iter().max_by_key(|x| (x.1, x.0)).unwrap().0 as f32 / 16.0;
            let d = (off - corner[k]).rem_euclid(8.0);
            if d > 0.2 && d < 7.8 {
                corner[k] += if k == 1 { d } else { d - 8.0 };
            }
        }
        soup.triangles.push([corner; 3]);
        soup.source.push(None);
        let on: Vec<[f32; 3]> = v
            .iter()
            .copied()
            .filter(|p| (0..3).all(|k| (p[k] - corner[k] + 0.3).rem_euclid(8.0) < 0.6))
            .collect();
        print!(
            "{name}: у них {total} вершин ({} на решётке), {tris} треуг.",
            on.len()
        );
        for (i, (finish, version)) in [
            (false, Version::Skyrim),
            (true, Version::Skyrim),
            (true, Version::Current),
        ]
        .into_iter()
        .enumerate()
        {
            let best = [8.0, 16.0, 24.0, 32.0]
                .map(|radius| {
                    let err = std::env::var("ERR")
                        .ok()
                        .and_then(|x| x.parse().ok())
                        .unwrap_or(1.3);
                    let m = build_ck(
                        &soup,
                        Area::All,
                        &Settings {
                            radius,
                            version,
                            edge_error: err,
                            finish: Some(finish),
                            ..Settings::default()
                        },
                    )
                    .unwrap();
                    let (r, p) = (hits(&on, &m.vertices), hits(&m.vertices, &v));
                    (
                        r + p,
                        r,
                        p,
                        m.vertices.len(),
                        m.triangles.len(),
                        straight(&m.vertices, &m.triangles),
                    )
                })
                .into_iter()
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap();
            let label = ["сырой", "с доводкой", "текущий CK"][i];
            print!(
                " | {label}: {} в. {:?}, {} тр., полнота {:.3}, точность {:.3}",
                best.3, best.5, best.4, best.1, best.2
            );
            sum[i][0] += best.1;
            sum[i][1] += best.2;
            sum[i][2] += best.3 as f64 / total as f64;
            sum[i][3] += best.4 as f64 / tris.max(1) as f64;
        }
        println!();
    }
    let n = names.len() as f64;
    for (i, s) in sum.iter().enumerate() {
        println!(
            "{}: полнота {:.3}, точность {:.3}, вершин к их числу {:.2}, треугольников {:.2}",
            ["сырой", "с доводкой", "текущий CK"][i],
            s[0] / n,
            s[1] / n,
            s[2] / n,
            s[3] / n
        );
    }
}
