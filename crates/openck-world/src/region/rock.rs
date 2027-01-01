//! An object of a region on a huge rock: where the surface of the rock holds it (docs/formats/regions.md#is-a-huge-rock).

use openck_mesh::nif::Nif;

use crate::transform::Transform;

/// The faces of a model, in its own space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub faces: Vec<[[f32; 3]; 3]>,
}

/// The CK does not take a move less than this for one.
const LEAST: f32 = 0.1;

impl Shape {
    /// What is seen of a model; `None`: nothing.
    pub fn of(nif: &Nif) -> Option<Shape> {
        let scene = openck_mesh::nif::scene(nif).ok()?;
        let mut faces = Vec::new();
        for m in scene.meshes.iter().filter(|m| !m.hidden) {
            let corner = |i: u16| m.shape.vertices.positions.get(usize::from(i)).map(|v| m.world.apply(*v));
            faces.extend(m.shape.triangles.iter().filter_map(|t| Some([corner(t[0])?, corner(t[1])?, corner(t[2])?])));
        }
        (!faces.is_empty()).then_some(Shape { faces })
    }
}

/// The height of a face over a point, if it is there.
fn over(f: &[[f32; 3]; 3], p: [f32; 2]) -> Option<f32> {
    let [a, b, c] = f;
    let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if d.abs() < 1e-6 {
        return None;
    }
    let u = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / d;
    let v = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / d;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| u * a[2] + v * b[2] + (1.0 - u - v) * c[2])
}

/// The height of the rock under a point raised by its radius, as in the CK. That looks for the lowest vertices of the object
/// too, but only in meshes of the old kind: in those of SE it finds none and takes the place of the object. `None`: the
/// point is past the rock.
pub fn top(rock: &Shape, at: &Transform, radius: f32, p: [f32; 3]) -> Option<f32> {
    let from = p[2] + radius;
    let heights = rock.faces.iter().filter_map(|f| over(&f.map(|p| at.apply(p)), [p[0], p[1]]));
    heights.filter(|z| *z <= from).reduce(f32::max).filter(|z| from - z >= LEAST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_the_surface() {
        // A roof 100 high over the middle, and a floor under it that does not count.
        let rock = Shape {
            faces: vec![
                [[-100.0, -100.0, 0.0], [0.0, -100.0, 100.0], [0.0, 100.0, 100.0]],
                [[-100.0, -100.0, 0.0], [0.0, 100.0, 100.0], [-100.0, 100.0, 0.0]],
                [[0.0, -100.0, 100.0], [100.0, -100.0, 0.0], [100.0, 100.0, 0.0]],
                [[0.0, -100.0, 100.0], [100.0, 100.0, 0.0], [0.0, 100.0, 100.0]],
                [[-100.0, -100.0, -50.0], [100.0, -100.0, -50.0], [0.0, 100.0, -50.0]],
            ],
        };
        let at = |scale: f32| Transform { pos: [0.0; 3], rot: [0.0; 3], scale };
        let near = |a: Option<f32>, b: f32| assert!((a.unwrap() - b).abs() < 1e-2, "{a:?} {b}");
        near(top(&rock, &at(1.0), 200.0, [-50.0, 0.0, 10.0]), 50.0);
        // Twice as large the rock is twice as high.
        near(top(&rock, &at(2.0), 400.0, [0.0, 0.0, 0.0]), 200.0);
        // The ray starts under the roof: the radius is too small.
        near(top(&rock, &at(1.0), 20.0, [-10.0, -50.0, 0.0]), -50.0);
        assert_eq!(top(&rock, &at(1.0), 200.0, [150.0, 0.0, 0.0]), None, "past the rock");
    }
}
