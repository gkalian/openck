//! Landscape checks: LAND (flags, shared edges, texture layers), LTEX (texture set, material,
//! grass), GRAS (model, slopes). Plus where each LTEX is used.

use std::collections::{BTreeMap, HashMap};

use openck_esp::{FormId, Record, RecordFlags, Sig};
use openck_lang::pick;
use openck_plugins::{GlobalId, PluginSet};
use crate::{CellKind, World};

use crate::land::format::{Land, Layer, POINTS, QUAD_SIDE, SIDE, flags};

/// A found error. `record` is the global FormID of the record it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub record: GlobalId,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The subrecords exist but the DATA flag does not: `what` is VNML/VHGT, VCLR or layers.
    FlagMismatch {
        what: &'static str,
        flag: bool,
        present: bool,
    },
    /// A LAND subrecord of the wrong size (not parsed).
    BadSubrecord(Sig),
    /// Edges with the neighbouring cell differ in height: the neighbouring LAND, the number of points, the largest
    /// difference.
    Seam {
        other: GlobalId,
        points: usize,
        max: f32,
    },
    /// A layer references a form that does not exist.
    TextureMissing(GlobalId),
    /// A layer references something that is not an LTEX.
    TextureNotLtex(GlobalId, Sig),
    /// Quadrant greater than 3.
    BadQuadrant(u8),
    /// A VTXT position outside 17 × 17.
    BadPosition { quadrant: u8, position: u16 },
    /// Opacity outside [0, 1].
    BadOpacity {
        quadrant: u8,
        position: u16,
        opacity: f32,
    },
    /// An alpha layer number repeats within a quadrant.
    DuplicateLayer { quadrant: u8, layer: i16 },
    /// More than one base (BTXT) in a quadrant.
    DuplicateBase(u8),
    /// LAND not in an exterior cell.
    NotExterior,
    /// A cell has several LAND (not deleted).
    SecondLand(GlobalId),
    /// LTEX: a field references a form that does not exist or is of the wrong type.
    BadLink {
        field: Sig,
        target: GlobalId,
        found: Option<Sig>,
    },
    /// GRAS without a model.
    NoModel,
    /// GRAS: the model file is not in Data.
    ModelMissing(String),
    /// GRAS: the minimum slope is greater than the maximum.
    SlopeOrder { min: u8, max: u8 },
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A form reference from a field of plugin `p`: what is there.
fn target(set: &PluginSet, p: usize, id: u32) -> (GlobalId, Option<Sig>) {
    let g = set.to_global(p, FormId(id));
    (g, set.winner(g).map(|(_, r)| r.sig()))
}

/// Check a LAND (its fields, without edges).
pub fn check_land(set: &PluginSet, p: usize, rec: &Record, out: &mut Vec<Problem>) {
    let id = set.to_global(p, rec.form_id());
    let Ok(fields) = rec.fields() else { return };
    let land = Land::decode(&fields);
    let mut push = |kind| out.push(Problem { record: id, kind });
    for (_, f) in &land.rest {
        if [
            b"VNML", b"VHGT", b"VCLR", b"BTXT", b"ATXT", b"VTXT", b"DATA",
        ]
        .contains(&&f.sig.0)
        {
            push(Kind::BadSubrecord(f.sig));
        }
    }
    if let Some(fl) = land.flags {
        let hn = land.heights.is_some() && land.normals.is_some();
        for (what, bit, present) in [
            ("VNML/VHGT", flags::NORMALS_HEIGHTS, hn),
            ("VCLR", flags::COLORS, land.colors.is_some()),
            (pick("layers", "слои"), flags::LAYERS, !land.layers.is_empty()),
        ] {
            let flag = fl & bit != 0;
            // A flag without subrecords is common (the CK does not clear the layers flag: 405 LAND in vanilla and DLC);
            // only subrecords without the flag are an error.
            if present && !flag {
                push(Kind::FlagMismatch {
                    what,
                    flag,
                    present,
                });
            }
        }
    }
    let mut seen_alpha: HashMap<(u8, i16), usize> = HashMap::new();
    let mut seen_base: HashMap<u8, usize> = HashMap::new();
    for l in &land.layers {
        let h = l.header();
        if h.quadrant > 3 {
            push(Kind::BadQuadrant(h.quadrant));
        }
        if h.texture != 0 {
            match target(set, p, h.texture) {
                (g, None) => push(Kind::TextureMissing(g)),
                (g, Some(s)) if s.0 != *b"LTEX" => push(Kind::TextureNotLtex(g, s)),
                _ => {}
            }
        }
        match l {
            Layer::Base(_) => {
                let n = seen_base.entry(h.quadrant).or_default();
                *n += 1;
                if *n == 2 {
                    push(Kind::DuplicateBase(h.quadrant));
                }
            }
            Layer::Alpha(_, a) => {
                let n = seen_alpha.entry((h.quadrant, h.layer)).or_default();
                *n += 1;
                if *n == 2 {
                    push(Kind::DuplicateLayer {
                        quadrant: h.quadrant,
                        layer: h.layer,
                    });
                }
                for pt in a.iter().flatten() {
                    if pt.position as usize >= QUAD_SIDE * QUAD_SIDE {
                        push(Kind::BadPosition {
                            quadrant: h.quadrant,
                            position: pt.position,
                        });
                    }
                    if !(0.0..=1.0).contains(&pt.opacity) {
                        push(Kind::BadOpacity {
                            quadrant: h.quadrant,
                            position: pt.position,
                            opacity: pt.opacity,
                        });
                    }
                }
            }
        }
    }
}

/// LAND heights (the winner) by cell.
fn heights_of(set: &PluginSet, land: GlobalId) -> Option<Vec<f32>> {
    let (_, r) = set.winner(land)?;
    let f = r.fields().ok()?;
    let sig = Sig(*b"VHGT");
    let h = f.iter().find(|f| f.sig == sig)?;
    crate::land::format::Heights::decode(&h.data).map(|h| h.zs())
}

/// Check the whole landscape of the set (or only the winners from plugin `only`).
///
/// `model_exists` says whether the file is in Data (path from `meshes\`, lowercase); `None` means do not check.
pub fn check(
    world: &World,
    set: &PluginSet,
    only: Option<usize>,
    model_exists: Option<&dyn Fn(&str) -> bool>,
) -> Vec<Problem> {
    let mut out = Vec::new();
    let mine = |p: usize| only.is_none_or(|o| o == p);
    // LAND: fields and place.
    let mut per_cell: HashMap<GlobalId, Vec<GlobalId>> = HashMap::new();
    for part in world.lands.values() {
        if !mine(part.plugin) || part.deleted {
            continue;
        }
        let Some(rec) = set.record(part.plugin, part.id) else {
            continue;
        };
        check_land(set, part.plugin, rec, &mut out);
        per_cell.entry(part.cell).or_default().push(part.id);
        if !matches!(
            world.cells.get(&part.cell).map(|c| c.kind),
            Some(CellKind::Exterior { .. })
        ) {
            out.push(Problem {
                record: part.id,
                kind: Kind::NotExterior,
            });
        }
    }
    for v in per_cell.values_mut() {
        v.sort();
        for extra in &v[1..] {
            out.push(Problem {
                record: *extra,
                kind: Kind::SecondLand(v[0]),
            });
        }
    }
    // Edges: each pair of neighbours once (right and top).
    let mut cache: HashMap<GlobalId, Option<Vec<f32>>> = HashMap::new();
    let mut zs = |g: GlobalId| cache.entry(g).or_insert_with(|| heights_of(set, g)).clone();
    let mut cells: Vec<(GlobalId, i32, i32, GlobalId)> = world
        .cells
        .values()
        .filter_map(|c| match c.kind {
            CellKind::Exterior { world: w, x, y } => world.land_of(c.id).map(|l| (w, x, y, l)),
            _ => None,
        })
        .collect();
    cells.sort_by_key(|c| (c.0, c.1, c.2));
    for &(w, x, y, land) in &cells {
        let lp = world.lands[&land].plugin;
        for (dx, dy) in [(1, 0), (0, 1)] {
            let Some(other_cell) = world.cell_at(w, x + dx, y + dy) else {
                continue;
            };
            let Some(other) = world.land_of(other_cell) else {
                continue;
            };
            let op = world.lands[&other].plugin;
            if !mine(lp) && !mine(op) {
                continue;
            }
            let (Some(a), Some(b)) = (zs(land), zs(other)) else {
                continue;
            };
            let mut points = 0;
            let mut max = 0f32;
            for i in 0..SIDE {
                let (ia, ib) = if dx == 1 {
                    (i * SIDE + SIDE - 1, i * SIDE)
                } else {
                    ((SIDE - 1) * SIDE + i, i)
                };
                let d = (a[ia] - b[ib]).abs();
                if d > 0.0 {
                    points += 1;
                    max = max.max(d);
                }
            }
            if points > 0 {
                out.push(Problem {
                    record: land,
                    kind: Kind::Seam { other, points, max },
                });
            }
        }
    }
    debug_assert_eq!(POINTS, SIDE * SIDE);
    // LTEX and GRAS.
    for g in set.forms() {
        let Some((p, rec)) = set.winner(g) else {
            continue;
        };
        if !mine(p) || rec.header.flags.has(RecordFlags::DELETED) {
            continue;
        }
        let Ok(fields) = rec.fields() else { continue };
        match &rec.sig().0 {
            b"LTEX" => {
                for f in &fields {
                    let want: &[&[u8; 4]] = match &f.sig.0 {
                        b"TNAM" => &[b"TXST"],
                        b"MNAM" => &[b"MATT"],
                        b"GNAM" => &[b"GRAS"],
                        _ => continue,
                    };
                    let Some(id) = u32_at(&f.data, 0).filter(|v| *v != 0) else {
                        continue;
                    };
                    let (t, found) = target(set, p, id);
                    if !found.is_some_and(|s| want.contains(&&s.0)) {
                        out.push(Problem {
                            record: g,
                            kind: Kind::BadLink {
                                field: f.sig,
                                target: t,
                                found,
                            },
                        });
                    }
                }
            }
            b"GRAS" => {
                let model = fields
                    .iter()
                    .find(|f| f.sig.0 == *b"MODL")
                    .map(|f| {
                        String::from_utf8_lossy(f.data.strip_suffix(b"\0").unwrap_or(&f.data))
                            .to_lowercase()
                    })
                    .filter(|m| !m.is_empty());
                match (&model, model_exists) {
                    (None, _) => out.push(Problem {
                        record: g,
                        kind: Kind::NoModel,
                    }),
                    (Some(m), Some(exists)) if !exists(m) => out.push(Problem {
                        record: g,
                        kind: Kind::ModelMissing(m.clone()),
                    }),
                    _ => {}
                }
                if let Some(d) = fields.iter().find(|f| f.sig.0 == *b"DATA")
                    && d.data.len() >= 3
                    && d.data[1] > d.data[2]
                {
                    out.push(Problem {
                        record: g,
                        kind: Kind::SlopeOrder {
                            min: d.data[1],
                            max: d.data[2],
                        },
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// Where each LTEX is used: LAND (winners) that have it in their layers. The key `GlobalId(0)` is
/// the default texture (BTXT with zero).
pub fn texture_usage(world: &World, set: &PluginSet) -> BTreeMap<GlobalId, Vec<GlobalId>> {
    let mut out: BTreeMap<GlobalId, Vec<GlobalId>> = BTreeMap::new();
    for part in world.lands.values() {
        if part.deleted {
            continue;
        }
        let Some(rec) = set.record(part.plugin, part.id) else {
            continue;
        };
        let Ok(fields) = rec.fields() else { continue };
        let land = Land::decode(&fields);
        let mut seen = Vec::new();
        for l in &land.layers {
            let t = l.header().texture;
            let g = if t == 0 {
                GlobalId(0)
            } else {
                set.to_global(part.plugin, FormId(t))
            };
            if !seen.contains(&g) {
                seen.push(g);
                out.entry(g).or_default().push(part.id);
            }
        }
    }
    for v in out.values_mut() {
        v.sort();
    }
    out
}

/// LTEX grass (GNAM) by global FormID.
pub fn grasses_of(set: &PluginSet, ltex: GlobalId) -> Vec<GlobalId> {
    let Some((p, rec)) = set.winner(ltex) else {
        return vec![];
    };
    rec.fields()
        .map(|fs| {
            fs.iter()
                .filter(|f| f.sig.0 == *b"GNAM")
                .filter_map(|f| u32_at(&f.data, 0))
                .map(|id| set.to_global(p, FormId(id)))
                .collect()
        })
        .unwrap_or_default()
}
