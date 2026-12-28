//! Skinned meshes in the pose of the bones written in the file: how a model looks without a skeleton of its own.

use std::collections::HashMap;

use crate::nif::blocks::{Parsed, Ref, SkinData, SkinInstance, SkinPartition, Transform, parse_block};
use crate::nif::scene::{Mesh, Scene, scene};
use crate::nif::{Nif, Result};

/// The scene with skinned meshes put where their bones are. Parts of one model may be modelled in different spaces
/// (the eyes of the vanilla bear lie beside its head) and only meet through the bones.
///
/// Such a mesh gets `world` without its own transform: the engine ignores it for skinned ones.
pub fn scene_posed(nif: &Nif) -> Result<Scene> {
    scene_on(nif, &HashMap::new())
}

/// The places of the nodes of a skeleton, by lowercase name.
pub fn skeleton(nif: &Nif) -> Result<HashMap<Vec<u8>, Transform>> {
    let bs = nif.header.bs_version;
    let parsed: Vec<Option<Parsed>> = nif.blocks.iter().map(|b| parse_block(b, bs)).collect::<Result<_>>()?;
    let worlds = node_worlds(nif, &parsed);
    Ok(named(nif, &parsed).filter_map(|(i, name)| Some((name, worlds[i]?))).collect())
}

fn named<'a>(nif: &'a Nif, parsed: &'a [Option<Parsed>]) -> impl Iterator<Item = (usize, Vec<u8>)> + 'a {
    parsed.iter().enumerate().filter_map(|(i, p)| match p {
        Some(Parsed::Node(n)) => Some((i, nif.string(n.av.net.name)?.to_ascii_lowercase())),
        _ => None,
    })
}

/// The scene with skinned meshes on the bones of a skeleton ([`skeleton`]); a bone it does not have stays where the
/// file puts it. Parts of one actor agree only this way: each file has its own places for the bones.
pub fn scene_on(nif: &Nif, bones: &HashMap<Vec<u8>, Transform>) -> Result<Scene> {
    let mut out = scene(nif)?;
    if out.meshes.iter().any(Mesh::is_skinned) {
        let bs = nif.header.bs_version;
        let parsed: Vec<Option<Parsed>> = nif.blocks.iter().map(|b| parse_block(b, bs)).collect::<Result<_>>()?;
        let mut worlds = node_worlds(nif, &parsed);
        for (i, name) in named(nif, &parsed) {
            if let Some(t) = bones.get(&name) {
                worlds[i] = Some(*t);
            }
        }
        for m in out.meshes.iter_mut().filter(|m| m.is_skinned()) {
            pose(&parsed, &worlds, m);
        }
    }
    Ok(out)
}

/// How a mesh hangs on its bones, to be put on them again and again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    /// The lowercase name and what goes from the mesh to the bone.
    pub bones: Vec<(Vec<u8>, Transform)>,
    /// Numbers of bones and weights by vertex; the weights make 1.
    pub weights: Vec<Vec<(usize, f32)>>,
}

/// The skins of the meshes of a scene, in their order; `None` for a mesh without one.
pub fn skins(nif: &Nif, sc: &Scene) -> Result<Vec<Option<Skin>>> {
    let bs = nif.header.bs_version;
    let parsed: Vec<Option<Parsed>> = nif.blocks.iter().map(|b| parse_block(b, bs)).collect::<Result<_>>()?;
    let names: HashMap<usize, Vec<u8>> = named(nif, &parsed).collect();
    let one = |m: &Mesh| {
        let Some(Parsed::SkinInstance(skin)) = get(&parsed, m.shape.skin) else { return None };
        let (Some(Parsed::SkinData(data)), Some(Parsed::SkinPartition(partition))) = (get(&parsed, skin.data), get(&parsed, skin.partition)) else { return None };
        if skin.bones.len() != data.bones.len() {
            return None;
        }
        let bones: Vec<_> = skin.bones.iter().zip(&data.bones).map(|(n, b)| Some((names.get(&usize::try_from(*n).ok()?)?.clone(), b.transform))).collect::<Option<_>>()?;
        let mut weights = weights(partition, bones.len(), m.shape.vertices.positions.len())?;
        for w in &mut weights {
            let all: f32 = w.iter().map(|w| w.1).sum();
            w.iter_mut().for_each(|w| w.1 /= all);
        }
        Some(Skin { bones, weights })
    };
    Ok(sc.meshes.iter().map(one).collect())
}

/// The nodes of a skeleton, parents first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    /// The lowercase name, the number of the parent, the place in it.
    pub nodes: Vec<(Vec<u8>, Option<usize>, Transform)>,
}

impl Tree {
    pub fn read(nif: &Nif) -> Result<Tree> {
        let bs = nif.header.bs_version;
        let parsed: Vec<Option<Parsed>> = nif.blocks.iter().map(|b| parse_block(b, bs)).collect::<Result<_>>()?;
        let names: HashMap<usize, Vec<u8>> = named(nif, &parsed).collect();
        let (mut out, mut seen) = (Tree::default(), vec![false; parsed.len()]);
        let mut todo: Vec<(Ref, Option<usize>)> = nif.roots.iter().map(|&r| (r, None)).collect();
        while let Some((r, parent)) = todo.pop() {
            let Some(Parsed::Node(n)) = get(&parsed, r) else { continue };
            if !std::mem::replace(&mut seen[r as usize], true) {
                out.nodes.push((names.get(&(r as usize)).cloned().unwrap_or_default(), parent, n.av.transform));
                let me = Some(out.nodes.len() - 1);
                todo.extend(n.children.iter().map(|&c| (c, me)));
            }
        }
        Ok(out)
    }

    /// A node and all that hangs on it, by their names.
    pub fn under(&self, name: &[u8]) -> Vec<&[u8]> {
        let mut on = vec![false; self.nodes.len()];
        for (i, (n, parent, _)) in self.nodes.iter().enumerate() {
            on[i] = n == name || parent.is_some_and(|p| on[p]);
        }
        self.nodes.iter().zip(on).filter(|x| x.1).map(|x| &x.0.0[..]).collect()
    }

    /// Where the nodes are when some of them are put elsewhere; the others go with their parents.
    pub fn posed(&self, put: &HashMap<Vec<u8>, Transform>) -> HashMap<Vec<u8>, Transform> {
        let mut worlds: Vec<Transform> = Vec::with_capacity(self.nodes.len());
        for (name, parent, own) in &self.nodes {
            worlds.push(put.get(name).copied().unwrap_or_else(|| parent.map_or(*own, |p| worlds[p].then(own))));
        }
        self.nodes.iter().map(|n| n.0.clone()).zip(worlds).collect()
    }
}

fn get(parsed: &[Option<Parsed>], r: Ref) -> Option<&Parsed> {
    parsed.get(usize::try_from(r).ok()?)?.as_ref()
}

fn node_worlds(nif: &Nif, parsed: &[Option<Parsed>]) -> Vec<Option<Transform>> {
    let mut out = vec![None; parsed.len()];
    let mut todo: Vec<(Ref, Transform)> = nif.roots.iter().map(|&r| (r, Transform::IDENTITY)).collect();
    while let Some((r, parent)) = todo.pop() {
        let Some(Parsed::Node(n)) = get(parsed, r) else { continue };
        let slot = &mut out[r as usize];
        if slot.is_none() {
            let world = parent.then(&n.av.transform);
            *slot = Some(world);
            todo.extend(n.children.iter().map(|&c| (c, world)));
        }
    }
    out
}

/// Leaves the mesh as it is when the bones are missing or the numbers are bad.
fn pose(parsed: &[Option<Parsed>], worlds: &[Option<Transform>], m: &mut Mesh) {
    let Some(Parsed::SkinInstance(skin)) = get(parsed, m.shape.skin) else { return };
    let Some(Parsed::SkinData(data)) = get(parsed, skin.data) else { return };
    let Some(bones) = bone_transforms(worlds, skin, data) else { return };
    let Some(first) = bones.first() else { return };
    // Most models are saved in the pose they were bound in: one transform for all the bones.
    if bones.iter().all(|b| near(b, first)) {
        m.world = *first;
        return;
    }
    let Some(Parsed::SkinPartition(partition)) = get(parsed, skin.partition) else { return };
    let v = &mut m.shape.vertices;
    let Some(weights) = weights(partition, bones.len(), v.positions.len()) else { return };
    for (i, w) in weights.iter().enumerate() {
        let total: f32 = w.iter().map(|w| w.1).sum();
        if total <= 0.0 {
            continue;
        }
        let blend = |f: &dyn Fn(&Transform) -> [f32; 3]| {
            let mut s = [0.0; 3];
            for &(b, w) in w {
                let p = f(&bones[b]);
                (0..3).for_each(|k| s[k] += p[k] * w / total);
            }
            s
        };
        let p = v.positions[i];
        v.positions[i] = blend(&|t| t.apply(p));
        for list in [&mut v.normals, &mut v.tangents, &mut v.bitangents] {
            if let Some(d) = list.get_mut(i) {
                let old = *d;
                let new = blend(&|t| Transform { translation: [0.0; 3], scale: 1.0, ..*t }.apply(old));
                let len = new.iter().map(|x| x * x).sum::<f32>().sqrt();
                if len > 1e-6 {
                    *d = new.map(|x| x / len);
                }
            }
        }
    }
    m.world = Transform::IDENTITY;
}

/// Mesh space to model space through each bone.
fn bone_transforms(worlds: &[Option<Transform>], skin: &SkinInstance, data: &SkinData) -> Option<Vec<Transform>> {
    if skin.bones.len() != data.bones.len() {
        return None;
    }
    let one = |(&node, bone): (&Ref, &crate::nif::blocks::BoneData)| {
        let t = (*worlds.get(usize::try_from(node).ok()?)?)?.then(&bone.transform);
        let ok = t.scale.is_finite() && t.translation.iter().chain(t.rotation.iter().flatten()).all(|x| x.is_finite());
        ok.then_some(t)
    };
    skin.bones.iter().zip(&data.bones).map(one).collect()
}

/// Bones and weights by vertex of the shared buffer.
fn weights(p: &SkinPartition, bones: usize, vertices: usize) -> Option<Vec<Vec<(usize, f32)>>> {
    let mut out = vec![Vec::new(); vertices];
    for p in &p.partitions {
        let per = usize::from(p.weights_per_vertex);
        for (i, &v) in p.vertex_map.iter().enumerate() {
            let slot = out.get_mut(usize::from(v))?;
            // A vertex on the border of partitions is in both, with the same weights.
            if !slot.is_empty() {
                continue;
            }
            for k in i * per..(i + 1) * per {
                let (w, b) = (*p.weights.get(k)?, *p.bone_indices.get(k)?);
                if w > 0.0 {
                    let bone = usize::from(*p.bones.get(usize::from(b))?);
                    slot.push((Some(bone).filter(|&b| b < bones)?, w));
                }
            }
        }
    }
    Some(out)
}

fn near(a: &Transform, b: &Transform) -> bool {
    let far = |x: &f32, y: &f32, e: f32| (x - y).abs() > e;
    !(far(&a.scale, &b.scale, 1e-3)
        || a.translation.iter().zip(&b.translation).any(|(x, y)| far(x, y, 0.01))
        || a.rotation.iter().flatten().zip(b.rotation.iter().flatten()).any(|(x, y)| far(x, y, 1e-3)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under() {
        let at = |n: &str, p: Option<usize>| (n.as_bytes().to_vec(), p, Transform::IDENTITY);
        let tree = Tree { nodes: vec![at("root", None), at("neck", Some(0)), at("head", Some(1)), at("hand", Some(0)), at("hair", Some(2))] };
        assert_eq!(tree.under(b"head"), [&b"head"[..], b"hair"]);
        assert_eq!(tree.under(b"root").len(), 5);
        assert!(tree.under(b"tail").is_empty());
    }
}
