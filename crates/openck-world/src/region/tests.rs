use crate::region::*;

fn f(s: &[u8; 4], d: &[u8]) -> Field {
    Field::new(Sig(*s), d.to_vec())
}

#[test]
fn round_trip() {
    let fields = vec![
        f(b"EDID", b"Test\0"),
        f(b"RCLR", &[1, 2, 3, 0]),
        f(b"WNAM", &0x3Cu32.to_le_bytes()),
        f(b"RPLI", &1024u32.to_le_bytes()),
        f(b"RPLD", &[0; 24]),
        f(b"RPLI", &0u32.to_le_bytes()),
        f(b"RDAT", &[3, 0, 0, 0, 1, 50, 7, 0]),
        f(b"RDWT", &[0; 12]),
        f(b"RDAT", &[7, 0, 0, 0, 0, 50, 0, 0]),
        f(b"RDMO", &[0; 4]),
        f(b"RDSA", &[0; 12]),
    ];
    let mut r = Region::decode(&fields);
    assert_eq!(r.encode(), fields);
    assert_eq!(
        (r.areas.len(), r.data.len(), r.edid().as_str()),
        (2, 2, "Test")
    );
    assert_eq!(r.areas[1].points, None);
    let w = Weather {
        weather: 0x800,
        chance: 40,
        global: 0,
    };
    r.data[0].set_weathers(&[w, w]);
    assert_eq!(r.data[0].weathers().unwrap(), [w, w]);
    let s = Sound {
        sound: 1,
        flags: 3,
        chance: 0.05,
    };
    r.data[1].set_sounds(&[s]);
    assert_eq!(r.data[1].sounds().unwrap(), [s]);
    assert_eq!(r.data[1].fields.len(), 2);
    assert_eq!(Region::decode(&r.encode()), r);
    // What was not parsed is kept.
    let odd = vec![f(b"EDID", b"X\0"), f(b"RDAT", &[1, 2]), f(b"RDWT", &[0; 5])];
    assert_eq!(Region::decode(&odd).encode(), odd);
}

#[test]
fn areas() {
    let a = Area::new(vec![
        [0.0, 0.0],
        [8192.0, 0.0],
        [8192.0, 4096.0],
        [0.0, 4096.0],
    ]);
    // Exactly along cell edges: by the CK rule a boundary along a shared side touches the right and top cells, not the
    // left
    // and bottom ones.
    let hit: Vec<(i32, i32)> = (-1..3)
        .flat_map(|x| (-1..2).map(move |y| (x, y)))
        .filter(|&(x, y)| a.covers(x, y))
        .collect();
    assert_eq!(hit, [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)]);
    // A small area inside a cell, and a cell entirely inside an area.
    let small = Area::new(vec![[10.0, 10.0], [20.0, 10.0], [10.0, 20.0]]);
    assert!(small.covers(0, 0) && !small.covers(1, 0));
    let big = Area::new(vec![[-1e5, -1e5], [1e5, -1e5], [1e5, 1e5], [-1e5, 1e5]]);
    assert!(big.covers(0, 0) && big.covers(-5, 7));
    assert!(a.contains([1.0, 1.0]) && !a.contains([-1.0, 1.0]));
    assert!(!a.self_crossing());
    let eight = Area::new(vec![[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]]);
    assert!(matches!(eight.validate(2), Err(Error::SelfCrossing(2))));
    let two = Area::new(vec![[0.0, 0.0], [10.0, 10.0]]);
    assert!(matches!(two.validate(0), Err(Error::FewPoints(0))));
    let nan = Area::new(vec![[0.0, 0.0], [f32::NAN, 10.0], [1.0, 1.0]]);
    assert!(matches!(nan.validate(0), Err(Error::NotFinite(0))));
}
