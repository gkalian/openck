//! OBND (Object Bounds) from the model, as the CK computes it.
//!
//! The rule was derived from Skyrim.esm (test `tests/bounds.rs`, docs/formats/world.md#obnd): the bounds of all
//! vertices of all meshes of the model in its coordinate system (hidden meshes too), each coordinate
//! truncated (towards zero); for skinned meshes, the NiSkinPartition vertices in the bind
//! pose. The CK moves a point into the model as `(R·p + t)·s` (`ck_apply`). Matches 99 % of a recent mod's OBND
//! (Dwarfsphere, without FURN) and 94 % of Skyrim.esm STAT: the CK does not recompute set OBND, so many vanilla values
//! are older than their models. Where it does not match: FURN (entry points come from animation data ⚠). A model
//! without vertices goes by the CK code: collision, then particles, then zeros (`obnd_of`); a model the CK cannot read
//! is replaced with [`ERROR_MODEL`]; a form without a model of its own (IDLM, SOUN, TXST, LIGH) uses its editor marker
//! ([`marker_model`]).

use openck_mesh::nif::Nif;
use openck_mesh::nif::scene::Scene;

/// Scene vertex bounds `(min, max)`; `None` if there are no vertices.
pub fn scene_bounds(scene: &Scene) -> Option<([f32; 3], [f32; 3])> {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for m in &scene.meshes {
        // As the CK does: for a shape, its min and max; only these two points are transformed into the world.
        let (mut a, mut b) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in &m.shape.vertices.positions {
            for i in 0..3 {
                a[i] = a[i].min(v[i]);
                b[i] = b[i].max(v[i]);
            }
        }
        if a[0] > b[0] {
            continue;
        }
        for c in [ck_apply(&m.world, a), ck_apply(&m.world, b)] {
            for i in 0..3 {
                lo[i] = lo[i].min(c[i]);
                hi[i] = hi[i].max(c[i]);
            }
        }
    }
    (lo[0] <= hi[0]).then_some((lo, hi))
}

/// A point into the model's space as the CK does it for bounds: the scale applies to the translation too,
/// `(R·p + t)·s`, not `R·p·s + t`. From data (2026-12-08) ⚠: a recent mod (Dwarfsphere) goes from 91 % to 98 %, e.g.
/// potions whose meshes have their own scale; applying it level by level instead of to the product is worse.
fn ck_apply(t: &openck_mesh::nif::blocks::Transform, p: [f32; 3]) -> [f32; 3] {
    let r = &t.rotation;
    std::array::from_fn(|i| t.scale * (r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2] + t.translation[i]))
}

/// The model the CK loads instead of one it cannot read (from the CK code, 2026-12-08: the model loader, `bsmodeldb.cpp`,
/// falls back to it when the file gives no objects); a form with a missing model gets this model's OBND,
/// (−117, −28, −117)…(117, 28, 117) in Skyrim SE. Callers that read models substitute it.
pub const ERROR_MODEL: &str = r"meshes\marker_error.nif";

/// The editor marker model the CK draws, and takes OBND from, for a form without a model of its own (from the CK code,
/// 2026-12-08): IDLM `marker_idle.nif`, SOUN `marker_sound.nif`, TXST `marker_decal.nif`; LIGH by its DATA flags —
/// 0x400 `marker_spotlight.nif`, else 0x800 `marker_halfomni.nif`, else 0x1000 `marker_lightshadow.nif`, else
/// `marker_light.nif`. `light_flags` matters only for LIGH. `None` for other types.
pub fn marker_model(sig: &[u8; 4], light_flags: u32) -> Option<&'static str> {
    Some(match sig {
        b"IDLM" => r"meshes\marker_idle.nif",
        b"SOUN" => r"meshes\marker_sound.nif",
        b"TXST" => r"meshes\marker_decal.nif",
        b"LIGH" if light_flags & 0x400 != 0 => r"meshes\marker_spotlight.nif",
        b"LIGH" if light_flags & 0x800 != 0 => r"meshes\marker_halfomni.nif",
        b"LIGH" if light_flags & 0x1000 != 0 => r"meshes\marker_lightshadow.nif",
        b"LIGH" => r"meshes\marker_light.nif",
        _ => return None,
    })
}

/// Whether the CK recomputes a form's OBND: only unset (x1 = −32768) and all-zero ones. It does not touch set ones,
/// degenerate ones (min = max, not zero) included, unless `bCheckOutOnBoundFix` is enabled (from the CK code, ADR-0014,
/// 2026-12-08).
pub fn ck_recomputes(obnd: &[i16; 6]) -> bool {
    obnd[0] == i16::MIN || obnd.iter().all(|v| *v == 0)
}

/// What the CK gets for a model with nothing but particle systems: the widest bounds, x1 = −32768 being the "unset"
/// mark, so the next pass recomputes them again (Skyrim.esm: `fxcobwebexplosion02.nif`, `fxpinedroppingsfollow.nif`).
pub const PARTICLES_ONLY: [i16; 6] = [i16::MIN, i16::MIN, i16::MIN, i16::MAX, i16::MAX, i16::MAX];

/// OBND `[x1, y1, z1, x2, y2, z2]` from bounds; `None` past −32768…32767: the CK then reports "exceeds 32000 unit limits"
/// and keeps the old OBND.
pub fn obnd_from(lo: [f32; 3], hi: [f32; 3]) -> Option<[i16; 6]> {
    let ok = |v: f32| (i16::MIN as f32..=i16::MAX as f32).contains(&v);
    if !lo.iter().chain(&hi).all(|v| ok(*v)) {
        return None;
    }
    let t = |v: f32| v.trunc() as i16;
    Some([t(lo[0]), t(lo[1]), t(lo[2]), t(hi[0]), t(hi[1]), t(hi[2])])
}

/// The `BBX` block (BSBound: centre and half-extents): if present, the CK takes the bounds from it.
pub fn bsbound(nif: &Nif) -> Option<([f32; 3], [f32; 3])> {
    let b = nif.blocks.iter().find(|b| b.type_name == "BSBound" && b.data.len() >= 28 && {
        let i = i32::from_le_bytes(b.data[..4].try_into().unwrap());
        nif.string(i) == Some(&b"BBX"[..])
    })?;
    let f = |k: usize| f32::from_le_bytes(b.data[4 + 4 * k..8 + 4 * k].try_into().unwrap());
    let (c, d) = ([f(0), f(1), f(2)], [f(3), f(4), f(5)]);
    let ok = c.iter().chain(&d).all(|v| v.is_finite());
    ok.then(|| ([c[0] - d[0], c[1] - d[1], c[2] - d[2]], [c[0] + d[0], c[1] + d[1], c[2] + d[2]]))
}

/// The model's OBND by the CK rule (from the CK code, 2026-12-08):
///
/// 1. the `BBX` block, if any;
/// 2. the vertices of the shapes (`scene_bounds`). The walk starts at the root with the identity transform: the root
///    block's own transform is not applied (`scene_from_root`; Skyrim.esm: STAT 87 % → 92 %, the swinging inn signs
///    with a root turned by 180° among them);
/// 3. none: a second pass over collision. ⚠ The CK takes each shape's Havok AABB and moves only the node transform onto
///    it, without the Havok → game scale; here the bounds of the collision triangles in Havok units (the convex radius
///    is not added). Skyrim.esm has no such model to check against;
/// 4. none either, but particle systems: `PARTICLES_ONLY`;
/// 5. nothing at all: zeros.
///
/// `None` if the model cannot be read or the bounds are past the 16-bit limits (the CK keeps the old OBND then).
pub fn obnd_of(nif: &Nif) -> Option<[i16; 6]> {
    obnd_filtered(nif, |_| true)
}

/// OBND of a weapon model: without the scabbard (the `Scb` mesh). ⚠ From the data, not the CK code: Dawnguard WEAP match
/// 73 of 74 (63 with the scabbard), Skyrim.esm 1 469 of 2 414 (986); most of the rest there are old OBND that do not fit
/// the current model (the same values on all records of a model).
pub fn obnd_weapon(nif: &Nif) -> Option<[i16; 6]> {
    obnd_filtered(nif, |m| !m.name.eq_ignore_ascii_case("scb"))
}

/// OBND of an ammunition model: without the quiver (the `ArrowQuiver` node and everything under it), only the single
/// arrow. ⚠ From the data: Skyrim.esm AMMO 6 → 15 of 22, Dawnguard 2 → 9 of 22 (the rest of its bolts carry several
/// OBND per model); `ArrowQuiver` is one of the CK's fixed node names (from the CK code, 2026-12-08).
pub fn obnd_ammo(nif: &Nif) -> Option<[i16; 6]> {
    let skip = subtree(nif, "ArrowQuiver");
    obnd_filtered(nif, |m| !skip.contains(&m.block))
}

/// Block indices of the nodes named `name` (case-insensitive) and everything under them.
fn subtree(nif: &Nif, name: &str) -> std::collections::HashSet<usize> {
    use openck_mesh::nif::blocks::{Parsed, parse_block};
    let node = |i: usize| match nif.blocks.get(i).map(|b| parse_block(b, nif.header.bs_version)) {
        Some(Ok(Some(Parsed::Node(n)))) => Some(n),
        _ => None,
    };
    let mut out = std::collections::HashSet::new();
    let mut stack: Vec<usize> = (0..nif.blocks.len())
        .filter(|&i| {
            node(i).is_some_and(|n| nif.string(n.av.net.name).is_some_and(|s| s.eq_ignore_ascii_case(name.as_bytes())))
        })
        .collect();
    while let Some(i) = stack.pop() {
        if !out.insert(i) {
            continue;
        }
        if let Some(n) = node(i) {
            stack.extend(n.children.iter().filter_map(|&c| usize::try_from(c).ok()));
        }
    }
    out
}

fn obnd_filtered(nif: &Nif, keep: impl Fn(&openck_mesh::nif::scene::Mesh) -> bool) -> Option<[i16; 6]> {
    if let Some((lo, hi)) = bsbound(nif) {
        return obnd_from(lo, hi);
    }
    let mut sc = openck_mesh::nif::scene::scene_from_root(nif).ok()?;
    sc.meshes.retain(|m| keep(m));
    if let Some((lo, hi)) = scene_bounds(&sc) {
        return obnd_from(lo, hi);
    }
    if let Some((lo, hi)) = openck_mesh::nif::collision::collision_for_bounds(nif).ok().and_then(|c| c.bounds()) {
        return obnd_from(lo, hi);
    }
    if sc.skipped.iter().any(|(_, t)| t.contains("Particle")) {
        return Some(PARTICLES_ONLY);
    }
    Some([0; 6])
}

/// OBND subrecord bytes.
pub fn obnd_bytes(b: &[i16; 6]) -> [u8; 12] {
    let mut out = [0u8; 12];
    for (i, v) in b.iter().enumerate() {
        out[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// Bounds of the three furniture marker models (`Furniture\FurnitureMarkerSit.nif`, `…Lay.nif`, `…Lean.nif`; Skyrim.esm
/// STAT 0x64–0x66), vertex bounds in model space.
#[derive(Clone, Copy, Debug)]
pub struct FurnitureMarkers {
    pub sit: ([f32; 3], [f32; 3]),
    pub lay: ([f32; 3], [f32; 3]),
    pub lean: ([f32; 3], [f32; 3]),
}

/// A furniture model's markers (`BSFurnitureMarkerNode`): position, heading (radians), animation type (1 sit, 2 lay,
/// 4 lean), entry points (bits: 0 front, 1 behind, 2 right, 3 left, 4 up).
pub fn furniture_markers(nif: &Nif) -> Vec<([f32; 3], f32, u16, u16)> {
    let mut out = Vec::new();
    for b in nif.blocks.iter().filter(|b| b.type_name == "BSFurnitureMarkerNode") {
        let d = &b.data;
        let Some(n) = d.get(4..8).map(|c| u32::from_le_bytes(c.try_into().unwrap()) as usize) else { continue };
        for k in 0..n {
            let Some(m) = d.get(8 + k * 20..8 + k * 20 + 20) else { break };
            let f = |j: usize| f32::from_le_bytes(m[4 * j..4 * j + 4].try_into().unwrap());
            out.push(([f(0), f(1), f(2)], f(3), u16::from_le_bytes([m[16], m[17]]), u16::from_le_bytes([m[18], m[19]])));
        }
    }
    out
}

/// OBND of a FURN model: the model's bounds plus the marker model of every marker, turned by its heading and moved to
/// its position (all eight corners). ⚠ Partial: Skyrim.esm matches 98 of 354 (the model alone: 15). The rest depends
/// on the FURN record: the CK also adds every entry point, and takes their positions from animation data (from the CK
/// code, 2026-12-08), which we do not read.
pub fn obnd_furniture(nif: &Nif, marks: &FurnitureMarkers) -> Option<[i16; 6]> {
    let sc = openck_mesh::nif::scene::scene_from_root(nif).ok()?;
    let (mut lo, mut hi) = scene_bounds(&sc).unwrap_or(([f32::MAX; 3], [f32::MIN; 3]));
    let found = lo[0] <= hi[0];
    let list = furniture_markers(nif);
    if !found && list.is_empty() {
        return obnd_of(nif);
    }
    for (p, heading, kind, _) in list {
        let (a, b) = match kind {
            2 => marks.lay,
            4 => marks.lean,
            _ => marks.sit,
        };
        let (s, c) = heading.sin_cos();
        for k in 0..8 {
            let q = [
                if k & 1 == 0 { a[0] } else { b[0] },
                if k & 2 == 0 { a[1] } else { b[1] },
                if k & 4 == 0 { a[2] } else { b[2] },
            ];
            let v = [c * q[0] - s * q[1] + p[0], s * q[0] + c * q[1] + p[1], q[2] + p[2]];
            for i in 0..3 {
                lo[i] = lo[i].min(v[i]);
                hi[i] = hi[i].max(v[i]);
            }
        }
    }
    obnd_from(lo, hi)
}
