use std::sync::Arc;

use crate::morph::{Weight, apply};
use crate::tint::{SIZE, blend, difference, to_dds};
use crate::tri::*;

fn sample() -> Tri {
    Tri {
        vertices: vec![[0.0, 1.0, 2.0], [3.0, 4.0, 5.0], [6.0, 7.0, 8.0]],
        triangles: vec![[0, 1, 2]],
        flags: 1,
        uvs: vec![[0.0, 0.5]; 3],
        uv_triangles: vec![[0, 1, 2]],
        morphs: vec![Morph {
            name: Name(b"BrowUp\0".to_vec()),
            scale: 0.5,
            deltas: vec![[1, -2, 4], [0, 0, 0], [7, 7, 7]],
        }],
        modifiers: vec![
            Modifier {
                name: Name(b"A\0".to_vec()),
                vertices: vec![2],
                positions: vec![[9.0; 3]],
            },
            Modifier {
                name: Name(b"B\0".to_vec()),
                vertices: vec![0, 1],
                positions: vec![[1.0; 3], [2.0; 3]],
            },
        ],
        reserved: [0; 4],
    }
}

#[test]
fn round_trip() {
    let t = sample();
    let back = Tri::decode(&t.encode().unwrap()).unwrap();
    assert_eq!(back, t);
    assert_eq!(back.morph("browup").unwrap().delta(0), [0.5, -1.0, 2.0]);
    assert!(back.morph("нет").is_none());
}

#[test]
fn broken_files() {
    let b = sample().encode().unwrap();
    assert_eq!(Tri::decode(b"FR"), Err(TriError::Magic));
    // A file truncated at any byte is an error, not a panic.
    for n in 0..b.len() {
        assert!(Tri::decode(&b[..n]).is_err(), "{n}");
    }
    let mut long = b.clone();
    long.push(0);
    assert_eq!(Tri::decode(&long), Err(TriError::Trailing(1)));
    // A huge counter is an error, without allocating memory. Field 6 is flags, not a counter.
    for field in (0..10).filter(|f| *f != 6) {
        let mut x = b.clone();
        x[8 + 4 * field..12 + 4 * field].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Tri::decode(&x).is_err(), "{field}");
    }
    let mut t = sample();
    t.morphs[0].deltas.pop();
    assert!(t.encode().is_err());
}

/// A block of 4 vertices with small deltas is skipped entirely, an incomplete last one never is.
#[test]
fn morph_blocks() {
    let n = 14;
    let mut t = sample();
    t.vertices = vec![[0.0; 3]; n];
    let mut deltas = vec![[5, 0, 0]; n]; // 0.005 is below the threshold
    deltas[6] = [0, 0, -20];
    t.morphs = vec![Morph {
        name: Name(b"NoseUp\0".to_vec()),
        scale: 0.001,
        deltas,
    }];
    let weight = |tri, name: &str| Weight {
        tri,
        name: name.into(),
        value: 0.5,
    };
    let base = vec![[1.0; 3]; n];
    let tris = [(2, Arc::new(t))];
    let v = apply(&base, &tris, &[weight(2, "noseup")]);
    let moved: Vec<bool> = v.iter().map(|p| p[0] != 1.0 || p[2] != 1.0).collect();
    // The first block stays, the second moves because of vertex 6, the third stays, the tail moves.
    let expect = [[false; 4], [true; 4], [false; 4]].concat();
    assert_eq!(moved[..12], expect);
    assert_eq!(moved[12..], [true, true]);
    assert_eq!(v[4][0], 1.0 + 5.0 * (0.001f32 * 0.5));
    // Another TRI kind, another name, another vertex count: no change.
    assert_eq!(apply(&base, &tris, &[weight(0, "NoseUp")]), base);
    assert_eq!(apply(&base, &tris, &[weight(2, "NoseDown")]), base);
    let short = &base[..5];
    assert_eq!(apply(short, &tris, &[weight(2, "NoseUp")]), short);
}

#[test]
fn tint_layers() {
    let n = (SIZE * SIZE) as usize;
    let full = Arc::new(vec![1.0; n]);
    let mut half = vec![0.0; n];
    half[1] = 0.5;
    let half = Arc::new(half);
    // Without layers it is gray (Staff of Shalidor); skin tone with opacity 0.41 is from a CK file (Dwarfsphere).
    assert_eq!(blend(&[]).pixel(0, 0), [128, 128, 128, 255]);
    let skin = (full.clone(), [48, 95, 101], 0.41);
    assert_eq!(blend(&[skin]).pixel(5, 5), [95, 114, 117, 255]);
    // Exactly 49.5 rounds up, as in the CK file (00736707).
    let tie = (full.clone(), [128, 112, 0], 0.61);
    assert_eq!(blend(&[tie]).pixel(5, 5), [128, 118, 50, 255]);
    // The top layer goes on top only where there is a mask.
    let a = blend(&[
        (full.clone(), [100, 100, 100], 1.0),
        (half, [200, 0, 100], 1.0),
    ]);
    assert_eq!(a.pixel(0, 0), [100, 100, 100, 255]);
    assert_eq!(a.pixel(1, 0), [150, 50, 100, 255]);
    let b = blend(&[(full, [100, 100, 100], 1.0)]);
    assert_eq!(difference(&a, &a).unwrap(), 0.0);
    assert_eq!(difference(&a, &b).unwrap(), 50.0 / 16.0);
    // The DDS reads back.
    let bytes = to_dds(&a);
    let d = openck_mesh::dds::Dds::parse(&bytes).unwrap();
    assert_eq!(d.expected_len(), bytes.len());
    assert_eq!(d.decode(&bytes, 0, 0).unwrap(), a);
}
