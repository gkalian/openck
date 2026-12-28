//! Simple scenes where the answer is known.
use openck_world::collision::Soup;
use openck_navgen::{Area, Params, build, distance};

fn quad(s: &mut Soup, p: [[f32; 3]; 4]) {
    s.push([p[0], p[1], p[2]], None);
    s.push([p[0], p[2], p[3]], None);
}

fn floor(s: &mut Soup, x: [f32; 2], y: [f32; 2], z: f32) {
    quad(
        s,
        [
            [x[0], y[0], z],
            [x[1], y[0], z],
            [x[1], y[1], z],
            [x[0], y[1], z],
        ],
    );
}

fn on(m: &openck_navgen::Mesh, p: [f32; 3]) -> bool {
    (0..m.triangles.len()).any(|t| {
        let d = distance(m.corners(t), p);
        d[0] == 0.0 && d[1] < 16.0
    })
}

#[test]
fn room_wall_and_step() {
    let mut s = Soup::default();
    floor(&mut s, [0.0, 1024.0], [0.0, 1024.0], 0.0);
    // A wall across with a 128 passage at the edge, a step of 24 (allowed) and a ledge of 96 (not allowed).
    for x in [496.0, 528.0] {
        quad(
            &mut s,
            [
                [x, 128.0, 0.0],
                [x, 1024.0, 0.0],
                [x, 1024.0, 256.0],
                [x, 128.0, 256.0],
            ],
        );
    }
    floor(&mut s, [1024.0, 1280.0], [0.0, 1024.0], 24.0);
    floor(&mut s, [-256.0, 0.0], [0.0, 1024.0], 96.0);
    let m = build(&s, Area::All, &[[200.0, 500.0, 100.0]], &Params::default()).unwrap();
    assert!(
        on(&m, [200.0, 500.0, 0.0]) && on(&m, [800.0, 500.0, 0.0]),
        "обе комнаты: есть проход"
    );
    assert!(
        !on(&m, [512.0, 600.0, 0.0]) && !on(&m, [490.0, 600.0, 0.0]),
        "у стены отступ"
    );
    assert!(on(&m, [1150.0, 500.0, 24.0]) && !on(&m, [-128.0, 500.0, 96.0]));
    assert_eq!(
        m.parts()
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        1
    );
    for t in 0..m.triangles.len() {
        let [a, b, c] = m.corners(t);
        assert!(openck_world::navmesh::mesh::area2(a, b, c) > 0.0);
    }
    // Without start points the ledge is built too.
    assert!(on(
        &build(&s, Area::All, &[], &Params::default()).unwrap(),
        [-128.0, 500.0, 96.0]
    ));
}

#[test]
fn low_ceiling_and_hill() {
    let mut s = Soup::default();
    floor(&mut s, [0.0, 512.0], [0.0, 512.0], 0.0);
    floor(&mut s, [0.0, 256.0], [0.0, 512.0], 64.0);
    let m = build(&s, Area::All, &[[400.0, 256.0, 0.0]], &Params::default()).unwrap();
    assert!(
        on(&m, [400.0, 256.0, 0.0]) && !on(&m, [128.0, 256.0, 0.0]),
        "под потолком 64 не пройти"
    );
    // A hill: the mesh follows it rather than passing through.
    let mut s = Soup::default();
    let z = |x: f32| 200.0 * (x / 1024.0 * std::f32::consts::PI).sin();
    for k in 0..16 {
        let (a, b) = (k as f32 * 64.0, (k + 1) as f32 * 64.0);
        quad(
            &mut s,
            [
                [a, 0.0, z(a)],
                [b, 0.0, z(b)],
                [b, 1024.0, z(b)],
                [a, 1024.0, z(a)],
            ],
        );
    }
    let p = Params::default();
    let m = build(&s, Area::All, &[], &p).unwrap();
    for t in &m.triangles {
        for e in 0..3 {
            let (a, b) = (
                m.vertices[t[e] as usize],
                m.vertices[t[(e + 1) % 3] as usize],
            );
            let c: [f32; 3] = std::array::from_fn(|k| (a[k] + b[k]) / 2.0);
            let long = (a[0] - b[0]).hypot(a[1] - b[1]) >= p.edge;
            assert!(
                !long || s.gap(c).is_none_or(|g| g.abs() <= p.off + 1.0),
                "{c:?}"
            );
        }
    }
}

#[test]
fn bad_input() {
    let p = Params::default();
    assert!(
        build(&Soup::default(), Area::All, &[], &p)
            .unwrap()
            .triangles
            .is_empty()
    );
    let mut s = Soup::default();
    floor(&mut s, [0.0, 1e6], [0.0, 64.0], 0.0);
    s.push([[0.0; 3]; 3], None);
    assert!(build(&s, Area::All, &[], &p).is_err() || s.triangles.len() < 3);
    for bad in [
        Params { cell: 0.0, ..p },
        Params {
            cell: f32::NAN,
            ..p
        },
        Params { slope: 90.0, ..p },
        Params { radius: -1.0, ..p },
        Params { radius: 1e9, ..p },
        Params {
            height: f32::INFINITY,
            ..p
        },
    ] {
        assert!(build(&s, Area::All, &[], &bad).is_err(), "{bad:?}");
    }
    let mut s = Soup::default();
    floor(&mut s, [0.0, 4096.0], [0.0, 4096.0], 0.0);
    assert!(
        build(
            &s,
            Area::Cell { x: 0, y: 0 },
            &[],
            &Params { cell: 7.0, ..p }
        )
        .is_err()
    );
    assert!(
        build(&s, Area::All, &[[f32::NAN; 3], [1e30; 3]], &p)
            .unwrap()
            .triangles
            .is_empty()
    );
}

#[test]
fn gap_passage_and_island() {
    let p = Params::default();
    let seed = [[100.0, 256.0, 10.0]];
    // A 32 gap between tiles is bridged, 96 is not; a wall in the gap prevents bridging.
    for (gap, wall, joined) in [
        (32.0, false, true),
        (96.0, false, false),
        (32.0, true, false),
    ] {
        let mut s = Soup::default();
        floor(&mut s, [0.0, 400.0], [0.0, 512.0], 0.0);
        floor(&mut s, [400.0 + gap, 900.0], [0.0, 512.0], 0.0);
        if wall {
            quad(
                &mut s,
                [
                    [416.0, 0.0, -50.0],
                    [416.0, 512.0, -50.0],
                    [416.0, 512.0, 200.0],
                    [416.0, 0.0, 200.0],
                ],
            );
        }
        let m = build(&s, Area::All, &seed, &p).unwrap();
        assert_eq!(
            on(&m, [700.0, 256.0, 0.0]),
            joined,
            "щель {gap}, стена {wall}"
        );
    }
    // A 40 passage is closed with the normal margin and open with the narrow one.
    let room = |w: f32| {
        let mut s = Soup::default();
        floor(&mut s, [0.0, 1200.0], [0.0, 512.0], 0.0);
        for (a, b) in [(0.0, 256.0 - w / 2.0), (256.0 + w / 2.0, 512.0)] {
            for y in [a, b] {
                quad(
                    &mut s,
                    [
                        [500.0, y, 0.0],
                        [700.0, y, 0.0],
                        [700.0, y, 200.0],
                        [500.0, y, 200.0],
                    ],
                );
            }
            for x in [500.0, 700.0] {
                quad(
                    &mut s,
                    [[x, a, 0.0], [x, b, 0.0], [x, b, 200.0], [x, a, 200.0]],
                );
            }
            floor(&mut s, [500.0, 700.0], [a, b], 200.0);
        }
        s
    };
    let joined = |s: &Soup, p: &Params| {
        let m = build(s, Area::All, &seed, p).unwrap();
        on(&m, [1000.0, 256.0, 0.0]) && on(&m, [600.0, 256.0, 0.0])
    };
    assert!(joined(&room(160.0), &Params { tight: None, ..p }));
    assert!(!joined(&room(40.0), &Params { tight: None, ..p }));
    assert!(joined(&room(40.0), &p), "узкий проход");
    assert!(!joined(&room(16.0), &p), "щель, куда не протиснуться");
    // A tabletop that a start point landed on does not become navmesh.
    let mut s = Soup::default();
    floor(&mut s, [0.0, 800.0], [0.0, 800.0], 0.0);
    floor(&mut s, [350.0, 430.0], [350.0, 430.0], 60.0);
    let m = build(
        &s,
        Area::All,
        &[[100.0, 100.0, 0.0], [390.0, 390.0, 62.0]],
        &p,
    )
    .unwrap();
    assert!(on(&m, [100.0, 100.0, 0.0]) && !on(&m, [390.0, 390.0, 60.0]));
}
