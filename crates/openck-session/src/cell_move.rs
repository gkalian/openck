//! Adjust Exterior Cells: what stands in a rectangle of cells goes to another place of the same world
//! (docs/ck/main-window.md#сдвиг-ячеек).

use openck_lang::{pick, tr};
use openck_plugins::GlobalId;
use openck_world::land::terrain::State;
use openck_world::{CellKind, Transform};

use crate::{Result, Session, other};

const CELL: f32 = 4096.0;

/// A rectangle of cells and what is done with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellMove {
    pub world: GlobalId,
    /// The north-western and the south-eastern cell.
    pub from: [(i32, i32); 2],
    /// Where the north-western cell goes.
    pub to: (i32, i32),
    pub up: f32,
    pub refs: bool,
    pub land: bool,
}

impl CellMove {
    fn cells(&self) -> impl Iterator<Item = (i32, i32)> + use<> {
        let [(west, north), (east, south)] = self.from;
        (west..=east).flat_map(move |x| (south..=north).map(move |y| (x, y)))
    }

    fn has(&self, pos: [f32; 3]) -> bool {
        let [(west, north), (east, south)] = self.from;
        let [x, y] = [0, 1].map(|i| (pos[i] / CELL).floor() as i32);
        (west..=east).contains(&x) && (south..=north).contains(&y)
    }
}

impl Session {
    fn refs_of_cells(&self, m: &CellMove) -> Vec<(GlobalId, Transform)> {
        let Some(w) = self.world() else { return Vec::new() };
        let inside = |r: &&openck_world::RefInfo| {
            let kind = w.cells.get(&r.cell).map(|c| c.kind);
            matches!(kind, Some(CellKind::Exterior { world, .. } | CellKind::Persistent { world }) if world == m.world)
        };
        let live = w.refs.values().filter(|r| !r.deleted && m.has(r.transform.pos)).filter(inside);
        let mut out: Vec<_> = live.filter(|r| self.base_version(r.id).is_some()).map(|r| (r.id, r.transform)).collect();
        out.sort_by_key(|x| x.0);
        out
    }

    /// How many references and landscapes a rectangle has.
    pub fn count_cells(&mut self, m: &CellMove) -> Result<(usize, usize)> {
        self.build_world()?;
        let w = self.world().unwrap();
        let land = m.cells().filter_map(|(x, y)| w.land_of(w.cell_at(m.world, x, y)?)).count();
        Ok((self.refs_of_cells(m).len(), land))
    }

    /// Move the references, the landscape or both, as one undo step. The landscape left behind stays as it is: a cell of a
    /// master cannot lose it. Returns the numbers of references and of landscapes.
    pub fn move_cells(&mut self, m: &CellMove) -> Result<(usize, usize)> {
        let [(west, north), (east, south)] = m.from;
        if west > east || south > north {
            return other(pick("the north-west cell must be to the left of and above the south-east one",
                "северо-западная ячейка должна быть левее и выше юго-восточной"));
        }
        let by = (m.to.0 - west, m.to.1 - north);
        if by == (0, 0) && m.up == 0.0 {
            return other(pick("the cells stay where they are", "ячейки остаются на месте"));
        }
        self.build_world()?;
        let w = self.world().unwrap();
        if let Some((x, y)) = m.cells().map(|(x, y)| (x + by.0, y + by.1)).find(|(x, y)| w.cell_at(m.world, *x, *y).is_none()) {
            return other(tr!("there is no cell ({x}, {y}) in this world", "ячейки ({x}, {y}) в этом мире нет"));
        }
        let mut moves = if m.refs { self.refs_of_cells(m) } else { Vec::new() };
        for (_, t) in &mut moves {
            t.pos = [t.pos[0] + by.0 as f32 * CELL, t.pos[1] + by.1 as f32 * CELL, t.pos[2] + m.up];
        }
        let (mut lands, mut sources) = (0, Default::default());
        let mut state = State::default();
        if m.land {
            state = self.terrain(w, m.world, state, |t| {
                // All are read first: the two places may overlap.
                let mut old = Vec::new();
                for (x, y) in m.cells() {
                    old.extend(t.land(x, y)?.cloned().map(|l| ((x + by.0, y + by.1), l)));
                }
                for ((x, y), l) in &old {
                    t.paste(*x, *y, l, m.up)?;
                }
                (lands, sources) = (old.len(), t.sources());
                Ok(())
            })?;
        }
        if moves.is_empty() && lands == 0 {
            return other(pick("there is nothing to move in these cells", "в этих ячейках нечего двигать"));
        }
        self.placing(pick("Shift Cells", "Сдвиг ячеек"), |s| {
            if lands > 0 {
                s.store_land(m.world, state, sources)?;
            }
            s.move_all(&moves)
        })?;
        Ok((moves.len(), lands))
    }

    /// Delete the references of a rectangle: those of masters get the Deleted flag.
    pub fn clear_cells(&mut self, m: &CellMove) -> Result<usize> {
        self.build_world()?;
        let refs: Vec<GlobalId> = self.refs_of_cells(m).into_iter().map(|r| r.0).collect();
        if refs.is_empty() {
            return other(pick("there are no references in these cells", "в этих ячейках нет ссылок"));
        }
        self.delete_refs(&refs)?;
        Ok(refs.len())
    }
}
