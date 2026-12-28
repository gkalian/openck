//! Objects the editor needs.

use crate::hkx::anim::{Animation, Transform};
use crate::hkx::{Hkx, Result, View};

/// A skeleton (`hkaSkeleton`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skeleton {
    pub name: String,
    pub bones: Vec<String>,
    /// The bone's parent, −1 means none.
    pub parents: Vec<i16>,
    /// The reference pose, relative to the parent.
    pub pose: Vec<Transform>,
    pub float_slots: Vec<String>,
}

impl Skeleton {
    /// Poses relative to the root: parent first, then children (the bone order in the file guarantees this; a broken
    /// parent
    /// is treated as a root).
    pub fn world(&self, local: &[Transform]) -> Vec<Transform> {
        let mut out: Vec<Transform> = Vec::with_capacity(local.len());
        for (i, t) in local.iter().enumerate() {
            let p = self.parents.get(i).copied().unwrap_or(-1);
            let up = usize::try_from(p).ok().and_then(|p| out.get(p)).copied();
            out.push(up.map_or(*t, |u| u.mul(t)));
        }
        out
    }
}

/// Binding an animation to bones (`hkaAnimationBinding`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Binding {
    pub skeleton: String,
    /// Track → bone; empty means in order.
    pub bones: Vec<i16>,
    pub float_slots: Vec<i16>,
    /// 0 is regular, 1 is additive.
    pub blend: u32,
}

/// Behavior graph strings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Behavior {
    /// Animation events the graph understands: `SendAnimationEvent` and IDLE records send them.
    pub events: Vec<String>,
    pub attributes: Vec<String>,
    pub variables: Vec<String>,
}

/// A character: which files it needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Character {
    pub name: String,
    pub skeleton: String,
    pub behavior: String,
    pub animations: Vec<String>,
    pub skins: Vec<String>,
}

fn transform(v: View) -> Result<Transform> {
    let f = |k: usize| v.f32(4 * k);
    Ok(Transform { pos: [f(0)?, f(1)?, f(2)?], rot: [f(4)?, f(5)?, f(6)?, f(7)?], scale: [f(8)?, f(9)?, f(10)?] })
}

fn shorts(v: View, off: usize) -> Result<Vec<i16>> {
    let (p, n) = v.array(off, 2)?;
    (0..n).map(|i| p.i16(2 * i)).collect()
}

pub fn skeletons(h: &Hkx) -> Result<Vec<Skeleton>> {
    let one = |v: View| -> Result<Skeleton> {
        let (b, n) = v.array(40, 16)?;
        let (p, m) = v.array(56, 48)?;
        Ok(Skeleton {
            name: v.text(16)?,
            parents: shorts(v, 24)?,
            bones: (0..n).map(|i| b.text(16 * i)).collect::<Result<_>>()?,
            pose: (0..m).map(|i| transform(p.step(48 * i))).collect::<Result<_>>()?,
            float_slots: v.texts(88)?,
        })
    };
    h.of_class("hkaSkeleton").into_iter().map(one).collect()
}

pub fn bindings(h: &Hkx) -> Result<Vec<Binding>> {
    let one = |v: View| -> Result<Binding> { Ok(Binding { skeleton: v.text(16)?, bones: shorts(v, 32)?, float_slots: shorts(v, 48)?, blend: v.bytes(64, 1)?[0].into() }) };
    h.of_class("hkaAnimationBinding").into_iter().map(one).collect()
}

pub fn animations(h: &Hkx) -> Result<Vec<Animation>> {
    h.of_class("hkaSplineCompressedAnimation").into_iter().map(Animation::read).collect()
}

pub fn behaviors(h: &Hkx) -> Result<Vec<Behavior>> {
    let one = |v: View| -> Result<Behavior> { Ok(Behavior { events: v.texts(16)?, attributes: v.texts(32)?, variables: v.texts(48)? }) };
    h.of_class("hkbBehaviorGraphStringData").into_iter().map(one).collect()
}

/// The files of characters a project names (`Characters\DefaultMale.hkx`), from the folder of the project.
pub fn projects(h: &Hkx) -> Result<Vec<String>> {
    Ok(h.of_class("hkbProjectStringData").into_iter().map(|v| v.texts(48)).collect::<Result<Vec<_>>>()?.concat())
}

pub fn characters(h: &Hkx) -> Result<Vec<Character>> {
    let one = |v: View| -> Result<Character> {
        // deformableSkinNames, rigidSkinNames, animationNames, animationFilenames, characterPropertyNames,
        // retargetingSkeletonMapperFilenames, lodNames, mirroredSyncPointSubstringsA/B, name, rig, ragdoll, behavior.
        Ok(Character { skins: v.texts(16)?, animations: v.texts(48)?, name: v.text(160)?, skeleton: v.text(168)?, behavior: v.text(184)? })
    };
    h.of_class("hkbCharacterStringData").into_iter().map(one).collect()
}
