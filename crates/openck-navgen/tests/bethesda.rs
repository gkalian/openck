//! Similarity to the Bethesda navmesh. Parameters were tuned on the other half of the cells (`half` 0); this is the
//! validation half.
include!("common/mod.rs");

#[test]
fn like_bethesda() {
    let Some(g) = Game::load() else { return };
    let p = Params::default();
    let i = g.interiors(1, &p, 2);
    eprintln!("интерьеры: {i}");
    let e = g.exteriors(1, &p, 40);
    eprintln!("экстерьеры: {e}");
    assert!(i.cells > 150 && e.cells > 60 && i.failed.is_empty() && e.failed.is_empty());
    // Plausibility thresholds with a margin; the control (a shifted mesh) is noticeably worse.
    assert!(i.recall() > 80.0 && i.precision() > 70.0);
    assert!(e.recall() > 80.0 && e.precision() > 50.0);
    for s in [&i, &e] {
        assert!((s.control as f64) < 0.7 * s.found as f64);
    }
}

/// Cover and ledges on Bethesda's own navmeshes: which of the placed ones our rule would find.
#[test]
fn cover_and_ledges() {
    let Some(g) = Game::load() else { return };
    let col = Collider::new(&g.set, &g.fs, &g.world);
    let mut cells: Vec<_> = g
        .world
        .interiors()
        .into_iter()
        .filter(|c| !c.deleted && !g.world.navmeshes_in(c.id).is_empty())
        .map(|c| c.id)
        .collect();
    cells.sort();
    let next = AtomicUsize::new(1);
    // Cover: [their class][our class], the classes are none, drop-off, low, wall. Ledges: theirs, found, ours.
    let work = || {
        let (mut m, mut l, mut exact) = ([[0usize; 4]; 4], [0usize; 3], [0usize; 3]);
        while let Some(c) = cells.get(next.fetch_add(2, Ordering::Relaxed)) {
            let (soup, _) = col.cell(*c).unwrap();
            let walls = openck_navgen::cover::Walls::new(&soup);
            let class = |v: u16| match v & 15 {
                0 => 0,
                2 => 1,
                15 => 3,
                _ => 2,
            };
            for n in g.world.navmeshes_in(*c) {
                let Some(Ok(Some(q))) = g
                    .set
                    .winner(*n)
                    .map(|(_, r)| openck_world::navmesh::geometry_of(r))
                else {
                    continue;
                };
                // Cover was searched for here, not forgotten.
                let searched = !q.cover_triangles.is_empty();
                let ours = Mesh {
                    vertices: q.vertices.clone(),
                    triangles: q.triangles.iter().map(|t| t.vertices).collect(),
                };
                for (i, t) in q.triangles.iter().enumerate() {
                    let c = ours.corners(i);
                    for e in (0..2).filter(|e| searched && !t.is_link(*e) && t.edges[*e] == -1) {
                        let (v, o) = (
                            t.cover >> (6 * e) & 15,
                            openck_navgen::cover::edge(&walls, c[e], c[(e + 1) % 3]),
                        );
                        exact[usize::from(v >= 4)] +=
                            usize::from(v >= 4 && o == v) + usize::from(v < 4 && o >= 4);
                        exact[2] += usize::from(v >= 4 && o.abs_diff(v) <= 1);
                        m[class(t.cover >> (6 * e))]
                            [class(openck_navgen::cover::edge(&walls, c[e], c[(e + 1) % 3]))] += 1;
                    }
                }
                let found: std::collections::HashSet<(usize, usize)> =
                    openck_navgen::cover::ledges(&ours, &soup)
                        .into_iter()
                        .map(|x| (x[0].0, x[1].0))
                        .collect();
                l[2] += found.len();
                for (i, t) in q.triangles.iter().enumerate() {
                    for e in (0..3).filter(|e| t.is_link(*e)) {
                        let k = &q.edge_links[t.edges[e] as usize];
                        if k.kind == 2 && k.navmesh == n.0 {
                            l[0] += 1;
                            l[1] += usize::from(found.contains(&(i, k.triangle as usize)));
                        }
                    }
                }
            }
        }
        (m, l, exact)
    };
    let (mut m, mut l, mut exact) = ([[0usize; 4]; 4], [0usize; 3], [0usize; 3]);
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        for h in hs {
            let (a, b, x) = h.join().unwrap();
            (0..3).for_each(|k| exact[k] += x[k]);
            (0..16).for_each(|k| m[k / 4][k % 4] += a[k / 4][k % 4]);
            (0..3).for_each(|k| l[k] += b[k]);
        }
    });
    for (n, r) in ["нет", "обрыв", "низкое", "стена"].iter().zip(m) {
        eprintln!(
            "у них {n}: у нас нет {}, обрыв {}, низкое {}, стена {}",
            r[0], r[1], r[2], r[3]
        );
    }
    let theirs: usize = m[2].iter().chain(&m[3]).sum();
    let ours: usize = m.iter().map(|r| r[2] + r[3]).sum();
    let both: usize = m[2][2] + m[2][3] + m[3][2] + m[3][3];
    eprintln!(
        "укрытий у них {theirs}, у нас {ours}, общих {both}; значение точно {} ±1 {}",
        exact[1], exact[2]
    );
    assert!(both * 100 > theirs * 80 && both * 100 > ours * 90 && exact[1] * 100 > theirs * 60);
    eprintln!(
        "уступов у них {}, из них наше правило даёт {}, всего наших {}",
        l[0], l[1], l[2]
    );
    // A Bethesda wall is a wall for us more often than anything else; we do not call a drop-off a wall.
    assert!(m[3][3] * 2 > m[3].iter().sum::<usize>());
    assert!(m[3][1] * 20 < m[3][3]);
}
