use super::transform::*;
use super::*;

fn close(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < eps)
}

#[test]
fn grid() {
    assert_eq!(grid_of(0.0, 0.0), (0, 0));
    assert_eq!(grid_of(4095.9, -0.1), (0, -1));
    assert_eq!(grid_of(-4096.0, 8192.0), (-1, 2));
}

#[test]
fn angles_round_trip() {
    let mut n = 0;
    for x in [0.0f32, 0.3, 1.2, 3.0, 5.9] {
        for y in [0.0f32, 0.4, 1.0, 5.5] {
            for z in [0.0f32, 0.7, 2.5, 6.2] {
                let t = Transform {
                    rot: [x, y, z],
                    ..Default::default()
                };
                let back = angles_of(&t.rotation());
                let m2 = rotation_with(back, Order::ZYX);
                let m = t.rotation();
                for i in 0..3 {
                    assert!(close(m[i], m2[i], 1e-5), "{:?} → {:?}", t.rot, back);
                }
                n += 1;
            }
        }
    }
    assert_eq!(n, 80);
    // Without gimbal lock the angles come back unchanged.
    let back = angles_of(&rotation_with([0.3, 0.4, 2.5], Order::ZYX));
    assert!(close(back, [0.3, 0.4, 2.5], 1e-5), "{back:?}");
}

#[test]
fn clockwise_about_z() {
    // A 90° clockwise rotation around Z (seen from above): +Y (north) turns into +X (east).
    let t = Transform {
        rot: [0.0, 0.0, std::f32::consts::FRAC_PI_2],
        ..Default::default()
    };
    assert!(close(t.apply([0.0, 1.0, 0.0]), [1.0, 0.0, 0.0], 1e-6));
}

#[test]
fn rotate_world_adds_up() {
    let mut t = Transform::default();
    t.rotate_world(2, 0.5);
    t.rotate_world(2, 0.25);
    assert!(close(t.rot, [0.0, 0.0, 0.75], 1e-6), "{:?}", t.rot);
    t.set_degrees([0.0, 0.0, -90.0]);
    assert!((t.degrees()[2] - 270.0).abs() < 1e-3);
}

#[test]
fn data_bytes() {
    let t = Transform {
        pos: [1.0, -2.0, 3.5],
        rot: [0.1, 0.2, 0.3],
        scale: 1.0,
    };
    let b = t.data_bytes();
    assert_eq!(Transform::from_fields(Some(&b), None), t);
    let s = 2.0f32.to_le_bytes();
    assert_eq!(Transform::from_fields(Some(&b), Some(&s)).scale, 2.0);
}
