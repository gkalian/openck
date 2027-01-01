//! What saving the window of a reference does besides writing its fields: the door on the other side, the cell of the
//! new place, what others start pointing at (docs/ck/form-windows.md#ссылка).

use openck_esp::{FormId, Sig};
use openck_lang::{pick, tr};
use openck_mesh::nif::Nif;
use openck_model::Path;
use openck_plugins::GlobalId;
use openck_world::{CellKind, Transform};
use std::collections::BTreeSet;

use crate::batch::{bytes_at, elements, list, push, set, sub};
use crate::folders::{find, u32_at};
use crate::place::ref_cell;
use crate::{Form, ModelRef, Result, Session, is_placed, other};

/// A teleport: the door on the other side, the place one arrives at there and "No alarm".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Teleport {
    pub door: Option<GlobalId>,
    pub at: Transform,
    pub flags: u32,
}

impl Form {
    /// The teleport of a door as the form has it now.
    pub fn teleport(&self) -> Option<Teleport> {
        let d = self.bytes(b"XTEL")?;
        let door = u32_at(&d, 0).filter(|x| *x != 0).map(GlobalId);
        Some(Teleport { door, at: Transform::from_fields(d.get(4..28), None), flags: u32_at(&d, 28).unwrap_or(0) })
    }

    pub fn set_teleport(&mut self, t: Option<Teleport>) -> Result<()> {
        let data = t.map(|t| {
            let mut d = t.door.map_or(0, |g| g.0).to_le_bytes().to_vec();
            d.extend(t.at.data_bytes());
            d.extend(t.flags.to_le_bytes());
            d
        });
        set(self, b"XTEL", data.as_deref())
    }

    /// Where the reference stands.
    pub fn place(&self) -> Transform {
        Transform::from_fields(self.bytes(b"DATA").as_deref(), self.bytes(b"XSCL").as_deref())
    }
}

/// What references say about another one; the window of that other one shows them as a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The water reflects them.
    Reflection,
    /// Lights that light the water.
    Light,
    /// What stands in a multibound.
    Bound,
}

impl Hold {
    /// The places in the form that point at `g`.
    fn found(self, form: &Form, g: GlobalId) -> Vec<Path> {
        let here = |p: &Path| bytes_at(form, p).ok().flatten().is_some_and(|d| d.starts_with(&g.0.to_le_bytes()));
        let sig = match self {
            Hold::Bound => return sub(form.value.def, b"XMBR").into_iter().filter(here).collect(),
            Hold::Reflection => b"XPWR",
            Hold::Light => b"XLTW",
        };
        let all = list(form.value.def, sig).and_then(|l| elements(form, &l).ok()).unwrap_or_default();
        all.into_iter().map(|x| x.0).filter(here).collect()
    }
}

/// The marker still stands where the door does: position and angles.
fn unmoved(marker: &Transform, door: &Transform) -> bool {
    marker.pos == door.pos && marker.rot == door.rot
}

impl Session {
    /// Lead the teleport of a door to another one. The place of arrival goes over to the new door unless the user had
    /// moved it away from the old one, as in the CK. A door that already leads elsewhere is refused.
    pub fn lead_to(&mut self, form: &mut Form, door: Option<GlobalId>) -> Result<()> {
        self.build_world()?;
        let was = form.teleport();
        let Some(g) = door else {
            let at = was.map_or(Transform { pos: [0.0; 3], rot: [0.0; 3], scale: 1.0 }, |t| t.at);
            return form.set_teleport(Some(Teleport { door: None, at, flags: was.map_or(0, |t| t.flags) }));
        };
        if let Some(why) = self.no_teleport(form.form, g) {
            return other(why);
        }
        let place = |g: GlobalId| self.world.as_ref().and_then(|w| w.refs.get(&g)).map(|r| r.transform);
        let new = place(g).unwrap_or_else(|| form.place());
        let kept = was.and_then(|t| Some((t.at, place(t.door?)?))).filter(|(at, d)| !unmoved(at, d)).map(|x| x.0);
        form.set_teleport(Some(Teleport { door, at: kept.unwrap_or(new), flags: was.map_or(0, |t| t.flags) }))
    }

    /// Whether doors of this base lead to a random one of several places.
    pub fn leads_anywhere(&self, base: GlobalId) -> bool {
        self.set.winner(base).is_some_and(|(_, r)| &r.sig().0 == b"DOOR" && r.fields().is_ok_and(|f| find(&f, b"TNAM").is_some()))
    }

    fn is_random_door(&self, g: GlobalId) -> bool {
        self.world.as_ref().and_then(|w| w.refs.get(&g)?.base).is_some_and(|b| self.leads_anywhere(b))
    }

    /// The cell a reference stands in, a persistent one out of doors too.
    pub fn stands_in(&self, g: GlobalId) -> Option<GlobalId> {
        let w = self.world.as_ref()?;
        let r = w.refs.get(&g)?;
        Some(w.shown_cell(r).unwrap_or(r.cell))
    }

    /// Why a door cannot be the other side of `of`.
    pub fn no_teleport(&self, of: GlobalId, door: GlobalId) -> Option<String> {
        if of == door {
            return Some(pick("a door cannot lead to itself", "дверь не может вести сама в себя").into());
        }
        if self.base_sig(door).is_none_or(|t| &t.0 != b"DOOR") {
            return Some(tr!("{} is not a door", "{} — не дверь", self.describe(door)));
        }
        if self.is_random_door(door) {
            return Some(tr!("door {} leads to a random place",
                "дверь {} ведёт в случайное место", self.describe(door)));
        }
        let to = self.open_form(door).ok()?.teleport()?.door?;
        (to != of).then(|| tr!("door {} already has a teleport",
            "у двери {} уже есть телепорт", self.describe(door)))
    }

    /// What both doors of a teleport have, though one of them is enough: the CK takes it off the other side when the
    /// window is saved.
    pub fn door_conflicts(&self, form: &Form) -> Vec<&'static str> {
        let Some(other) = form.teleport().and_then(|t| t.door).and_then(|g| self.open_form(g).ok()) else { return Vec::new() };
        let both = |sig| form.bytes(sig).is_some() && other.bytes(sig).is_some();
        [(b"XLOC", "Lock"), (b"XOWN", "Ownership")].into_iter().filter(|x| both(x.0)).map(|x| x.1).collect()
    }

    /// The marker that stands by a door for whoever comes from the other side: that other door, in whose teleport the
    /// place is written, and the place.
    pub fn arrival(&self, door: GlobalId) -> Option<(GlobalId, Transform)> {
        let from = self.open_form(door).ok()?.teleport()?.door?;
        let t = self.open_form(from).ok()?.teleport()?;
        (t.door == Some(door)).then_some((from, t.at))
    }

    /// The model of such a marker.
    pub fn arrival_model() -> ModelRef {
        ModelRef::file("MarkerTeleport.nif")
    }

    /// Set the transforms of references, as [`Session::move_refs`], and the places of arrival of teleports, given by the
    /// door that has the teleport, in one undo step.
    pub fn move_with_arrivals(&mut self, moves: &[(GlobalId, Transform)], arrivals: &[(GlobalId, Transform)]) -> Result<bool> {
        if arrivals.is_empty() {
            return self.move_refs(moves);
        }
        self.build_world()?;
        let w = self.world.as_ref().unwrap();
        let moves: Vec<_> = moves.iter().copied().filter(|(g, t)| w.refs.get(g).is_none_or(|r| r.transform != *t)).collect();
        let mut forms = Vec::new();
        for (g, t) in arrivals {
            let mut f = self.open_form(*g)?;
            let Some(old) = f.teleport() else { return other(tr!("door {} has no teleport",
                "у двери {} нет телепорта", self.describe(*g))) };
            f.set_teleport(Some(Teleport { at: *t, ..old }))?;
            if f.is_changed() {
                forms.push(f);
            }
        }
        if moves.is_empty() && forms.is_empty() {
            return Ok(false);
        }
        self.placing(pick("Move References", "Перемещение ссылок"), |s| {
            for f in &forms {
                s.apply_items(f)?;
                s.reread(&[f.form])?;
            }
            if moves.is_empty() { Ok(()) } else { s.move_all(&moves) }
        })?;
        Ok(true)
    }

    /// Write an edited reference inside an open step. The world must be built.
    pub(crate) fn apply_reference(&mut self, form: &Form) -> Result<()> {
        let g = form.form;
        let mut form = form.clone();
        // A teleport to nowhere is none, and a door that leads to a random place has none of its own.
        let random = form.link(b"NAME").is_some_and(|b| self.leads_anywhere(b));
        if form.teleport().is_some_and(|t| t.door.is_none() || random) {
            form.set_teleport(None)?;
        }
        if let Some(mut d) = form.bytes(b"XPRM") {
            crate::primitives::round_sphere(&mut d);
            if form.bytes(b"XPRM").as_deref() != Some(&d[..]) {
                form.set_bytes(b"XPRM", Some(&d))?;
            }
        }
        let was = Form { value: form.original.clone(), ..form.clone() };
        let (old, new) = (was.teleport().and_then(|t| t.door), form.teleport().and_then(|t| t.door));
        let nav = if old.is_some() && old != new { Self::free_door(&mut form)? } else { None };
        self.apply_items(&form)?;
        self.reread(&[g])?;
        if let Some(n) = nav {
            self.nav_forget_door(n, g)?;
        }
        if let Some(d) = old.filter(|d| old != new && *d != g) {
            // The other side may lead elsewhere by now; then it is not ours.
            if let Ok(f) = self.open_form(d)
                && f.teleport().and_then(|t| t.door) == Some(g)
            {
                self.free_side(f)?;
            }
        }
        let shared = |sig| form.bytes(sig) != was.bytes(sig);
        if let Some(d) = new.filter(|d| *d != g && (old != new || shared(b"XLOC") || shared(b"XOWN"))) {
            self.other_side(&form, d)?;
        }
        self.follow(&was, &form)
    }

    /// The door on the other side leads back, and what both have is left to the one that was saved.
    fn other_side(&mut self, form: &Form, door: GlobalId) -> Result<()> {
        let g = form.form;
        if let Some(why) = self.no_teleport(g, door) {
            return other(why);
        }
        let mut f = self.open_form(door)?;
        if f.teleport().is_none_or(|t| t.door != Some(g)) {
            f.set_teleport(Some(Teleport { door: Some(g), at: form.place(), flags: 0 }))?;
        }
        if form.bytes(b"XLOC").is_some() {
            set(&mut f, b"XLOC", None)?;
        }
        if form.bytes(b"XOWN").is_some() {
            set(&mut f, b"XOWN", None)?;
            set(&mut f, b"XRNK", None)?;
        }
        if f.is_changed() {
            self.apply_items(&f)?;
            self.reread(&[door])?;
        }
        self.make_persistent(g)?;
        self.make_persistent(door)
    }

    /// Doors that led to those being deleted lead nowhere: the CK deletes the marker of such a teleport with the door.
    pub(crate) fn free_other_doors(&mut self, gone: &BTreeSet<GlobalId>) -> Result<()> {
        for &g in gone {
            if self.base_sig(g).is_none_or(|t| &t.0 != b"DOOR") {
                continue;
            }
            let Some(d) = self.open_form(g).ok().and_then(|f| f.teleport()?.door).filter(|d| !gone.contains(d)) else { continue };
            // One that only a later plugin has cannot be changed from here.
            if self.base_version(d).is_none() {
                continue;
            }
            if let Ok(f) = self.open_form(d)
                && f.teleport().and_then(|t| t.door) == Some(g)
            {
                self.free_side(f)?;
            }
        }
        Ok(())
    }

    /// The door leads nowhere from now on.
    fn free_side(&mut self, mut f: Form) -> Result<()> {
        f.set_teleport(None)?;
        let nav = Self::free_door(&mut f)?;
        self.apply_items(&f)?;
        self.reread(&[f.form])?;
        match nav {
            Some(n) => self.nav_forget_door(n, f.form),
            None => Ok(()),
        }
    }

    /// The references that say this about `g`, in FormID order.
    pub fn held_by(&mut self, g: GlobalId, how: Hold) -> Vec<GlobalId> {
        self.index_uses();
        let ids: Vec<GlobalId> = self.uses(g).into_iter().filter(|u| is_placed(u.sig)).map(|u| u.form).collect();
        let live = |x: &GlobalId| self.world.as_ref().and_then(|w| w.refs.get(x)).is_none_or(|r| !r.deleted);
        ids.into_iter().filter(live).filter(|x| self.open_form(*x).is_ok_and(|f| !how.found(&f, g).is_empty())).collect()
    }

    /// Let `of` say this about `g`, or no more; the list belongs to `g`, the record is that of `of`.
    pub fn hold(&mut self, g: GlobalId, how: Hold, of: GlobalId, on: bool) -> Result<bool> {
        self.build_world()?;
        let mut f = self.open_form(of)?;
        let found = how.found(&f, g);
        if found.is_empty() != on {
            return Ok(false);
        }
        if on && of == g {
            return other(pick("a reference cannot point to itself", "ссылка не может указывать на саму себя"));
        }
        let to_water = |s: &Session| if s.is_water(g) { Ok(()) } else { other(tr!("{} is not water",
            "{} — не вода", s.describe(g))) };
        match how {
            Hold::Bound if on => f.set_link(b"XMBR", Some(g))?,
            Hold::Bound => f.set_link(b"XMBR", None)?,
            _ if on => {
                to_water(self)?;
                let light = self.base_sig(of).is_some_and(|t| &t.0 == b"LIGH");
                if how == Hold::Light && !light {
                    return other(tr!("{} is not a light", "{} — не свет", self.describe(of)));
                }
                let l = list(f.value.def, if how == Hold::Light { b"XLTW" } else { b"XPWR" });
                let Some(l) = l else { return other(tr!("{} cannot be reflected in water",
                    "{} не может отражаться в воде", self.describe(of))) };
                push(&mut f, &l, &g.0.to_le_bytes())?;
            }
            _ => {
                for p in found.iter().rev() {
                    f.value.remove_member(p)?;
                }
            }
        }
        self.apply(&f)?;
        Ok(true)
    }

    /// Whether `parent` takes its state, at whatever distance, from `of`: it cannot be a parent of it then.
    pub fn parent_circle(&self, of: GlobalId, parent: GlobalId) -> bool {
        let Some(w) = &self.world else { return false };
        let mut seen = BTreeSet::new();
        let mut at = Some(parent);
        while let Some(g) = at.filter(|g| seen.insert(*g)) {
            if g == of {
                return true;
            }
            at = w.refs.get(&g).and_then(|r| r.enable_parent).map(|p| p.parent);
        }
        false
    }

    /// The leveled lists that hold nothing but things of one type, lists inside them too.
    pub fn leveled_of(&mut self, sig: Sig) -> Vec<GlobalId> {
        fn pure(s: &Session, g: GlobalId, sig: Sig, seen: &mut BTreeSet<GlobalId>) -> bool {
            // A list met before is judged where it was met.
            if !seen.insert(g) {
                return true;
            }
            let Some((p, rec)) = s.shown(g) else { return true };
            let ids: Vec<u32> = rec.fields().unwrap_or_default().iter().filter(|f| &f.sig.0 == b"LVLO").filter_map(|f| u32_at(&f.data, 4)).collect();
            ids.into_iter().filter(|x| *x != 0).map(|x| s.set.to_global(p, FormId(x))).all(|x| match s.sig_of(x) {
                Some(t) if &t.0 == b"LVLI" => pure(s, x, sig, seen),
                t => t.is_none_or(|t| t == sig),
            })
        }
        let all = self.forms_of(Sig(*b"LVLI"));
        all.into_iter().filter(|g| pure(self, *g, sig, &mut BTreeSet::new())).collect()
    }

    /// Whether the model of a form has add-on nodes, flames among them: the `BSX` flags of the file say so.
    pub fn has_addons(&self, g: GlobalId) -> bool {
        const ADDON: u32 = 0x10;
        let file = self.model_of(g).and_then(|m| self.fs.read(&m.path).ok().flatten());
        let Some(nif) = file.and_then(|b| Nif::parse(&b).ok()) else { return false };
        nif.blocks.iter().any(|b| b.type_name == "BSXFlags" && u32_at(&b.data, 4).is_some_and(|x| x & ADDON != 0))
    }

    /// The location reference type of a reference: a quest may look for it by that.
    pub fn loc_ref_type(&self, g: GlobalId) -> Option<GlobalId> {
        self.open_form(g).ok()?.link(b"XLRT")
    }

    /// A door without a teleport has no triangle of the navmesh either. Returns the navmesh, for
    /// [`Session::nav_forget_door`] once the door is written.
    fn free_door(form: &mut Form) -> Result<Option<GlobalId>> {
        let nav = form.bytes(b"XNDP").and_then(|d| Some(GlobalId(u32_at(&d, 0)?)));
        set(form, b"XNDP", None)?;
        Ok(nav)
    }

    /// What the reference points at becomes persistent, and one out of doors goes to the cell of its new place.
    fn follow(&mut self, was: &Form, form: &Form) -> Result<()> {
        let known: Vec<u32> = was.value.form_refs().iter().map(|r| r.id).collect();
        let fresh: Vec<GlobalId> = form.value.form_refs().iter().map(|r| r.id).filter(|x| !known.contains(x)).map(GlobalId).collect();
        for x in fresh {
            let w = self.world.as_ref().unwrap();
            if w.refs.get(&x).is_some_and(|r| !r.persistent && !r.deleted) && self.base_version(x).is_some() {
                self.make_persistent(x)?;
            }
        }
        let (g, t) = (form.form, form.place());
        if was.place() == t {
            return Ok(());
        }
        let w = self.world.as_ref().unwrap();
        let r = &w.refs[&g];
        let outside = matches!(w.cells.get(&r.cell).map(|c| c.kind), Some(CellKind::Exterior { .. }));
        if outside && ref_cell(w, r.cell, t.pos, false)? != r.cell {
            self.move_all(&[(g, t)])?;
        }
        Ok(())
    }

    /// Whether the form is a reference of the world, so that saving it is more than writing a record.
    pub(crate) fn is_reference(&mut self, form: &Form) -> bool {
        is_placed(form.sig) && self.build_world().is_ok_and(|w| w.refs.get(&form.form).is_some_and(|r| !r.deleted))
    }
}
