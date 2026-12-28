//! What changed since the last LOD generation.
//!
//! [`State`] holds fingerprints of the data LOD depends on, per level 4 block of each world: LAND (for
//! terrain) and references with LOD (for objects and trees). A snapshot is taken after generation and stored
//! as text next to its result; comparing it with a fresh snapshot gives the list of blocks whose LOD is stale.
//! Masters are part of the fingerprint: a load order change that changed nothing in the world does not
//! change it.
//!
//! FormIDs go into the fingerprint as "plugin name + object ID", so slot renumbering does not matter.
//! The contents of model and texture files are not included ⚠.

use std::collections::{BTreeMap, HashMap};

use openck_esp::{FormId, Record, RecordFlags};
use openck_plugins::{GlobalId, PluginSet};
use openck_world::{CellKind, World};

use crate::check::{FULL_LOD, HAS_DISTANT_LOD, lod_models};
use crate::files::LodSettings;
use crate::{Error, Result};

/// FNV-1a: the same across runs and Rust versions (unlike `DefaultHasher`).
#[derive(Clone, Copy)]
struct Hash(u64);

impl Hash {
    const fn new() -> Hash {
        Hash(0xCBF2_9CE4_8422_2325)
    }

    fn add(&mut self, b: &[u8]) {
        for x in b {
            self.0 = (self.0 ^ *x as u64).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Part {
    Terrain,
    Objects,
}

/// Fingerprints: (world EDID in lowercase, part, x, y of the level 4 block).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct State {
    pub blocks: BTreeMap<(String, Part, i32, i32), u64>,
}

const HEADER: &str = "OpenCK LOD state 1";

/// A form name that does not depend on the load order.
fn form_name(set: &PluginSet, g: GlobalId) -> Vec<u8> {
    let owner = set.plugins.iter().find(|l| {
        let (slot, _) = openck_plugins::Slot::of_global(g.0);
        l.entry.slot == slot
    });
    let mut v = owner.map_or(Vec::new(), |l| l.entry.name.to_lowercase().into_bytes());
    let (_, object) = openck_plugins::Slot::of_global(g.0);
    v.push(0);
    v.extend(object.to_le_bytes());
    v
}

/// Fingerprint of a base: model, LOD models, LOD flag; `None` means the base never has LOD.
fn base_hash(set: &PluginSet, id: GlobalId) -> Result<Option<(bool, u64)>> {
    let Some((_, rec)) = set.winner(id) else {
        return Ok(None);
    };
    let sig = rec.sig().0;
    if !matches!(
        &sig,
        b"STAT" | b"TREE" | b"MSTT" | b"ACTI" | b"FLOR" | b"FURN" | b"CONT" | b"DOOR"
    ) {
        return Ok(None);
    }
    let mut h = Hash::new();
    h.add(&sig);
    h.add(&(rec.header.flags.0 & HAS_DISTANT_LOD).to_le_bytes());
    let mut models = false;
    if sig == *b"STAT" {
        for m in lod_models(rec)? {
            models |= !m.is_empty();
            h.add(m.to_lowercase().as_bytes());
            h.add(&[0]);
        }
    }
    for f in rec.fields()?.iter().filter(|f| f.sig.0 == *b"MODL") {
        h.add(&f.data.to_ascii_lowercase());
    }
    let lod = models || rec.header.flags.has(HAS_DISTANT_LOD) || sig == *b"TREE";
    Ok(Some((lod, h.0)))
}

/// Fingerprint of a LAND: heights, colors and layers, textures by plugin name. Padding and normals are not included.
fn land_hash(set: &PluginSet, p: usize, rec: &Record) -> Result<u64> {
    let mut h = Hash::new();
    let tex = |h: &mut Hash, d: &[u8]| {
        if let Some(b) = d.get(..4) {
            let id = u32::from_le_bytes(b.try_into().unwrap());
            if id != 0 {
                h.add(&form_name(set, set.to_global(p, FormId(id))));
            }
            h.add(&[d.get(4).copied().unwrap_or(0)]);
            h.add(d.get(6..8).unwrap_or(&[]));
        }
    };
    for f in rec.fields()?.iter() {
        match &f.sig.0 {
            // The VHGT tail is garbage from memory.
            b"VHGT" => h.add(f.data.get(..4 + 1089).unwrap_or(&f.data)),
            b"VCLR" => h.add(&f.data),
            b"BTXT" | b"ATXT" => {
                h.add(&f.sig.0);
                tex(&mut h, &f.data);
            }
            b"VTXT" => {
                for r in f.data.as_chunks::<8>().0 {
                    h.add(&r[..2]);
                    h.add(&r[4..]);
                }
            }
            _ => {}
        }
    }
    Ok(h.0)
}

impl State {
    /// A snapshot of the worlds that have LOD settings. `settings(EDID)` is the world's `lodsettings`.
    pub fn take(
        set: &PluginSet,
        world: &World,
        settings: impl Fn(&str) -> Option<LodSettings>,
    ) -> Result<State> {
        let worlds: HashMap<GlobalId, (String, LodSettings)> = world
            .worlds
            .values()
            .filter_map(|w| Some((w.id, (w.edid.to_lowercase(), settings(&w.edid)?))))
            .collect();
        let mut blocks: BTreeMap<(String, Part, i32, i32), u64> = BTreeMap::new();
        // Traversal order does not matter: part fingerprints are added up.
        let mut add = |w: GlobalId, part, x: i32, y: i32, h: u64| {
            let (name, s) = &worlds[&w];
            if let Some((bx, by)) = s.block_of(s.min_level.max(1), x, y) {
                let e = blocks.entry((name.clone(), part, bx, by)).or_default();
                *e = e.wrapping_add(h);
            }
        };
        for l in world.lands.values().filter(|l| !l.deleted) {
            let Some(CellKind::Exterior { world: w, x, y }) =
                world.cells.get(&l.cell).map(|c| c.kind)
            else {
                continue;
            };
            if !worlds.contains_key(&w) {
                continue;
            }
            let Some(rec) = set.record(l.plugin, l.id) else {
                continue;
            };
            let mut h = Hash::new();
            h.add(&x.to_le_bytes());
            h.add(&y.to_le_bytes());
            h.add(&land_hash(set, l.plugin, rec)?.to_le_bytes());
            add(w, Part::Terrain, x, y, h.0);
        }
        let mut bases: HashMap<GlobalId, Option<(bool, u64)>> = HashMap::new();
        for r in world
            .refs
            .values()
            .filter(|r| !r.deleted && r.sig.0 == *b"REFR")
        {
            let Some(w) = world.cells.get(&r.cell).and_then(|c| c.kind.world()) else {
                continue;
            };
            let Some(base) = r.base.filter(|_| worlds.contains_key(&w)) else {
                continue;
            };
            let b = match bases.get(&base) {
                Some(b) => *b,
                None => {
                    let b = base_hash(set, base)?;
                    bases.insert(base, b);
                    b
                }
            };
            let Some((lod, bh)) = b else { continue };
            let Some(rec) = set.record(r.plugin, r.id) else {
                continue;
            };
            let flags = rec.header.flags.0 & (HAS_DISTANT_LOD | FULL_LOD | RecordFlags::IGNORED);
            if !lod && flags & (HAS_DISTANT_LOD | FULL_LOD) == 0 {
                continue;
            }
            let t = &r.transform;
            let mut h = Hash::new();
            h.add(&form_name(set, r.id));
            h.add(&form_name(set, base));
            h.add(&bh.to_le_bytes());
            h.add(&flags.to_le_bytes());
            h.add(&[r.disabled as u8]);
            for v in t.pos.iter().chain(&t.rot).chain([&t.scale]) {
                h.add(&v.to_bits().to_le_bytes());
            }
            if let Some(e) = r.enable_parent {
                h.add(&form_name(set, e.parent));
                h.add(&[e.flags]);
            }
            let (x, y) = openck_world::grid_of(t.pos[0], t.pos[1]);
            add(w, Part::Objects, x, y, h.0);
        }
        Ok(State { blocks })
    }

    pub fn to_text(&self) -> String {
        let mut s = format!("{HEADER}\n");
        for ((w, part, x, y), h) in &self.blocks {
            let p = match part {
                Part::Terrain => 't',
                Part::Objects => 'o',
            };
            s.push_str(&format!("{p} {x} {y} {h:016x} {w}\n"));
        }
        s
    }

    pub fn from_text(s: &str) -> Result<State> {
        let mut lines = s.lines().enumerate();
        if lines.next().map(|l| l.1) != Some(HEADER) {
            return Err(Error::State(1));
        }
        let mut blocks = BTreeMap::new();
        for (i, l) in lines.filter(|l| !l.1.is_empty()) {
            let parse = || {
                let mut it = l.splitn(5, ' ');
                let part = match it.next()? {
                    "t" => Part::Terrain,
                    "o" => Part::Objects,
                    _ => return None,
                };
                let x = it.next()?.parse().ok()?;
                let y = it.next()?.parse().ok()?;
                let h = u64::from_str_radix(it.next()?, 16).ok()?;
                Some(((it.next()?.to_owned(), part, x, y), h))
            };
            let (k, v) = parse().ok_or(Error::State(i + 1))?;
            blocks.insert(k, v);
        }
        Ok(State { blocks })
    }

    /// Level 4 blocks where the data diverged: added, changed or gone.
    pub fn changed(&self, now: &State) -> Vec<(String, Part, i32, i32)> {
        let mut out: Vec<_> = now
            .blocks
            .iter()
            .filter(|(k, v)| self.blocks.get(*k) != Some(*v))
            .map(|(k, _)| k.clone())
            .collect();
        out.extend(
            self.blocks
                .keys()
                .filter(|k| !now.blocks.contains_key(*k))
                .cloned(),
        );
        out.sort();
        out
    }
}
