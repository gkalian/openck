//! «Generate Max Height Data» of the World menu (docs/formats/max-height.md).

use openck_esp::Sig;
use openck_lang::pick;
use openck_plugins::GlobalId;
use openck_world::max_height::{MaxHeights, SIDE};
use openck_world::{CellKind, collision::Collider, water};

use crate::{Error, Result, Session};

const MHDT: Sig = Sig(*b"MHDT");

fn other<T>(e: impl Into<String>) -> Result<T> {
    Err(Error::Other(e.into()))
}

impl Session {
    /// The cell whose land lies at a place of a world: its own, or its parent's if the world says so.
    fn land_under(&self, mut world: GlobalId, x: i32, y: i32) -> Option<GlobalId> {
        const USE_LAND: u8 = 0x1;
        let w = self.world.as_ref()?;
        for _ in 0..16 {
            if let Some(c) = w.cell_at(world, x, y).filter(|c| w.land_of(*c).is_some()) {
                return Some(c);
            }
            let f = self.set.winner(world)?.1.fields().ok()?;
            if f.iter().find(|f| f.sig.0 == *b"PNAM")?.data.first()? & USE_LAND == 0 {
                return None;
            }
            world = w.worlds.get(&world)?.parent?;
        }
        None
    }

    /// The exterior cells of a world that have land, west to east.
    pub fn max_height_cells(&mut self, world: GlobalId) -> Result<Vec<GlobalId>> {
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        let mut all: Vec<(i32, i32, GlobalId)> = w
            .cells
            .values()
            .filter(|c| !c.deleted)
            .filter_map(|c| match c.kind {
                CellKind::Exterior { world: q, x, y } if q == world && self.land_under(world, x, y).is_some() => Some((x, y, c.id)),
                _ => None,
            })
            .collect();
        all.sort();
        Ok(all.into_iter().map(|c| c.2).collect())
    }

    /// Compute the max height data of a cell. Returns the numbers of squares that are higher and lower than before; when
    /// nothing changes, nothing is written.
    pub fn max_heights(&mut self, cell: GlobalId) -> Result<(usize, usize)> {
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        let Some(CellKind::Exterior { world, x, y }) = w.cells.get(&cell).map(|c| c.kind) else { return other(pick("a cell of an open world is needed",
            "нужна ячейка открытого мира")) };
        let col = Collider::new(&self.set, &self.fs, w);
        let (mut soup, mut rep) = col.cell(cell).map_err(openck_navgen::Error::from)?;
        // A big thing belongs to one cell and stands over several.
        for (dx, dy) in (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b))) {
            if let Some(n) = w.cell_at(world, x + dx, y + dy).filter(|n| *n != cell) {
                col.add_refs(n, &mut soup, &mut rep).map_err(openck_navgen::Error::from)?;
            }
        }
        // Of a parent's land the things on it are not here.
        if let Some(c) = self.land_under(world, x, y).filter(|c| *c != cell) {
            col.add_land(c, x, y, &mut soup).map_err(openck_navgen::Error::from)?;
        }
        drop(col);
        let new = MaxHeights::of(&soup, x, y, water::level(w, &self.set, cell)).map_err(|e| Error::Other(e.to_string()))?;
        let old = self.field_of(cell).and_then(|b| MaxHeights::decode(&b));
        let z = |h: &MaxHeights, i: usize| h.base + f32::from(h.over[i]) * 128.0;
        let count = |f: fn(f32, f32) -> bool| old.as_ref().map_or(0, |o| (0..SIDE * SIDE).filter(|i| f(z(&new, *i), z(o, *i))).count());
        let differ = (count(|a, b| a > b), count(|a, b| a < b));
        if old.is_none() || differ != (0, 0) {
            self.put_heights(cell, new.encode(), &[*b"EDID", *b"FULL", *b"DATA", *b"XCLC", *b"XCLL", *b"TVDT"])?;
        }
        Ok(differ)
    }

    /// The rough numbers of a world out of those of its cells. Returns the count of cells that have them.
    pub fn max_heights_world(&mut self, world: GlobalId) -> Result<usize> {
        self.build_world()?;
        let Some((_, rec)) = self.set.winner(world) else { return other(pick("there is no such world", "такого мира нет")) };
        let f = rec.fields()?;
        let corner = |sig: &[u8; 4]| {
            let d = &f.iter().find(|f| f.sig.0 == *sig)?.data;
            let at = |k: usize| Some((f32::from_le_bytes(d.get(k..k + 4)?.try_into().ok()?) / 4096.0).floor());
            Some([at(0)?, at(4)?])
        };
        let (Some(lo), Some(hi)) = (corner(b"NAM0"), corner(b"NAM9")) else { return other(pick("the world has no bounds",
            "у мира нет границ")) };
        let ok = |v: &[f32; 2]| v.iter().all(|c| c.abs() < 1000.0);
        if !ok(&lo) || !ok(&hi) || hi[0] < lo[0] || hi[1] < lo[1] {
            return other(pick("the bounds of the world are not set", "границы мира не заданы"));
        }
        let (lo, hi) = (lo.map(|v| v as i32), hi.map(|v| v as i32));
        let mut out: Vec<u8> = [lo[0], lo[1], hi[0], hi[1]].iter().flat_map(|v| (*v as i16).to_le_bytes()).collect();
        let w = self.world.as_ref().unwrap();
        let mut n = 0;
        for (x, y) in (lo[0]..=hi[0]).flat_map(|x| (lo[1]..=hi[1]).map(move |y| (x, y))) {
            let rough = w.cell_at(world, x, y).and_then(|c| self.field_of(c)).and_then(|b| MaxHeights::decode(&b)).and_then(|h| h.rough().ok());
            n += usize::from(rough.is_some());
            out.extend(rough.unwrap_or_default());
        }
        if n > 0 && self.field_of(world).as_ref() != Some(&out) {
            self.put_heights(world, out, &[*b"EDID", *b"RNAM"])?;
        }
        Ok(n)
    }

    fn field_of(&self, g: GlobalId) -> Option<Vec<u8>> {
        Some(self.set.winner(g)?.1.fields().ok()?.iter().find(|f| f.sig == MHDT)?.data.to_vec())
    }

    fn put_heights(&mut self, g: GlobalId, data: Vec<u8>, before: &[[u8; 4]]) -> Result<()> {
        self.put_field(pick("Maximum Heights",
            "Наибольшие высоты"), g, MHDT, data, |f| f.iter().rposition(|x| before.contains(&x.sig.0)).map_or(0, |k| k + 1))
    }
}
