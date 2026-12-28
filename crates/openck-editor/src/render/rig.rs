//! Meshes that are put on moving bones every frame: the body of an actor in its window (docs/ck/animations.md).

use std::collections::HashMap;

use glam::{Mat4, Vec3};
use openck_mesh::nif::Skin;

use super::load::{Vertex, matrix};

pub type Bones = HashMap<Vec<u8>, Mat4>;
/// How far the vertices of a shape are moved before the bones take them.
pub type Moved = HashMap<String, Vec<[f32; 3]>>;

#[derive(Clone, Debug)]
pub enum Hang {
    /// The bones with what goes from the mesh to each, and the numbers and weights of every vertex.
    Skin { bones: Vec<(Vec<u8>, Mat4)>, weights: Vec<Vec<(usize, f32)>> },
    /// The whole mesh is in the hands of one bone.
    Held(Vec<u8>, Mat4),
}

#[derive(Clone, Debug)]
pub struct Rig {
    /// The number of the mesh in the model.
    pub mesh: usize,
    pub shape: String,
    /// As they are in the file, before the bones.
    pub vertices: Vec<Vertex>,
    pub hang: Hang,
}

impl Hang {
    pub fn skin(s: Skin) -> Hang {
        Hang::Skin { bones: s.bones.into_iter().map(|(n, t)| (n, matrix(&t))).collect(), weights: s.weights }
    }
}

fn unpack(n: [i8; 4]) -> Vec3 {
    Vec3::new(f32::from(n[0]), f32::from(n[1]), f32::from(n[2]))
}

fn pack(v: Vec3) -> [i8; 4] {
    let v = v.normalize_or_zero() * 127.0;
    [v.x.round() as i8, v.y.round() as i8, v.z.round() as i8, 0]
}

impl Rig {
    /// The place of the mesh and its vertices, if they change; `None` when a bone is not there.
    pub fn posed(&self, at: &Bones, moved: &Moved) -> Option<(Mat4, Option<Vec<Vertex>>)> {
        let (bones, weights) = match &self.hang {
            Hang::Held(bone, own) => return Some((*at.get(bone)? * *own, None)),
            Hang::Skin { bones, weights } => (bones, weights),
        };
        let all: Vec<Mat4> = bones.iter().map(|(n, t)| Some(*at.get(n)? * *t)).collect::<Option<_>>()?;
        let off = moved.get(&self.shape).filter(|m| m.len() == self.vertices.len());
        let one = |i: usize| {
            let (v, w) = (&self.vertices[i], &weights[i]);
            // A vertex without weights stays where the file has it.
            let m = w.iter().fold(Mat4::ZERO, |m, (b, w)| m + all[*b] * *w);
            let m = if w.is_empty() { Mat4::IDENTITY } else { m };
            let turn = |n: [i8; 4]| pack(m.transform_vector3(unpack(n)));
            let p = Vec3::from(v.position) + off.map_or(Vec3::ZERO, |o| o[i].into());
            Vertex { position: m.transform_point3(p).to_array(), normal: turn(v.normal), along_u: turn(v.along_u), along_v: turn(v.along_v), ..*v }
        };
        Some((Mat4::IDENTITY, Some((0..self.vertices.len().min(weights.len())).map(one).collect())))
    }
}
