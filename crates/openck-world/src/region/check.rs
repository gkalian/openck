//! Region checks: areas and cells' XCLR.

use std::collections::{HashMap, HashSet};

use openck_esp::{FormId, RecordFlags};
use openck_plugins::{GlobalId, PluginSet};
use crate::{CELL_SIZE, CellKind, World};

use crate::region::{Region, Result};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problem {
    /// The region (for an XCLR pointing to a non-region, the cell).
    pub form: GlobalId,
    pub kind: Kind,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Kind {
    /// An area of two points or fewer.
    FewPoints { area: usize },
    /// The boundary crosses itself.
    SelfCrossing { area: usize },
    /// There are areas, but no world, or it is not a WRLD.
    NoWorld,
    /// The cell is touched, but the region is not in its XCLR.
    MissingInCell(GlobalId),
    /// The region is in the XCLR of a cell it does not touch.
    ExtraInCell(GlobalId),
    /// The cell's XCLR refers to a form that does not exist, or not to a REGN.
    NotRegion(GlobalId),
}

/// Check the set's regions (or only the winners from plugin `only`).
///
/// Cell membership is checked on the winning versions of both the region and the cell.
pub fn check(world: &World, set: &PluginSet, only: Option<usize>) -> Result<Vec<Problem>> {
    let mut out = Vec::new();
    let mut members: HashMap<GlobalId, HashSet<GlobalId>> = HashMap::new();
    let mut cells: Vec<_> = world.cells.values().filter(|c| !c.deleted).collect();
    cells.sort_by_key(|c| c.id);
    for c in &cells {
        let Some(rec) = set.record(c.plugin, c.id) else {
            continue;
        };
        for f in rec.fields()?.iter().filter(|f| f.sig.0 == *b"XCLR") {
            for b in f.data.as_chunks::<4>().0 {
                let r = set.to_global(c.plugin, FormId(u32::from_le_bytes(*b)));
                if set.winner(r).is_none_or(|(_, r)| r.sig().0 != *b"REGN") {
                    if only.is_none_or(|o| o == c.plugin) {
                        out.push(Problem {
                            form: c.id,
                            kind: Kind::NotRegion(r),
                        });
                    }
                    continue;
                }
                members.entry(r).or_default().insert(c.id);
            }
        }
    }
    let mut ids: Vec<GlobalId> = set.forms().collect();
    ids.sort();
    for id in ids {
        let Some((p, rec)) = set.winner(id) else {
            continue;
        };
        if rec.sig().0 != *b"REGN"
            || rec.header.flags.has(RecordFlags::DELETED)
            || only.is_some_and(|o| o != p)
        {
            continue;
        }
        let r = Region::decode(&rec.fields()?);
        let mut add = |kind| out.push(Problem { form: id, kind });
        for (area, a) in r.areas.iter().enumerate() {
            if a.points().len() < 3 {
                add(Kind::FewPoints { area });
            } else if a.self_crossing() {
                add(Kind::SelfCrossing { area });
            }
        }
        let space = r.world.map(|w| set.to_global(p, FormId(w)));
        let none = HashSet::new();
        let listed = members.get(&id).unwrap_or(&none);
        let Some(space) = space.filter(|w| world.worlds.contains_key(w)) else {
            if !r.areas.is_empty() {
                add(Kind::NoWorld);
            }
            let mut extra: Vec<_> = listed
                .iter()
                // An interior region (without areas) is assigned to cells by hand.
                .filter(|c| !r.areas.is_empty() && world.cells[*c].kind != CellKind::Interior)
                .collect();
            extra.sort();
            for c in extra {
                add(Kind::ExtraInCell(*c));
            }
            continue;
        };
        let mut covered = HashSet::new();
        for a in &r.areas {
            let p = a.points();
            let range = |k: usize| {
                let lo = p.iter().map(|v| v[k]).fold(f32::MAX, f32::min);
                let hi = p.iter().map(|v| v[k]).fold(f32::MIN, f32::max);
                let cell = |v: f32| (v / CELL_SIZE).floor().clamp(-32768.0, 32767.0) as i32;
                (cell(lo) - 1)..=(cell(hi) + 1)
            };
            if p.len() < 3 {
                continue;
            }
            for x in range(0) {
                for y in range(1) {
                    if let Some(c) = world.cell_at(space, x, y)
                        && !covered.contains(&c)
                        && a.covers(x, y)
                    {
                        covered.insert(c);
                    }
                }
            }
        }
        let mut missing: Vec<_> = covered.difference(listed).copied().collect();
        missing.sort();
        for c in missing {
            add(Kind::MissingInCell(c));
        }
        let mut extra: Vec<_> = listed
            .difference(&covered)
            .copied()
            .filter(|c| matches!(world.cells[c].kind, CellKind::Exterior { .. }))
            .collect();
        extra.sort();
        for c in extra {
            add(Kind::ExtraInCell(c));
        }
    }
    Ok(out)
}
