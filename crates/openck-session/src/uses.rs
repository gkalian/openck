//! Who uses a form: the Count and Users columns of the Object Window and the Use Info window.
//!
//! The index of the other plugins (`openck_ops::refs`) is built once ([`Session::index_uses`], about a second on
//! the game masters); the active plugin's one is rebuilt after every edit. A referrer the active plugin overrides
//! counts by its active version only.

use std::collections::HashSet;

use openck_esp::{Entry, FormId, GroupType, Record, Sig};
use openck_ops::refs::{RefIndex, Referrer};
use openck_plugins::GlobalId;

use crate::folders::{find, u32_at};
use crate::Session;

/// Placed references: those of a form make its Count column, everything else the Users column.
const PLACED: [&[u8; 4]; 10] = [b"REFR", b"ACHR", b"PGRE", b"PMIS", b"PARW", b"PBAR", b"PBEA", b"PCON", b"PFLA", b"PHZD"];

/// A cell as the Use Report lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellPlace {
    /// The world of an exterior cell; `None` for an interior.
    pub world: Option<GlobalId>,
    pub world_edid: String,
    /// Empty if the cell has none.
    pub edid: String,
    /// XCLC of an exterior cell.
    pub grid: Option<(i32, i32)>,
}

/// The grid of an exterior cell (XCLC).
fn grid_of(rec: &Record) -> Option<(i32, i32)> {
    let xclc = rec.fields().ok()?.into_iter().find(|f| f.sig == Sig(*b"XCLC"))?;
    let x = i32::from_le_bytes(xclc.data.get(0..4)?.try_into().ok()?);
    let y = i32::from_le_bytes(xclc.data.get(4..8)?.try_into().ok()?);
    Some((x, y))
}

/// Whether records of type `sig` are placed references.
pub fn is_placed(sig: Sig) -> bool {
    PLACED.contains(&&sig.0)
}

/// Object Window columns of a form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UseCount {
    /// Placed references with the form as their base object.
    pub count: u32,
    /// Everything else that refers to it: also a reference that names it as its key, emittance, location…
    pub users: u32,
}

/// One user of a form (the Use Info window).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub form: GlobalId,
    /// The plugin of the referring version.
    pub plugin: usize,
    pub sig: Sig,
    /// The cell of a placed reference.
    pub cell: Option<GlobalId>,
}

/// The indexes (built by [`Session::index_uses`]).
#[derive(Default)]
pub(crate) struct Uses {
    /// Versions of the other plugins: the last one of each form outside the active plugin.
    base: Option<RefIndex>,
    /// The active plugin's records (dropped after every edit).
    active: Option<RefIndex>,
    /// The forms of the active plugin: their versions in `base` do not count.
    own: HashSet<GlobalId>,
}

impl Uses {
    /// Forget the active plugin's references (an edit changed them).
    pub(crate) fn touched(&mut self) {
        self.active = None;
    }
}

impl Session {
    /// What a reference is of and the cell it stands in, by their names.
    pub fn stands(&self, g: GlobalId) -> Option<(String, String)> {
        let (p, f) = self.shown_fields(g)?;
        let base = u32_at(&find(&f, b"NAME")?.data, 0)?;
        let named = |g: GlobalId| Some(self.editor_id(g)).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("{:08X}", g.0));
        Some((named(self.set.to_global(p, FormId(base))), named(self.cell_of(p, g)?)))
    }

    /// Build what [`Session::use_count`] and [`Session::uses`] need: the other plugins once, the active plugin
    /// after every edit.
    pub fn index_uses(&mut self) {
        let a = self.active;
        if self.uses.base.is_none() {
            let set = &self.set;
            let keep = |p: usize, g: GlobalId| p != a && set.chain(g).into_iter().rfind(|&q| q != a) == Some(p);
            self.uses.base = Some(RefIndex::build_by(set, &keep));
        }
        if self.uses.active.is_none() {
            let l = &self.set.plugins[a];
            self.uses.own = l.index.by_id.keys().map(|&id| self.set.to_global(a, id)).collect();
            self.uses.active = Some(RefIndex::build_by(&self.set, &|p, _| p == a));
        }
    }

    /// Whether [`Session::index_uses`] is up to date.
    pub fn uses_ready(&self) -> bool {
        self.uses.base.is_some() && self.uses.active.is_some()
    }

    fn referrers(&self, g: GlobalId) -> impl Iterator<Item = &Referrer> {
        let base = self.uses.base.as_ref().map_or(&[][..], |i| i.uses(g));
        let active = self.uses.active.as_ref().map_or(&[][..], |i| i.uses(g));
        base.iter().filter(|r| !self.uses.own.contains(&r.form)).chain(active)
    }

    /// Count and Users of a form; `None` until [`Session::index_uses`].
    pub fn use_count(&self, g: GlobalId) -> Option<UseCount> {
        if !self.uses_ready() {
            return None;
        }
        let mut c = UseCount::default();
        for r in self.referrers(g) {
            if r.base && is_placed(Sig(r.sig)) {
                c.count += 1;
            } else {
                c.users += 1;
            }
        }
        Some(c)
    }

    /// Whether an actor may not have scripts: it stands in a leveled list, or gives its scripts to one that does.
    pub fn scripts_barred(&self, npc: GlobalId) -> bool {
        const USE_SCRIPT: u16 = 1 << 9;
        let (mut all, mut i) = (vec![npc], 0);
        while let Some(&g) = all.get(i) {
            i += 1;
            for r in self.referrers(g) {
                match &r.sig {
                    b"LVLN" => return true,
                    b"NPC_" if !all.contains(&r.form) => {
                        let Some((p, f)) = self.shown_fields(r.form) else { continue };
                        let from = find(&f, b"TPLT").and_then(|t| u32_at(&t.data, 0)).map(|x| self.set.to_global(p, openck_esp::FormId(x)));
                        let flags = find(&f, b"ACBS").and_then(|a| a.data.get(18..20)).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
                        if from == Some(g) && flags & USE_SCRIPT != 0 {
                            all.push(r.form);
                        }
                    }
                    _ => {}
                }
            }
        }
        false
    }

    /// Everyone who uses a form: other forms first, then placed references, each in FormID order.
    pub fn uses(&self, g: GlobalId) -> Vec<Use> {
        let mut v: Vec<Use> = self
            .referrers(g)
            .map(|r| {
                let sig = Sig(r.sig);
                let plugin = r.plugin as usize;
                let cell = if is_placed(sig) { self.cell_of(plugin, r.form) } else { None };
                Use { form: r.form, plugin, sig, cell }
            })
            .collect();
        v.sort_by_key(|u| (is_placed(u.sig), u.form));
        v
    }

    /// An exterior cell without a name as `Tamriel (-3, 12)`: its world's editor ID and the grid (XCLC).
    pub(crate) fn exterior_place(&self, p: usize, g: GlobalId, rec: &Record) -> Option<String> {
        if rec.sig() != Sig(*b"CELL") {
            return None;
        }
        let (x, y) = grid_of(rec)?;
        let world = self
            .world_of(p, g)
            .and_then(|w| self.set.winner(w))
            .map(|(wp, wr)| self.names_of(wp, wr).0)
            .unwrap_or_default();
        Some(format!("{world} ({x}, {y})").trim_start().to_string())
    }

    /// Where a cell is, for the cell list of the Use Report: its world, editor ID and grid.
    pub fn cell_place(&self, g: GlobalId) -> Option<CellPlace> {
        let (p, rec) = self.set.winner(g)?;
        if rec.sig() != Sig(*b"CELL") {
            return None;
        }
        // An override lies in the same world group as the original.
        let world = self.world_of(p, g);
        Some(CellPlace {
            world,
            world_edid: world.and_then(|w| self.edid_of(w)).unwrap_or_default(),
            edid: self.edid_of(g).unwrap_or_default(),
            grid: grid_of(rec),
        })
    }

    /// The world whose group holds cell `g` of plugin `p`.
    fn world_of(&self, p: usize, g: GlobalId) -> Option<GlobalId> {
        let l = &self.set.plugins[p];
        let path = l.index.by_id.get(&self.set.to_local(p, g)?)?;
        let mut es = &l.plugin.entries;
        let mut world = None;
        for &i in path.as_slice().split_last()?.1 {
            let Entry::Group(gr) = es.get(i as usize)? else { return None };
            if gr.header.group_type == GroupType::WorldChildren {
                world = Some(self.set.to_global(p, gr.header.label_form_id()));
            }
            es = &gr.entries;
        }
        world
    }

    /// The cell a placed reference of plugin `p` lies in (from the group it is in).
    pub fn cell_of(&self, p: usize, g: GlobalId) -> Option<GlobalId> {
        let l = &self.set.plugins[p];
        let path = l.index.by_id.get(&self.set.to_local(p, g)?)?;
        let (_, groups) = path.as_slice().split_last()?;
        let mut es = &l.plugin.entries;
        let mut cell = None;
        for &i in groups {
            let Entry::Group(gr) = es.get(i as usize)? else { return None };
            if matches!(gr.header.group_type, GroupType::CellChildren | GroupType::CellPersistent | GroupType::CellTemporary) {
                cell = Some(self.set.to_global(p, gr.header.label_form_id()));
            }
            es = &gr.entries;
        }
        cell
    }
}
