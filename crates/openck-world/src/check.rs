//! World reference checks: enable parent, linked refs, a reference outside its cell.
//!
//! Deleted references (Deleted flag) are not checked, but as a target they count as an error.

use std::collections::HashSet;

use openck_plugins::{GlobalId, PluginSet};

use crate::{CellKind, World, grid_of};

/// What is wrong with a reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Enable parent: the form is not in the set.
    ParentMissing {
        reference: GlobalId,
        parent: GlobalId,
    },
    /// Enable parent: not a placed reference (a base, another form).
    ParentNotRef {
        reference: GlobalId,
        parent: GlobalId,
    },
    /// Enable parent is deleted.
    ParentDeleted {
        reference: GlobalId,
        parent: GlobalId,
    },
    /// The enable parent chain is a cycle: the cycle's references in order.
    ParentCycle { refs: Vec<GlobalId> },
    /// Linked ref: the form does not exist.
    LinkMissing {
        reference: GlobalId,
        target: GlobalId,
    },
    /// Linked ref: not a placed reference.
    LinkNotRef {
        reference: GlobalId,
        target: GlobalId,
    },
    /// Linked ref is deleted.
    LinkDeleted {
        reference: GlobalId,
        target: GlobalId,
    },
    /// A temporary exterior reference is not in the cell of its coordinates.
    OutOfCell {
        reference: GlobalId,
        cell: (i32, i32),
        position: (i32, i32),
    },
}

impl Problem {
    pub fn reference(&self) -> GlobalId {
        match self {
            Problem::ParentMissing { reference, .. }
            | Problem::ParentNotRef { reference, .. }
            | Problem::ParentDeleted { reference, .. }
            | Problem::LinkMissing { reference, .. }
            | Problem::LinkNotRef { reference, .. }
            | Problem::LinkDeleted { reference, .. }
            | Problem::OutOfCell { reference, .. } => *reference,
            Problem::ParentCycle { refs } => refs[0],
        }
    }
}

/// The player (`PlayerRef`, Skyrim.esm 0x14) is a reference without a cell, a legitimate reference target.
const PLAYER_REF: GlobalId = GlobalId(0x14);

/// Check references. `only` limits the check to references of these plugins (empty means all).
pub fn check(world: &World, set: &PluginSet, only: &[usize]) -> Vec<Problem> {
    let mut out = Vec::new();
    let exists = |g: GlobalId| !set.chain(g).is_empty();
    let mut ids: Vec<GlobalId> = world
        .refs
        .values()
        .filter(|r| !r.deleted && (only.is_empty() || only.contains(&r.plugin)))
        .map(|r| r.id)
        .collect();
    ids.sort();
    for &id in &ids {
        let r = &world.refs[&id];
        let target = |t: GlobalId| -> Option<u8> {
            if t == PLAYER_REF {
                return None;
            }
            match world.refs.get(&t) {
                Some(x) if x.deleted => Some(2),
                Some(_) => None,
                None if exists(t) => Some(1),
                None => Some(0),
            }
        };
        if let Some(ep) = r.enable_parent {
            match target(ep.parent) {
                Some(0) => out.push(Problem::ParentMissing {
                    reference: id,
                    parent: ep.parent,
                }),
                Some(1) => out.push(Problem::ParentNotRef {
                    reference: id,
                    parent: ep.parent,
                }),
                Some(_) => out.push(Problem::ParentDeleted {
                    reference: id,
                    parent: ep.parent,
                }),
                None => {}
            }
        }
        for l in &r.linked {
            match target(l.target) {
                Some(0) => out.push(Problem::LinkMissing {
                    reference: id,
                    target: l.target,
                }),
                Some(1) => out.push(Problem::LinkNotRef {
                    reference: id,
                    target: l.target,
                }),
                Some(_) => out.push(Problem::LinkDeleted {
                    reference: id,
                    target: l.target,
                }),
                None => {}
            }
        }
        if !r.persistent
            && let Some(CellKind::Exterior { x, y, .. }) = world.cells.get(&r.cell).map(|c| c.kind)
        {
            let pos = grid_of(r.transform.pos[0], r.transform.pos[1]);
            if pos != (x, y) {
                out.push(Problem::OutOfCell {
                    reference: id,
                    cell: (x, y),
                    position: pos,
                });
            }
        }
    }
    // Enable parent cycles: follow the chain from each reference, remembering what was visited.
    let mut done: HashSet<GlobalId> = HashSet::new();
    for &id in &ids {
        let mut path = Vec::new();
        let mut cur = Some(id);
        while let Some(c) = cur {
            if done.contains(&c) {
                break;
            }
            if let Some(i) = path.iter().position(|x| *x == c) {
                let mut cyc: Vec<GlobalId> = path[i..].to_vec();
                // The cycle starts at the smaller FormID, so that a cycle is reported once.
                let m = cyc.iter().enumerate().min_by_key(|(_, g)| **g).unwrap().0;
                cyc.rotate_left(m);
                out.push(Problem::ParentCycle { refs: cyc });
                break;
            }
            path.push(c);
            cur = world
                .refs
                .get(&c)
                .and_then(|r| r.enable_parent)
                .map(|e| e.parent);
        }
        done.extend(path);
    }
    out
}
