//! What a container, an actor or a leveled list holds: weights, values, owners and Preview Calculated Result
//! (docs/ck/form-windows.md#предметы).

use openck_defs::ValueDef;
use openck_esp::{FormId, Sig};
use openck_lang::{pick, tr};
use openck_model::{Value, decode_value, sub_def};
use openck_plugins::GlobalId;

use crate::{Error, Form, Result, Session, other};
use crate::folders::{find, u32_at};

/// A leveled list as it is drawn from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Leveled {
    /// Chance None in percent.
    pub chance: u8,
    pub flags: u8,
    /// Level, form and count, in the order of the record.
    pub entries: Vec<(u16, GlobalId, u16)>,
    /// How far below the level an entry may be; 0 is no limit.
    pub spread: u16,
}

/// The largest level differences for items and for actors: two of the game's settings.
pub type Spreads = [u16; 2];

const ALL_LEVELS: u8 = 1;
const EACH: u8 = 2;
const USE_ALL: u8 = 4;

/// Lists inside lists: a loop of them ends here.
const DEPTH: usize = 32;
/// Results of one preview: a list with huge counts is cut.
const MOST: usize = 100_000;

impl Leveled {
    /// One entry for the level: of the highest level that fits, or of all that fit. Entries of level 0 are never taken,
    /// as in the CK.
    fn pick(&self, level: u16, dice: &mut dyn FnMut(u32) -> u32) -> Option<(GlobalId, u16)> {
        if self.chance > 0 && dice(100) < u32::from(self.chance) {
            return None;
        }
        let fits: Vec<_> = self.entries.iter().filter(|e| e.0 > 0 && e.0 <= level).collect();
        let top = fits.iter().map(|e| e.0).max()?;
        // The limit is only for the choice among all levels. If nothing is so near, the highest level is taken.
        let least = match self.flags & ALL_LEVELS {
            0 => top,
            _ if self.spread == 0 => 0,
            _ => level.saturating_sub(self.spread).min(top),
        };
        let from: Vec<_> = fits.into_iter().filter(|e| e.0 >= least).collect();
        let e = from[dice(from.len() as u32) as usize];
        Some((e.1, e.2))
    }
}

/// Loot: a form, how many of it, and its state, 1 for a whole one. Things in different states lie apart.
pub type Found = (GlobalId, i32, f32);

/// Things found, together with the same ones in the same state.
pub fn put_found(out: &mut Vec<Found>, g: GlobalId, n: i32, health: f32) {
    match out.iter_mut().find(|x| x.0 == g && x.2 == health) {
        Some(x) => x.1 = x.1.saturating_add(n),
        None => out.push((g, n, health)),
    }
}

fn put(out: &mut Vec<(GlobalId, i32)>, g: GlobalId, n: i32) {
    match out.iter_mut().find(|x| x.0 == g) {
        Some(x) => x.1 = x.1.saturating_add(n),
        None => out.push((g, n)),
    }
}

/// What `count` of the list gives at the level; `list` tells what a leveled list inside is.
pub fn roll(
    l: &Leveled,
    level: u16,
    count: u16,
    list: &dyn Fn(GlobalId) -> Option<Leveled>,
    dice: &mut dyn FnMut(u32) -> u32,
) -> Vec<(GlobalId, i32)> {
    let mut out = Vec::new();
    let mut left = MOST;
    draw(l, level.max(1), count, list, dice, &mut out, DEPTH, &mut left);
    out
}

#[allow(clippy::too_many_arguments)]
fn draw(
    l: &Leveled,
    level: u16,
    count: u16,
    list: &dyn Fn(GlobalId) -> Option<Leveled>,
    dice: &mut dyn FnMut(u32) -> u32,
    out: &mut Vec<(GlobalId, i32)>,
    depth: usize,
    left: &mut usize,
) {
    if depth == 0 {
        return;
    }
    // The CK looks at «for each item» first; its window does not let both be on.
    let each = l.flags & EACH != 0;
    // Without «for each item» it is drawn once and multiplied.
    let (times, by) = if each { (count, 1) } else { (count.min(1), i32::from(count)) };
    for _ in 0..times {
        let got: Vec<(GlobalId, u16)> = if l.flags & USE_ALL != 0 && !each {
            // The levels of entries do not count here.
            if l.chance > 0 && dice(100) < u32::from(l.chance) { Vec::new() } else { l.entries.iter().map(|e| (e.1, e.2)).collect() }
        } else {
            l.pick(level, dice).into_iter().collect()
        };
        for (g, n) in got.into_iter().filter(|x| x.0.0 != 0 && x.1 != 0) {
            if *left == 0 {
                return;
            }
            *left -= 1;
            let mut inner = Vec::new();
            match list(g) {
                Some(x) => draw(&x, level, n, list, dice, &mut inner, depth - 1, left),
                None => inner.push((g, i32::from(n))),
            }
            inner.into_iter().for_each(|(g, n)| put(out, g, n.saturating_mul(by)));
        }
    }
}

/// Use Inventory among the template flags of an actor.
const USE_INVENTORY: u16 = 1 << 8;

/// The level of an actor for a player's: its own, or the player's times its multiplier within its bounds.
fn actor_level(acbs: &[u8], player: u16) -> u16 {
    const PC_LEVEL_MULT: u32 = 0x80;
    let short = |i: usize| acbs.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let own = short(8);
    if u32_at(acbs, 0).unwrap_or(0) & PC_LEVEL_MULT == 0 {
        return own;
    }
    let (level, min, max) = ((f32::from(own) / 1000.0 * f32::from(player)) as u16, short(10), short(12));
    if min != 0 && level < min {
        min
    } else if max != 0 && max < level {
        max
    } else {
        level
    }
}

impl Session {
    /// What a container or an actor holds for a player of the level. The state of a thing is in the `COED` after it.
    fn held(&self, g: GlobalId, level: u16, by: Spreads, dice: &mut dyn FnMut(u32) -> u32, out: &mut Vec<Found>) {
        let Some((p, fields)) = self.shown_fields(g) else { return };
        for (i, f) in fields.iter().enumerate().filter(|(_, f)| &f.sig.0 == b"CNTO") {
            let state = fields.get(i + 1).filter(|x| &x.sig.0 == b"COED").and_then(|x| u32_at(&x.data, 8));
            let health = state.map_or(1.0, f32::from_bits);
            let item = u32_at(&f.data, 0).map_or(GlobalId(0), |x| self.set.to_global(p, FormId(x)));
            let n = u32_at(&f.data, 4).unwrap_or(0);
            match self.leveled(item, by) {
                Some(l) => roll(&l, level, n.min(u32::from(u16::MAX)) as u16, &|g| self.leveled(g, by), dice).into_iter().for_each(|(g, n)| put_found(out, g, n, health)),
                None if item.0 != 0 && n != 0 => put_found(out, item, n as i32, health),
                None => {}
            }
        }
    }

    /// What one object of this base and in this state gives to whoever takes everything: the rules of the CK's Analyze
    /// Loot.
    #[allow(clippy::too_many_arguments)]
    fn loot_of(&self, (base, health): (GlobalId, f32), level: u16, by: Spreads, dice: &mut dyn FnMut(u32) -> u32, out: &mut Vec<Found>, depth: usize) {
        const NON_PLAYABLE: u32 = 4;
        let Some((_, rec)) = self.shown(base).filter(|_| depth > 0) else { return };
        let playable = rec.header.flags.0 & NON_PLAYABLE == 0;
        let Some((p, fields)) = self.shown_fields(base) else { return };
        let bits = |sig: &[u8; 4], at: usize| find(&fields, sig).and_then(|f| f.data.get(at).copied()).unwrap_or(0);
        let taken = match &rec.sig().0 {
            b"CONT" => return self.held(base, level, by, dice, out),
            b"NPC_" => {
                let acbs = find(&fields, b"ACBS").map(|f| f.data.to_vec()).unwrap_or_default();
                let flags = acbs.get(18..20).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
                let from = find(&fields, b"TPLT").and_then(|f| u32_at(&f.data, 0)).filter(|x| *x != 0 && flags & USE_INVENTORY != 0);
                let Some(from) = from.map(|x| self.set.to_global(p, FormId(x))) else {
                    return self.held(base, actor_level(&acbs, level), by, dice, out);
                };
                match self.leveled(from, by) {
                    // One of the actors of the list, with what it holds.
                    Some(l) => {
                        for (g, n) in roll(&l, level, 1, &|g| self.leveled(g, by), dice) {
                            (0..n.min(100)).for_each(|_| self.loot_of((g, 1.0), level, by, dice, out, depth - 1));
                        }
                    }
                    None => self.loot_of((from, 1.0), level, by, dice, out, depth - 1),
                }
                return;
            }
            b"LVLI" => {
                let Some(l) = self.leveled(base, by) else { return };
                return roll(&l, level, 1, &|g| self.leveled(g, by), dice).into_iter().for_each(|(g, n)| put_found(out, g, n, health));
            }
            b"BOOK" | b"INGR" | b"ALCH" => true,
            b"ARMO" | b"MISC" => playable,
            b"WEAP" => playable && bits(b"DNAM", 12) & 0x80 == 0,
            b"AMMO" => playable && bits(b"DATA", 4) & 2 == 0,
            // A light that can be carried.
            b"LIGH" => bits(b"DATA", 12) & 2 != 0,
            _ => false,
        };
        if taken {
            put_found(out, base, 1, health);
        }
    }

    /// Analyze Loot of an encounter zone: what lies, stands and walks in the cells and the worlds that name the zone, for
    /// a player of the level. Keys, scrolls and soul gems do not count, as in the CK.
    pub fn zone_loot(&mut self, zone: GlobalId, level: u16, dice: &mut dyn FnMut(u32) -> u32) -> Result<Vec<Found>> {
        self.build_world()?;
        self.index_uses();
        let by = self.level_spreads();
        let users: Vec<(GlobalId, Sig)> = self.uses(zone).into_iter().map(|u| (u.form, u.sig)).collect();
        let w = self.world().unwrap();
        let mut cells: Vec<GlobalId> = Vec::new();
        for (g, sig) in users {
            match &sig.0 {
                b"CELL" => cells.push(g),
                b"WRLD" => cells.extend(w.cells.iter().filter(|(_, c)| matches!(c.kind, openck_world::CellKind::Exterior { world, .. } if world == g)).map(|(c, _)| *c)),
                _ => {}
            }
        }
        // The dice fall the same way for the same numbers.
        cells.sort_unstable();
        cells.dedup();
        let mut out = Vec::new();
        for g in cells.iter().flat_map(|c| w.refs_in(*c)) {
            let Some(r) = w.refs.get(&g).filter(|r| !r.deleted) else { continue };
            let Some(base) = r.base else { continue };
            let own = self.shown_fields(g).map_or(Vec::new(), |x| x.1);
            let number = |sig| find(&own, sig).and_then(|x| u32_at(&x.data, 0));
            let count = number(b"XCNT").map_or(1, |n| n as i32);
            // More than whole does not count, as in the CK.
            let health = number(b"XHLP").map_or(1.0, f32::from_bits).min(1.0);
            (0..count).for_each(|_| self.loot_of((base, health), level.max(1), by, dice, &mut out, DEPTH));
        }
        Ok(out)
    }

    /// The type of a form, as the active plugin sees it.
    pub fn sig_of(&self, g: GlobalId) -> Option<Sig> {
        self.shown(g).map(|(_, r)| r.sig())
    }

    /// Write `COED` at `path`: what its second number is depends on the type of the owner, and only the session knows it.
    /// `data` is the global variable of an NPC or the rank in a faction.
    pub fn set_owner(&self, form: &mut Form, path: &[u16], owner: GlobalId, data: u32, condition: f32) -> Result<()> {
        let Some(ValueDef::Struct(d)) = sub_def(form.value.def, path).map(|d| &d.value) else {
            return other(pick("COED: no such place", "COED: нет такого места"));
        };
        let Some(ValueDef::Union(u)) = d.fields.get(1) else { return other(pick("COED: the schema is different",
            "COED: схема другая")) };
        let kind = match self.sig_of(owner).map(|s| s.0).as_ref() {
            Some(b"NPC_") => 1,
            Some(b"FACT") => 2,
            _ => 0,
        };
        let Some(def) = u.variants.get(kind) else { return other(pick("COED: the schema is different",
            "COED: схема другая")) };
        let v = decode_value(def, &mut &data.to_le_bytes()[..], &form.value.ctx).map_err(|e| Error::Other(format!("COED: {e:?}")))?;
        let v = vec![Value::Int(i64::from(owner.0)), Value::Union(kind as u16, Box::new(v)), Value::Float(condition)];
        Ok(form.value.set_path(path, Value::Struct(v))?)
    }

    /// The weight the CK counts for a form: −1 for what has none, a leveled list among them.
    pub fn item_weight(&self, g: GlobalId) -> f32 {
        let at = match self.sig_of(g).map(|s| s.0).as_ref() {
            Some(b"BOOK") => 12,
            Some(b"LIGH") => 0x2C,
            Some(b"ALCH") => 0,
            Some(b"AMMO") => 16,
            Some(b"ARMO" | b"WEAP" | b"MISC" | b"KEYM" | b"INGR" | b"SCRL" | b"SLGM" | b"APPA") => 4,
            _ => return -1.0,
        };
        let data = self.shown_fields(g).and_then(|(_, f)| find(&f, b"DATA").map(|f| f.data.to_vec())).unwrap_or_default();
        u32_at(&data, at).map_or(0.0, f32::from_bits)
    }

    /// The value the CK shows for a form: −1 for what has none.
    pub fn item_value(&self, g: GlobalId) -> i32 {
        let (sub, at): (&[u8; 4], _) = match self.sig_of(g).map(|s| s.0).as_ref() {
            Some(b"BOOK") => (b"DATA", 8),
            Some(b"LIGH") => (b"DATA", 0x28),
            Some(b"AMMO") => (b"DATA", 12),
            Some(b"ALCH") => (b"ENIT", 0),
            Some(b"ARMO" | b"WEAP" | b"MISC" | b"KEYM" | b"INGR" | b"SCRL" | b"SLGM" | b"APPA") => (b"DATA", 0),
            _ => return -1,
        };
        let data = self.shown_fields(g).and_then(|(_, f)| find(&f, sub).map(|f| f.data.to_vec())).unwrap_or_default();
        u32_at(&data, at).unwrap_or(0) as i32
    }

    /// The Base Carry Weight of a race.
    pub fn carry_weight(&self, race: GlobalId) -> Option<f32> {
        let (_, f) = self.shown_fields(race).filter(|_| self.sig_of(race) == Some(Sig(*b"RACE")))?;
        // After seven pairs of skill boosts and two unused bytes: heights, weights, flags, health, magicka, stamina.
        u32_at(&find(&f, b"DATA")?.data, 48).map(f32::from_bits)
    }

    /// The value of a global variable.
    pub fn global_value(&self, g: GlobalId) -> Option<f32> {
        let (_, f) = self.shown_fields(g)?;
        u32_at(&find(&f, b"FLTV")?.data, 0).map(f32::from_bits)
    }

    /// A number among the game's settings.
    pub fn game_setting(&mut self, name: &str) -> Option<f32> {
        let g = self.forms_of(Sig(*b"GMST")).into_iter().find(|g| self.editor_id(*g).eq_ignore_ascii_case(name))?;
        let (_, f) = self.shown_fields(g)?;
        let x = u32_at(&find(&f, b"DATA")?.data, 0)?;
        Some(if name.starts_with(['f', 'F']) { f32::from_bits(x) } else { x as i32 as f32 })
    }

    /// The largest level differences. The exe has 0 for both, and Skyrim.esm says nothing of them.
    pub fn level_spreads(&mut self) -> Spreads {
        ["iLevItemLevelDifferenceMax", "iLevCharLevelDifferenceMax"].map(|n| self.game_setting(n).map_or(0, |x| x.clamp(0.0, 65_535.0) as u16))
    }

    /// The actors of a faction with their ranks.
    pub fn faction_members(&mut self, faction: GlobalId) -> Vec<(GlobalId, i8)> {
        let mut out = Vec::new();
        for g in self.forms_of(Sig(*b"NPC_")) {
            let Some((p, f)) = self.shown_fields(g) else { continue };
            for x in f.iter().filter(|x| &x.sig.0 == b"SNAM") {
                if u32_at(&x.data, 0).is_some_and(|id| id != 0 && self.set.to_global(p, openck_esp::FormId(id)) == faction) {
                    out.push((g, x.data.get(4).copied().unwrap_or(0) as i8));
                }
            }
        }
        out
    }

    /// Put actors into a faction with a rank, or take them out of it (`None`); the actors are written at once, in one step.
    pub fn set_faction_ranks(&mut self, faction: GlobalId, actors: &[(GlobalId, Option<i8>)]) -> Result<()> {
        self.placing(pick("Faction Members", "Члены фракции"), |s| {
            for (g, rank) in actors {
                let mut f = s.open_form(*g)?;
                let Some(p) = f.list("Factions") else { return other(tr!("{g} is not an actor",
                    "{g} — не актёр")) };
                let at = |i: usize| [&p[..], &[i as u16]].concat();
                let old = (0..f.value.element_count(&p)).find(|i| f.bytes_at(&at(*i)).and_then(|b| u32_at(&b, 0)) == Some(faction.0));
                match (old, rank) {
                    (Some(i), None) => f.list_remove("Factions", i)?,
                    (None, None) => continue,
                    (old, Some(rank)) => {
                        let to = match old {
                            Some(i) => at(i),
                            None => f.list_add("Factions")?,
                        };
                        let mut b = old.and_then(|_| f.bytes_at(&to)).unwrap_or_default();
                        b.resize(b.len().max(8), 0);
                        b[..4].copy_from_slice(&faction.0.to_le_bytes());
                        b[4] = *rank as u8;
                        f.set_bytes_at(&to, &b)?;
                    }
                }
                s.apply_items(&f)?;
            }
            Ok(())
        })
    }

    /// The cell a reference stands in, by the last plugin that has it.
    pub fn cell_with(&self, reference: GlobalId) -> Option<GlobalId> {
        self.cell_of(self.shown(reference)?.0, reference)
    }

    /// The ranks of a faction: number and male title.
    pub fn ranks_of(&self, faction: GlobalId) -> Vec<(i32, String)> {
        let Some((p, fields)) = self.shown_fields(faction) else { return Vec::new() };
        let mut out: Vec<(i32, String)> = Vec::new();
        for f in &fields {
            match &f.sig.0 {
                b"RNAM" => out.push((u32_at(&f.data, 0).unwrap_or(0) as i32, String::new())),
                b"MNAM" => {
                    let Some(last) = out.last_mut() else { continue };
                    last.1 = match u32_at(&f.data, 0) {
                        Some(id) if self.localized(p) => self.lstring(p, Sig(*b"FACT"), f.sig, id).unwrap_or_default(),
                        _ => self.encoding.decode(&f.data),
                    };
                }
                _ => {}
            }
        }
        out
    }

    /// The items of an outfit.
    pub fn outfit_items(&self, outfit: GlobalId) -> Vec<GlobalId> {
        let Some((p, f)) = self.shown_fields(outfit) else { return Vec::new() };
        let Some(d) = find(&f, b"INAM").map(|f| f.data.to_vec()) else { return Vec::new() };
        (0..d.len() / 4).filter_map(|i| u32_at(&d, i * 4)).map(|id| self.set.to_global(p, FormId(id))).collect()
    }

    /// A leveled list; `None` if the form is something else.
    pub fn leveled(&self, g: GlobalId, by: Spreads) -> Option<Leveled> {
        let sig = self.sig_of(g).filter(|s| matches!(&s.0, b"LVLI" | b"LVLN" | b"LVSP"))?;
        let (p, fields) = self.shown_fields(g)?;
        let byte = |s: &[u8; 4]| find(&fields, s).and_then(|f| f.data.first().copied()).unwrap_or(0);
        let global = find(&fields, b"LVLG").and_then(|f| u32_at(&f.data, 0)).filter(|&id| id != 0);
        let chance = global.and_then(|id| self.global_value(self.set.to_global(p, FormId(id))));
        let entries = fields.iter().filter(|f| &f.sig.0 == b"LVLO" && f.data.len() >= 10).map(|f| {
            let short = |i: usize| u16::from_le_bytes([f.data[i], f.data[i + 1]]);
            (short(0), self.set.to_global(p, FormId(u32_at(&f.data, 4).unwrap_or(0))), short(8))
        });
        // Lists of spells have no limit in the CK.
        let spread = match &sig.0 {
            b"LVLN" => by[1],
            b"LVSP" => 0,
            _ => by[0],
        };
        Some(Leveled { chance: chance.map_or(byte(b"LVLD"), |c| c.clamp(0.0, 100.0) as u8), flags: byte(b"LVLF"), entries: entries.collect(), spread })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: GlobalId = GlobalId(1);
    const B: GlobalId = GlobalId(2);
    const L: GlobalId = GlobalId(9);

    fn list(flags: u8, chance: u8, entries: &[(u16, GlobalId, u16)]) -> Leveled {
        Leveled { chance, flags, entries: entries.to_vec(), spread: 0 }
    }

    /// Dice that show these numbers one after another, then zeros.
    fn dice(v: &[u32]) -> impl FnMut(u32) -> u32 {
        let mut it = v.iter().copied();
        move |n| it.next().unwrap_or(0) % n
    }

    #[test]
    fn levels() {
        let e = [(1, A, 1), (5, B, 2), (30, L, 1)];
        let none = |_| None;
        // Only the highest level that fits, whatever the dice say.
        assert_eq!(roll(&list(0, 0, &e), 10, 3, &none, &mut dice(&[0])), [(B, 6)]);
        assert_eq!(roll(&list(ALL_LEVELS, 0, &e), 10, 1, &none, &mut dice(&[0])), [(A, 1)]);
        assert_eq!(roll(&list(0, 0, &[(5, B, 2)]), 1, 1, &none, &mut dice(&[])), []);
        // Not further below than it may be; where only the highest is taken, the limit is not looked at.
        let near = |flags, spread| Leveled { spread, ..list(flags, 0, &e) };
        assert_eq!(roll(&near(ALL_LEVELS, 5), 10, 1, &none, &mut dice(&[0])), [(B, 2)]);
        assert_eq!(roll(&near(ALL_LEVELS, 9), 10, 1, &none, &mut dice(&[0])), [(A, 1)]);
        assert_eq!(roll(&near(ALL_LEVELS, 4), 10, 1, &none, &mut dice(&[0])), [(B, 2)]);
        assert_eq!(roll(&near(0, 4), 10, 1, &none, &mut dice(&[0])), [(B, 2)]);
        // Level 0 is never drawn, alone or among others.
        assert_eq!(roll(&list(ALL_LEVELS, 0, &[(0, A, 1), (1, B, 1)]), 10, 1, &none, &mut dice(&[0])), [(B, 1)]);
        assert_eq!(roll(&list(0, 0, &[(0, A, 1)]), 10, 1, &none, &mut dice(&[])), []);
        assert_eq!(roll(&list(USE_ALL, 0, &[(0, A, 1)]), 10, 1, &none, &mut dice(&[])), [(A, 1)]);
        // Use All does not look at levels.
        assert_eq!(roll(&list(USE_ALL, 0, &e), 1, 1, &none, &mut dice(&[])), [(A, 1), (B, 2), (L, 1)]);
    }

    #[test]
    fn levels_of_actors() {
        let acbs = |flags: u32, level: u16, min: u16, max: u16| {
            let mut d = flags.to_le_bytes().to_vec();
            d.extend([0; 4]);
            [level, min, max].iter().for_each(|x| d.extend(x.to_le_bytes()));
            d
        };
        assert_eq!(actor_level(&acbs(0, 12, 0, 0), 50), 12);
        assert_eq!(actor_level(&acbs(0x80, 1500, 0, 0), 10), 15);
        assert_eq!((actor_level(&acbs(0x80, 1000, 6, 20), 1), actor_level(&acbs(0x80, 1000, 6, 20), 81)), (6, 20));
    }

    /// The zones of the game have loot, more of it is worth more to a high level, and no keys are in it.
    #[test]
    fn loot_of_the_game() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = crate::Session::open(&crate::OpenOptions { game, plugins: vec!["Update.esm".into()], active: crate::Active::New("OpenCK-loot-test.esp".into()) }).unwrap();
        let zones = s.forms_of(Sig(*b"ECZN"));
        let mut worth = [0_i64; 2];
        let mut filled = 0;
        for z in zones {
            for (k, level) in [1, 60].into_iter().enumerate() {
                let all = s.zone_loot(z, level, &mut |n| n / 2).unwrap();
                filled += usize::from(k == 0 && !all.is_empty());
                assert!(all.iter().all(|x| x.1 > 0 && !matches!(&s.sig_of(x.0).unwrap().0, b"NPC_" | b"LVLN" | b"LVLI")));
                worth[k] += all.iter().map(|x| i64::from(s.item_value(x.0)) * i64::from(x.1)).sum::<i64>();
            }
        }
        assert!(filled > 100, "{filled}");
        assert!(worth[1] > worth[0], "{worth:?}");
    }

    #[test]
    fn chance_and_each() {
        let none = |_| None;
        let e = [(1, A, 1), (1, B, 1)];
        assert_eq!(roll(&list(0, 50, &e), 1, 1, &none, &mut dice(&[49])), []);
        assert_eq!(roll(&list(0, 50, &e), 1, 1, &none, &mut dice(&[50, 1])), [(B, 1)]);
        // Each of three is drawn on its own.
        assert_eq!(roll(&list(EACH, 0, &e), 1, 3, &none, &mut dice(&[0, 1, 0])), [(A, 2), (B, 1)]);
    }

    #[test]
    fn lists_inside() {
        let inner = list(0, 0, &[(1, B, 2)]);
        let l = list(0, 0, &[(1, L, 3)]);
        assert_eq!(roll(&l, 1, 2, &|g| (g == L).then(|| inner.clone()), &mut dice(&[])), [(B, 12)]);
        // A list that holds itself ends.
        assert_eq!(roll(&l, 1, 1, &|_| Some(l.clone()), &mut dice(&[])), []);
    }

    /// Actors go into a faction, change the rank and go out of it; their other factions and records stay as they were.
    #[test]
    fn faction_ranks() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = crate::Session::open(&crate::OpenOptions { game, plugins: vec!["Update.esm".into()], active: crate::Active::New("OpenCK-faction-test.esp".into()) }).unwrap();
        let all = s.forms_of(Sig(*b"FACT"));
        let g = all.into_iter().find(|g| s.faction_members(*g).len() > 3).unwrap();
        let old = s.faction_members(g);
        let new = s.forms_of(Sig(*b"NPC_")).into_iter().find(|x| old.iter().all(|m| m.0 != *x)).unwrap();
        let others = |s: &mut Session, who: GlobalId| -> Vec<Vec<u8>> {
            let f = s.open_form(who).unwrap();
            let p = f.list("Factions").unwrap();
            (0..f.list_len("Factions")).filter_map(|i| f.bytes_at(&[&p[..], &[i as u16]].concat())).filter(|b| u32_at(b, 0) != Some(g.0)).collect()
        };
        let before = (others(&mut s, old[0].0), others(&mut s, new));
        s.set_faction_ranks(g, &[(old[0].0, Some(7)), (old[1].0, None), (new, Some(-1))]).unwrap();
        let now = s.faction_members(g);
        assert_eq!(now.len(), old.len());
        let rank = |v: &[(GlobalId, i8)], g| v.iter().find(|m| m.0 == g).map(|m| m.1);
        assert_eq!((rank(&now, old[0].0), rank(&now, old[1].0), rank(&now, new), rank(&now, old[2].0)), (Some(7), None, Some(-1), Some(old[2].1)));
        assert_eq!((others(&mut s, old[0].0), others(&mut s, new)), before);
        // One step for all of them.
        s.undo().unwrap();
        assert_eq!(s.faction_members(g), old);
    }
}
