//! Checks of the set's navmeshes.
//!
//! Two passes: first each NAVM is parsed and checked on its own, leaving a summary
//! (triangle count, edge links); then transitions between navmeshes are checked from the summaries. This way the
//! geometry of all 16 thousand navmeshes is not held in memory at once.

use std::collections::HashMap;

use openck_esp::{FormId, RecordFlags, Sig};
use openck_plugins::{GlobalId, PluginSet};
use crate::{CELL_SIZE, CellKind, World};

use crate::navmesh::nvnm::{Geometry, Parent};

/// An error found in navmesh `navmesh`.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub navmesh: GlobalId,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// NVNM does not parse.
    Unreadable(String),
    /// No NVNM.
    NoGeometry,
    /// The cell in NVNM is not the one the record lies in.
    WrongParent { stored: Parent },
    /// A triangle vertex outside the vertex list.
    BadVertex { triangle: usize },
    /// An edge refers to a triangle outside the navmesh.
    BadEdge { triangle: usize, edge: usize },
    /// The neighbouring triangle does not refer back.
    OneWayEdge { triangle: usize, edge: usize },
    /// A transition edge refers to an edge link outside the list.
    BadLinkIndex { triangle: usize, edge: usize },
    /// An edge link leads to a form that does not exist, or is not a NAVM, or to a deleted navmesh.
    LinkTarget {
        link: usize,
        target: GlobalId,
        found: Option<Sig>,
        deleted: bool,
    },
    /// An edge link leads to a triangle outside that navmesh.
    LinkTriangle {
        link: usize,
        target: GlobalId,
        triangle: i16,
    },
    /// A transition leads to a navmesh not in a neighbouring cell (or in another world).
    FarLink { link: usize, target: GlobalId },
    /// The navmesh a portal transition leads to has no transition back.
    OneWayLink { link: usize, target: GlobalId },
    /// Door: a triangle outside the navmesh.
    DoorTriangle { door: usize },
    /// Door: there is no reference, or it is not a reference.
    DoorRef {
        door: usize,
        target: GlobalId,
        found: Option<Sig>,
    },
    /// Vertices outside their exterior cell (by more than `tolerance`): how many and by how much.
    OutOfCell { vertices: usize, max: f32 },
    /// A cover triangle outside the navmesh.
    BadCover { index: usize },
    /// The search grid refers to a triangle outside the navmesh.
    BadGrid { cell: usize },
}

/// How far a vertex may extend past the cell (the CK puts vertices on the edge and slightly past it).
pub const CELL_TOLERANCE: f32 = 64.0;

struct Summary {
    triangles: usize,
    /// (edge link, index in the list): portals only (type 0).
    links: Vec<(usize, crate::navmesh::nvnm::EdgeLink)>,
    /// Navmeshes that transitions lead to.
    targets: Vec<u32>,
    cell: Option<(GlobalId, i32, i32)>,
    plugin: usize,
}

/// Checks of one navmesh (without transitions into other navmeshes).
pub fn check_geometry(g: &Geometry, out: &mut Vec<Kind>) {
    let nv = g.vertices.len();
    let nt = g.triangles.len();
    for (i, t) in g.triangles.iter().enumerate() {
        if t.vertices.iter().any(|v| *v as usize >= nv) {
            out.push(Kind::BadVertex { triangle: i });
        }
        for e in 0..3 {
            let to = t.edges[e];
            if t.is_link(e) {
                if to < 0 || to as usize >= g.edge_links.len() {
                    out.push(Kind::BadLinkIndex {
                        triangle: i,
                        edge: e,
                    });
                }
                continue;
            }
            if to == -1 {
                continue;
            }
            if to < 0 || to as usize >= nt {
                out.push(Kind::BadEdge {
                    triangle: i,
                    edge: e,
                });
                continue;
            }
            let other = &g.triangles[to as usize];
            let back = (0..3).any(|k| !other.is_link(k) && other.edges[k] as usize == i);
            if !back {
                out.push(Kind::OneWayEdge {
                    triangle: i,
                    edge: e,
                });
            }
        }
    }
    for (i, d) in g.doors.iter().enumerate() {
        if d.triangle < 0 || d.triangle as usize >= nt {
            out.push(Kind::DoorTriangle { door: i });
        }
    }
    for (i, t) in g.cover_triangles.iter().enumerate() {
        if *t as usize >= nt {
            out.push(Kind::BadCover { index: i });
        }
    }
    if let Some(grid) = &g.grid {
        for (i, c) in grid.cells.iter().enumerate() {
            if c.iter().any(|t| *t as usize >= nt) {
                out.push(Kind::BadGrid { cell: i });
            }
        }
    }
}

/// Check the set's navmeshes (or only the winners from plugin `only`).
pub fn check(world: &World, set: &PluginSet, only: Option<usize>) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut sums: HashMap<GlobalId, Summary> = HashMap::new();
    let mut ids: Vec<GlobalId> = world.navmeshes.keys().copied().collect();
    ids.sort();
    for id in ids {
        let part = world.navmeshes[&id];
        if part.deleted {
            continue;
        }
        let Some(rec) = set.record(part.plugin, id) else {
            continue;
        };
        let p = part.plugin;
        let mut kinds = Vec::new();
        let g = match crate::navmesh::geometry_of(rec) {
            Ok(Some(g)) => g,
            Ok(None) => {
                if only.is_none_or(|o| o == p) {
                    out.push(Problem {
                        navmesh: id,
                        kind: Kind::NoGeometry,
                    });
                }
                continue;
            }
            Err(e) => {
                if only.is_none_or(|o| o == p) {
                    out.push(Problem {
                        navmesh: id,
                        kind: Kind::Unreadable(e.to_string()),
                    });
                }
                continue;
            }
        };
        let cell = world.cells.get(&part.cell).map(|c| c.kind);
        let ext = match cell {
            Some(CellKind::Exterior { world: w, x, y }) => Some((w, x, y)),
            _ => None,
        };
        if only.is_none_or(|o| o == p) {
            check_geometry(&g, &mut kinds);
            // The cell in NVNM.
            let ok = match (g.parent, cell) {
                (Parent::Cell(c), Some(CellKind::Interior)) => {
                    set.to_global(p, FormId(c)) == part.cell
                }
                (
                    Parent::Grid { world: w, x, y },
                    Some(CellKind::Exterior {
                        world: cw,
                        x: cx,
                        y: cy,
                    }),
                ) => set.to_global(p, FormId(w)) == cw && x as i32 == cx && y as i32 == cy,
                (_, None | Some(CellKind::Persistent { .. })) => true,
                _ => false,
            };
            if !ok {
                kinds.push(Kind::WrongParent { stored: g.parent });
            }
            // Vertices in the cell.
            if let Some((_, x, y)) = ext {
                let (x0, y0) = (x as f32 * CELL_SIZE, y as f32 * CELL_SIZE);
                let mut n = 0;
                let mut max = 0f32;
                for v in &g.vertices {
                    let d = [
                        x0 - v[0],
                        v[0] - x0 - CELL_SIZE,
                        y0 - v[1],
                        v[1] - y0 - CELL_SIZE,
                    ]
                    .into_iter()
                    .fold(0f32, f32::max);
                    if d > CELL_TOLERANCE {
                        n += 1;
                        max = max.max(d);
                    }
                }
                if n > 0 {
                    kinds.push(Kind::OutOfCell { vertices: n, max });
                }
            }
            // Doors.
            for (i, d) in g.doors.iter().enumerate() {
                let t = set.to_global(p, FormId(d.door));
                let found = set.winner(t).map(|(_, r)| r.sig());
                if found.is_none_or(|s| s.0 != *b"REFR") {
                    kinds.push(Kind::DoorRef {
                        door: i,
                        target: t,
                        found,
                    });
                }
            }
            out.extend(kinds.into_iter().map(|kind| Problem { navmesh: id, kind }));
        }
        let mut targets: Vec<u32> = g.edge_links.iter().map(|l| l.navmesh).collect();
        targets.sort();
        targets.dedup();
        sums.insert(
            id,
            Summary {
                triangles: g.triangles.len(),
                links: g.edge_links.iter().copied().enumerate().collect(),
                targets,
                cell: ext,
                plugin: p,
            },
        );
    }
    // Transitions.
    let mut keys: Vec<GlobalId> = sums.keys().copied().collect();
    keys.sort();
    for id in keys {
        let s = &sums[&id];
        if only.is_some_and(|o| o != s.plugin) {
            continue;
        }
        for (i, l) in &s.links {
            let t = set.to_global(s.plugin, FormId(l.navmesh));
            let Some(ts) = sums.get(&t) else {
                let found = set.winner(t).map(|(_, r)| r.sig());
                let deleted = set
                    .winner(t)
                    .is_some_and(|(_, r)| r.header.flags.has(RecordFlags::DELETED));
                out.push(Problem {
                    navmesh: id,
                    kind: Kind::LinkTarget {
                        link: *i,
                        target: t,
                        found,
                        deleted,
                    },
                });
                continue;
            };
            if l.triangle < 0 || l.triangle as usize >= ts.triangles {
                out.push(Problem {
                    navmesh: id,
                    kind: Kind::LinkTriangle {
                        link: *i,
                        target: t,
                        triangle: l.triangle,
                    },
                });
            }
            if let (Some((w, x, y)), Some((tw, tx, ty))) = (s.cell, ts.cell)
                && (w != tw || (x - tx).abs() > 1 || (y - ty).abs() > 1)
            {
                out.push(Problem {
                    navmesh: id,
                    kind: Kind::FarLink {
                        link: *i,
                        target: t,
                    },
                });
            }
            if l.kind == 0 {
                let back = ts
                    .targets
                    .iter()
                    .any(|b| set.to_global(ts.plugin, FormId(*b)) == id);
                if !back {
                    out.push(Problem {
                        navmesh: id,
                        kind: Kind::OneWayLink {
                            link: *i,
                            target: t,
                        },
                    });
                }
            }
        }
    }
    out
}
