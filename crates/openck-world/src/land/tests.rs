use crate::land::format::*;
use crate::land::normals::{Kernel, normal_at, normal_for};
use crate::land::terrain::{test_paint, test_places, test_quads};
use openck_esp::{Field, Sig};

fn heights_bytes(offset: f32, deltas: &[i8]) -> Vec<u8> {
    let mut b = offset.to_le_bytes().to_vec();
    let mut d = vec![0u8; POINTS];
    for (i, v) in deltas.iter().enumerate() {
        d[i] = *v as u8;
    }
    b.extend(d);
    b.extend([1, 2, 3]);
    b
}

#[test]
fn vhgt_round_trip() {
    // Row 0: 0, +2, +2…; the first point of row 1 is +5 from the first point of row 0.
    let mut d = vec![0i8; POINTS];
    d[1] = 2;
    d[2] = 2;
    d[SIDE] = 5;
    d[SIDE + 1] = -1;
    let b = heights_bytes(-100.0, &d);
    let h = Heights::decode(&b).unwrap();
    assert_eq!(h.z(0, 0), -800.0);
    assert_eq!(h.z(0, 2), -768.0);
    assert_eq!(h.z(1, 0), -760.0);
    assert_eq!(h.z(1, 1), -768.0);
    assert_eq!(h.tail, [1, 2, 3]);
    assert_eq!(h.encode().unwrap(), b);
    let mut h2 = h.clone();
    h2.set_z(5, 5, 200.0);
    let back = Heights::decode(&h2.encode().unwrap()).unwrap();
    assert_eq!(back.z(5, 5), 200.0);
    // Too steep a drop.
    h2.set_z(5, 6, 200.0 + 8.0 * 200.0);
    assert!(h2.encode().is_err());
}

#[test]
fn land_round_trip_and_new_parts() {
    let fields = vec![
        Field::new(Sig(*b"DATA"), 1u32.to_le_bytes().to_vec()),
        Field::new(Sig(*b"XXXX"), vec![9]),
        Field::new(Sig(*b"VHGT"), heights_bytes(0.0, &[])),
        Field::new(
            Sig(*b"BTXT"),
            LayerHeader {
                texture: 0x0100_0800,
                quadrant: 2,
                pad: 7,
                layer: -1,
            }
            .encode(),
        ),
        Field::new(Sig(*b"ATXT"), vec![0, 8, 0, 1, 2, 0, 0, 0]),
        Field::new(
            Sig(*b"VTXT"),
            encode_alpha(&[AlphaPoint {
                position: 3,
                pad: 0x1234,
                opacity: 0.5,
            }]),
        ),
    ];
    let mut l = Land::decode(&fields);
    assert_eq!(l.encode().unwrap(), fields);
    assert_eq!(l.layers.len(), 2);
    assert_eq!(l.rest.len(), 1);
    // New VNML and VCLR go before and after VHGT respectively.
    l.normals = Some(vec![[0, 0, 127]; POINTS]);
    l.colors = Some(vec![[255; 3]; POINTS]);
    let sigs: Vec<String> = l
        .encode()
        .unwrap()
        .iter()
        .map(|f| f.sig.to_string())
        .collect();
    assert_eq!(
        sigs,
        [
            "DATA", "XXXX", "VNML", "VHGT", "VCLR", "BTXT", "ATXT", "VTXT"
        ]
    );
}

#[test]
fn shared_points() {
    // A point inside is in one cell; on an edge, in two; on a corner, in four.
    assert_eq!(test_places(5, 7), vec![((0, 0), 7, 5)]);
    assert_eq!(test_places(32, 7).len(), 2);
    assert!(test_places(32, 7).contains(&((0, 0), 7, 32)));
    assert!(test_places(32, 7).contains(&((1, 0), 7, 0)));
    assert_eq!(test_places(-32, 0).len(), 4);
    assert!(test_places(-1, -1).contains(&((-1, -1), 31, 31)));
    // Quadrants: the middle of the cell is in all four.
    assert_eq!(test_quads(0, 0), vec![(0, 0)]);
    assert_eq!(test_quads(16, 16).len(), 4);
    assert_eq!(test_quads(32, 32), vec![(3, 16 * 17 + 16)]);
    assert_eq!(test_quads(16, 3), vec![(0, 16 * 17 + 3), (2, 3)]);
}

#[test]
fn normals_flat_and_slope() {
    for k in [Kernel::Central, Kernel::Sobel, Kernel::Faces4] {
        assert_eq!(normal_at(k, |_, _| Some(100.0)), [0, 0, 127]);
        // A slope rising along X: the normal faces −X.
        let n = normal_at(k, |_, dc| Some(dc as f32 * 128.0));
        assert!(n[0] < -80 && n[1] == 0 && n[2] > 80, "{n:?}");
    }
}

/// Points from LAND saved by CK 1.7.99 (Tamriel, 2026-11-30): place, 3 × 3 neighbour heights (south → north), normal.
#[test]
fn normals_like_ck() {
    type Case = ((i32, i32), [f32; 9], [i8; 3]);
    let cases: [Case; 5] = [
        ((221, -125), [0.0, 1.0, 4.0, -4.0, 0.0, -3.0, -9.0, -11.0, -14.0], [-2, 44, 118]),
        ((222, -125), [4.0, 7.0, 8.0, 3.0, 0.0, 1.0, -8.0, -11.0, -9.0], [6, 61, 110]),
        ((213, -122), [10.0, 8.0, 1.0, 2.0, 0.0, -3.0, -3.0, -4.0, -5.0], [18, 43, 117]),
        ((202, -116), [3.0, 2.0, 1.0, 0.0, 0.0, -3.0, -3.0, -4.0, -7.0], [11, 25, 123]),
        ((218, -96), [-3.0, -3.0, -2.0, -1.0, 0.0, 0.0, 1.0, 2.0, 2.0], [-3, -17, 125]),
    ];
    for ((gx, gy), h, want) in cases {
        let z = |dr: i32, dc: i32| Some(h[((dr + 1) * 3 + dc + 1) as usize] * 8.0);
        assert_eq!(normal_for(Kernel::Ck, gx, gy, z), want, "{gx} {gy}");
    }
    for (gx, gy) in [(0, 0), (16, 5), (3, 4), (3, 5)] {
        assert_eq!(normal_for(Kernel::Ck, gx, gy, |_, _| Some(7.0)), [0, 0, 127]);
        assert_eq!(normal_for(Kernel::Ck, gx, gy, |_, _| None), [0, 0, 127]);
    }
}

#[test]
fn paint_layers() {
    let mut l = Land::default();
    l.layers.push(Layer::Base(LayerHeader {
        texture: 0x10,
        quadrant: 0,
        pad: 0,
        layer: -1,
    }));
    // A new texture → new layer 0.
    assert!(test_paint(&mut l, 0, 5, 0x20, 0.5));
    assert!(test_paint(&mut l, 0, 5, 0x30, 1.0));
    let alpha = |l: &Land, t: u32| {
        l.layers.iter().find_map(|x| match x {
            Layer::Alpha(h, a) if h.texture == t => Some((h.layer, a.clone().unwrap())),
            _ => None,
        })
    };
    assert_eq!(alpha(&l, 0x20).unwrap().0, 0);
    assert_eq!(alpha(&l, 0x30).unwrap().0, 1);
    // Painting 0x20 fully: layer 1 above it fades and the point leaves it.
    assert!(test_paint(&mut l, 0, 5, 0x20, 1.0));
    assert_eq!(alpha(&l, 0x20).unwrap().1[0].opacity, 1.0);
    assert!(alpha(&l, 0x30).unwrap().1.is_empty());
    // The base: all alpha layers at the point fade.
    assert!(test_paint(&mut l, 0, 5, 0x10, 1.0));
    assert!(alpha(&l, 0x20).unwrap().1.is_empty());
}

/// VHGT height step from the CK code: the fraction is dropped, then a 3-bit shift.
#[test]
fn ck_height_step() {
    use crate::land::format::ck_step;
    assert_eq!(ck_step(-4590.0), -574);
    assert_eq!(ck_step(9399.0), 1174);
    assert_eq!(ck_step(100.0), 12);
    assert_eq!(ck_step(-8.5), -1);
    assert_eq!(ck_step(-7.5), -1);
}
