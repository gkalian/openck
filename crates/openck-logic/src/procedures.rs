//! The procedure tree of a package template and what describes its inputs (docs/formats/logic.md): the tail of
//! [`Package`] after `XNAM`. Branches lie parent first, a branch says how many children follow it.

use openck_esp::Field;

use crate::package::{Input, Package};
use crate::{Error, Result, field, u32_at};

/// An input that a procedure leaves open.
pub const UNBOUND: u8 = 255;

/// Kinds of branches with children.
pub const COMPOSITE: [&str; 4] = ["Sequence", "Stacked", "Simultaneous", "Random"];

/// Bits of a composite branch.
pub mod branch_flag {
    pub const REPEAT: u32 = 1;
    /// Only `Simultaneous` has it.
    pub const RUN_ALL: u32 = 2;
}

/// A parameter of a procedure.
#[derive(Debug, PartialEq, Eq)]
pub struct Param {
    pub name: &'static str,
    /// Letters of the kinds of inputs it takes, see [`Param::takes`]; the first is the usual one.
    kinds: &'static str,
    /// The CK makes no input for it and leaves it open.
    pub optional: bool,
}

const KINDS: [(char, &str); 8] = [
    ('L', "Location"),
    ('R', "SingleRef"),
    ('O', "ObjectList"),
    ('S', "TargetSelector"),
    ('D', "Topic"),
    ('B', "Bool"),
    ('I', "Int"),
    ('F', "Float"),
];

/// All kinds of inputs.
pub fn input_kinds() -> impl Iterator<Item = &'static str> {
    KINDS.iter().map(|k| k.1)
}

impl Param {
    pub fn takes(&self, kind: &str) -> bool {
        KINDS.iter().any(|k| k.1 == kind && self.kinds.contains(k.0))
    }

    /// The kind of a new input for it.
    pub fn kind(&self) -> &'static str {
        KINDS.iter().find(|k| self.kinds.starts_with(k.0)).map_or("Bool", |k| k.1)
    }
}

const fn p(name: &'static str, kinds: &'static str) -> Param {
    Param { name, kinds, optional: false }
}

const fn o(name: &'static str, kinds: &'static str) -> Param {
    Param { name, kinds, optional: true }
}

/// Procedures with their parameters: the order, the names, the kinds and what must be there are the CK's. `Pursue`,
/// which no template uses, is not here.
#[rustfmt::skip]
pub static PROCEDURES: &[(&str, &[Param])] = &[
    ("Acquire", &[p("Target", "RO"), o("NumToAcquire", "I"), o("AllowStealing", "B"), o("AllowPickpocketing", "B"), o("AllowKilling", "B")]),
    ("Activate", &[p("Target", "RO"), p("NumToActivate", "I")]),
    ("DialogueActivate", &[p("Target", "RO"), p("Location", "LRO"), p("LookAtTarget", "B")]),
    ("Eat", &[o("FoodType", "S"), o("CreateFakeFood", "B")]),
    ("Escort", &[p("EscortedActor(s)", "OR"), p("NumberToEscort", "I"), p("Destination", "LRO"), p("EscortWaitDist", "F"), p("FollowMinDist", "F"), p("FollowMaxDist", "F"), o("RideHorseIfPossible", "B"), o("PreferPreferredPath", "B"), o("RunIfBehindDist", "F")]),
    ("Find", &[p("SearchLocation", "LRO"), p("TargetSelector", "S"), o("ObjectList", "O"), o("SearchOwnInventory", "B"), o("RandomizeList", "B")]),
    ("Flee", &[o("FleeFrom", "OR"), o("FleeTo", "LRO"), p("UseDynamicGoalInstead", "B"), p("GoalRadius", "F"), p("AvoidNodeRadius", "F"), p("FleeDist", "F"), o("RideHorseIfPossible", "B"), o("ForgetDeadThreats", "B"), o("Quiet", "B"), o("CountsAsIsFleeing", "B")]),
    ("FlightGrab", &[p("Target", "RO"), p("DisableCollisionChecks", "B")]),
    ("Follow", &[p("Target", "RO"), p("MinRadius", "F"), p("MaxRadius", "F"), o("GoToLeadersGoal", "B"), o("RideHorseIfPossible", "B"), o("NeedLOS", "B")]),
    ("FollowTo", &[p("Target", "RO"), o("EndLocation", "RLO"), p("MinRadius", "F"), p("MaxRadius", "F"), p("GoToLeadersGoal", "B"), o("RideHorseIfPossible", "B"), o("NeedLOS", "B")]),
    ("ForceGreet", &[p("Topic", "D"), p("NpcWaitLocation", "LRO"), p("TargetTriggerLocation", "LRO")]),
    ("Guard", &[p("RestrictedArea", "LRO"), o("SuspiciousOf", "S"), o("WarnOnlyRadius", "F"), o("ImmediateAttackRadius", "F")]),
    ("HoldPosition", &[p("Location", "LRO")]),
    ("Hover", &[p("TargetLocation", "LRO"), p("Height", "F")]),
    ("KeepAnEyeOn", &[o("TargetToObserve", "RO"), p("ObservationArea", "LRO"), o("EndPursuitArea", "LRO")]),
    ("LockDoors", &[p("Location", "LRO"), o("WarnBeforeLocking", "B")]),
    ("Orbit", &[p("TargetLocation", "LRO"), p("InnerRadius", "F"), p("OuterRadius", "F"), p("Height", "F")]),
    ("Patrol", &[p("PathStart", "RO"), p("PointRadius", "F"), p("Repeatable", "B"), o("StartAtNearestPoint", "B"), o("RideHorseIfPossible", "B"), o("StaticPathing", "B")]),
    ("Sandbox", &[p("Location", "LRO"), p("AllowEating", "B"), p("AllowSleeping", "B"), p("AllowConversation", "B"), p("AllowIdleMarkers", "B"), p("AllowSitting", "B"), p("AllowWandering", "B"), o("WanderPreferredPath", "B"), o("Energy", "F"), o("AllowSpecialFurniture", "B"), o("MinWanderDistance", "F")]),
    ("Say", &[p("Topic", "D"), o("Target", "RO"), p("FinishSpeaking", "B"), p("LookAtTarget", "B"), p("ForceSubtitle", "B")]),
    ("Shout", &[p("Location", "LRO"), p("Shout", "S"), p("Target", "RO"), p("HoldWhenBlocked", "B"), o("JustHeadtrack", "B")]),
    ("Sit", &[p("Target", "RO")]),
    ("Sleep", &[p("Target", "RO")]),
    ("Travel", &[p("Destination", "LRO"), o("RideHorseIfPossible", "B"), o("PreferPreferredPath", "B")]),
    ("UnlockDoors", &[p("Location", "LRO")]),
    ("UseIdleMarker", &[p("Marker", "RO")]),
    ("UseMagic", &[p("Location", "LRO"), p("Spell", "S"), p("Target", "RO"), p("HoldWhenBlocked", "B"), p("CastTimeMin", "F"), p("CastTimeMax", "F"), p("CooldownTimeMin", "F"), p("CooldownTimeMax", "F"), p("NumToCastMin", "I"), p("NumToCastMax", "I"), o("DualCast", "B")]),
    ("UseWeapon", &[p("Location", "LRO"), p("Weapon", "S"), p("Target", "RO"), p("AlwaysHit", "B"), p("RepeatFire", "B"), p("VolleyFire", "B"), p("CrouchReload", "B"), p("DoNoDamage", "B"), p("HoldWhenBlocked", "B"), p("VolleyWaitMin", "F"), p("VolleyWaitMax", "F"), p("VolleysPerBurst", "I"), p("VolleyShotsMin", "I"), p("VolleyShotsMax", "I"), o("AllowCombatStart", "B"), o("AimWithoutFiring", "B"), o("AlwaysPowerAttack", "B"), o("DoHeadtracking", "B"), o("BlockPercent", "F")]),
    ("Wait", &[p("ActualSeconds", "F"), p("StopMovement", "B")]),
    ("Wander", &[p("Location", "LRO"), p("Preferred Path Only", "B"), o("RideHorseIfPossible", "B"), o("MinimumDistance", "F")]),
];

pub fn params(procedure: &str) -> &'static [Param] {
    PROCEDURES.iter().find(|p| p.0 == procedure).map_or(&[], |p| p.1)
}

/// What a branch does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// So many children follow, with [`branch_flag`]s.
    Composite { children: u32, flags: u32 },
    Procedure {
        name: String,
        /// Success Completes Package; `None` if the subrecord is not there.
        completes: Option<u32>,
        /// Numbers of the inputs by parameter, [`UNBOUND`] for none.
        inputs: Vec<u8>,
        /// Flag Overrides (`PFO2`, `PFOR`) as they are.
        overrides: Vec<Field>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// `Procedure` or one of [`COMPOSITE`].
    pub kind: String,
    /// `CITC` and the conditions.
    pub conditions: Vec<Field>,
    pub body: Body,
}

impl Branch {
    pub fn composite(kind: &str) -> Branch {
        Branch { kind: kind.into(), conditions: vec![field(b"CITC", [0; 4])], body: Body::Composite { children: 0, flags: 0 } }
    }

    pub fn procedure(name: &str, inputs: Vec<u8>) -> Branch {
        let body = Body::Procedure { name: name.into(), completes: Some(0), inputs, overrides: Vec::new() };
        Branch { kind: "Procedure".into(), conditions: vec![field(b"CITC", [0; 4])], body }
    }

    fn children(&self) -> usize {
        match self.body {
            Body::Composite { children, .. } => children as usize,
            Body::Procedure { .. } => 0,
        }
    }
}

/// The name of an input. Names of inputs that are gone stay in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Def {
    pub id: u8,
    pub name: Vec<u8>,
    pub public: Option<bool>,
}

/// The tail of a template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    /// The number of the next new input (`XNAM`).
    pub next: u8,
    /// Parent first.
    pub branches: Vec<Branch>,
    /// By number.
    pub defs: Vec<Def>,
    /// Events and the rest.
    pub rest: Vec<Field>,
}

fn text(f: &Field) -> Vec<u8> {
    f.data.strip_suffix(&[0]).unwrap_or(&f.data).to_vec()
}

fn zero(mut b: Vec<u8>) -> Vec<u8> {
    b.push(0);
    b
}

/// The place of a branch beside another one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Carry {
    Before,
    After,
    Into,
}

impl Tree {
    pub fn read(tail: &[Field]) -> Result<Tree> {
        let mut it = tail.iter().peekable();
        let next = match it.next() {
            Some(f) if f.sig.0 == *b"XNAM" && f.data.len() == 1 => f.data[0],
            Some(f) => return Err(Error::Order(f.sig)),
            None => return Err(Error::Order(field(b"XNAM", []).sig)),
        };
        let mut branches = Vec::new();
        while let Some(f) = it.next_if(|f| f.sig.0 == *b"ANAM") {
            let kind = String::from_utf8_lossy(&text(f)).to_string();
            let mut conditions = Vec::new();
            while let Some(c) = it.next_if(|f| matches!(&f.sig.0, b"CITC" | b"CTDA" | b"CIS1" | b"CIS2")) {
                conditions.push(c.clone());
            }
            let f = it.next().ok_or(Error::Order(f.sig))?;
            let body = match &f.sig.0 {
                b"PRCB" if f.data.len() == 8 => {
                    Body::Composite { children: u32_at(&f.data, 0).unwrap_or(0), flags: u32_at(&f.data, 4).unwrap_or(0) }
                }
                b"PNAM" => {
                    let completes = match it.next_if(|f| f.sig.0 == *b"FNAM") {
                        Some(f) => Some(u32_at(&f.data, 0).filter(|_| f.data.len() == 4).ok_or(Error::Size(f.sig, f.data.len()))?),
                        None => None,
                    };
                    let mut inputs = Vec::new();
                    while let Some(f) = it.next_if(|f| f.sig.0 == *b"PKC2" && f.data.len() == 1) {
                        inputs.push(f.data[0]);
                    }
                    let mut overrides = Vec::new();
                    while let Some(f) = it.next_if(|f| matches!(&f.sig.0, b"PFO2" | b"PFOR")) {
                        overrides.push(f.clone());
                    }
                    Body::Procedure { name: String::from_utf8_lossy(&text(f)).to_string(), completes, inputs, overrides }
                }
                _ => return Err(Error::Order(f.sig)),
            };
            branches.push(Branch { kind, conditions, body });
        }
        let mut defs = Vec::new();
        while let Some(f) = it.next_if(|f| f.sig.0 == *b"UNAM" && f.data.len() == 1) {
            let name = it.next_if(|f| f.sig.0 == *b"BNAM").ok_or(Error::Order(f.sig))?;
            let public = it.next_if(|f| f.sig.0 == *b"PNAM" && f.data.len() == 4).map(|f| u32_at(&f.data, 0) == Some(1));
            defs.push(Def { id: f.data[0], name: text(name), public });
        }
        let t = Tree { next, branches, defs, rest: it.cloned().collect() };
        if !t.branches.is_empty() && t.end(0) != Some(t.branches.len()) {
            return Err(Error::Tree);
        }
        Ok(t)
    }

    pub fn encode(&self) -> Vec<Field> {
        let mut out = vec![field(b"XNAM", [self.next])];
        for b in &self.branches {
            out.push(field(b"ANAM", zero(b.kind.clone().into_bytes())));
            out.extend(b.conditions.iter().cloned());
            match &b.body {
                Body::Composite { children, flags } => {
                    out.push(field(b"PRCB", [children.to_le_bytes(), flags.to_le_bytes()].concat()));
                }
                Body::Procedure { name, completes, inputs, overrides } => {
                    out.push(field(b"PNAM", zero(name.clone().into_bytes())));
                    out.extend(completes.map(|x| field(b"FNAM", x.to_le_bytes())));
                    out.extend(inputs.iter().map(|&x| field(b"PKC2", [x])));
                    out.extend(overrides.iter().cloned());
                }
            }
        }
        for d in &self.defs {
            out.push(field(b"UNAM", [d.id]));
            out.push(field(b"BNAM", zero(d.name.clone())));
            out.extend(d.public.map(|x| field(b"PNAM", u32::from(x).to_le_bytes())));
        }
        out.extend(self.rest.iter().cloned());
        out
    }

    /// The index after the last branch under `i`; `None` if children are missing.
    pub fn end(&self, i: usize) -> Option<usize> {
        // How many branches are still to come.
        let mut left = 1usize;
        let mut at = i;
        while left > 0 {
            left = left - 1 + self.branches.get(at)?.children();
            at += 1;
        }
        Some(at)
    }

    /// The parent and the depth of every branch.
    pub fn parents(&self) -> Vec<(Option<usize>, usize)> {
        let mut open: Vec<(usize, usize)> = Vec::new();
        let mut out = Vec::new();
        for (i, b) in self.branches.iter().enumerate() {
            while open.last().is_some_and(|x| x.1 == 0) {
                open.pop();
            }
            out.push((open.last().map(|x| x.0), open.len()));
            if let Some(x) = open.last_mut() {
                x.1 -= 1;
            }
            open.push((i, b.children()));
        }
        out
    }

    fn parent(&self, i: usize) -> Option<usize> {
        self.parents().get(i)?.0
    }

    fn siblings(&self, i: usize) -> Vec<usize> {
        let p = self.parents();
        (0..p.len()).filter(|&k| p[k].0 == p[i].0).collect()
    }

    fn count(&mut self, i: Option<usize>, by: i32) {
        if let Some(Body::Composite { children, .. }) = i.map(|i| &mut self.branches[i].body) {
            *children = children.saturating_add_signed(by);
        }
    }

    /// Put a branch as the last child of `parent`, or as the root of an empty tree; `None` if it cannot lie there.
    pub fn add(&mut self, parent: Option<usize>, b: Branch) -> Option<usize> {
        let at = match parent {
            None if self.branches.is_empty() => 0,
            Some(p) if matches!(self.branches.get(p)?.body, Body::Composite { .. }) => self.end(p)?,
            _ => return None,
        };
        self.branches.insert(at, b);
        self.count(parent, 1);
        Some(at)
    }

    /// Remove a branch with everything under it.
    pub fn remove(&mut self, i: usize) {
        if let Some(e) = self.end(i) {
            let p = self.parent(i);
            self.branches.drain(i..e);
            self.count(p, -1);
        }
    }

    /// Swap with the sibling before (or after); the new index.
    pub fn shift(&mut self, i: usize, down: bool) -> Option<usize> {
        let s = self.siblings(i);
        let k = s.iter().position(|&x| x == i)?;
        let (a, b) = if down { (i, *s.get(k + 1)?) } else { (*s.get(k.checked_sub(1)?)?, i) };
        let e = self.end(b)?;
        self.branches[a..e].rotate_left(b - a);
        Some(if down { a + (e - b) } else { a })
    }

    /// Into the branch before it, as its last child; the index stays.
    pub fn into_previous(&mut self, i: usize) -> Option<usize> {
        let s = self.siblings(i);
        let to = s[s.iter().position(|&x| x == i)?.checked_sub(1)?];
        if !matches!(self.branches[to].body, Body::Composite { .. }) {
            return None;
        }
        let p = self.parent(i);
        self.count(p, -1);
        self.count(Some(to), 1);
        Some(i)
    }

    /// Out of its parent, to the place after it; the new index.
    pub fn out(&mut self, i: usize) -> Option<usize> {
        let p = self.parent(i)?;
        let up = self.parent(p)?;
        let (e, end) = (self.end(i)?, self.end(p)?);
        self.branches[i..end].rotate_left(e - i);
        self.count(Some(p), -1);
        self.count(Some(up), 1);
        Some(end - (e - i))
    }

    /// Take a branch with everything under it to another one: before it, after it, or into it as the last. `None` if it
    /// cannot lie there: the root stays the root, a procedure holds nothing, a branch does not go into itself.
    pub fn carry(&mut self, i: usize, to: usize, place: Carry) -> Option<usize> {
        let (p, e) = (self.parent(i)?, self.end(i)?);
        let parent = match place {
            Carry::Into => to,
            _ => self.parent(to)?,
        };
        if (i..e).contains(&to) || !matches!(self.branches[parent].body, Body::Composite { .. }) {
            return None;
        }
        let block: Vec<Branch> = self.branches.drain(i..e).collect();
        self.count(Some(p), -1);
        let now = |x: usize| if x >= e { x - block.len() } else { x };
        let at = if place == Carry::Before { now(to) } else { self.end(now(to))? };
        self.count(Some(now(parent)), 1);
        self.branches.splice(at..at, block);
        Some(at)
    }

    pub fn def(&self, id: u8) -> Option<&Def> {
        self.defs.iter().find(|d| d.id == id)
    }
}

impl Package {
    pub fn tree(&self) -> Result<Tree> {
        Tree::read(&self.tail)
    }

    pub fn set_tree(&mut self, t: &Tree) {
        self.tail = t.encode();
    }

    /// Add an input to a template; its number. The name goes among the others by number.
    pub fn add_input(&mut self, t: &mut Tree, kind: &str, name: &[u8], public: bool) -> Result<u8> {
        // The counter goes past the numbers in use and starts anew after the last one, as in the CK.
        let after = |x: u8| if x >= UNBOUND - 1 { 0 } else { x + 1 };
        let start = if t.next == UNBOUND { 0 } else { t.next };
        let used = |id: &u8| self.inputs.iter().any(|i| i.id == Some(*id));
        let id = std::iter::successors(Some(start), |x| Some(after(*x))).take(usize::from(UNBOUND)).find(|x| !used(x));
        let id = id.ok_or(Error::Full)?;
        t.next = after(id);
        // The name of an input that is gone.
        t.defs.retain(|d| d.id != id);
        self.push_input(Input { id: Some(id), kind: kind.into(), data: default_data(kind)? });
        let at = t.defs.partition_point(|d| d.id < id);
        t.defs.insert(at, Def { id, name: name.to_vec(), public: Some(public) });
        Ok(id)
    }

    /// Remove an input; procedures that take it are left open. Its name stays, as in the files of the CK.
    pub fn remove_input(&mut self, t: &mut Tree, id: u8) {
        self.drop_input(id);
        for b in &mut t.branches {
            if let Body::Procedure { inputs, .. } = &mut b.body {
                inputs.iter_mut().filter(|x| **x == id).for_each(|x| *x = UNBOUND);
            }
        }
    }

    /// Inputs for a new procedure, as the CK gives them: what may stay open stays open; for the rest with `reuse` the
    /// input with the name of the parameter, else the first one it takes, else a new one.
    pub fn bind(&mut self, t: &mut Tree, procedure: &str, reuse: bool) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        for p in params(procedure) {
            if p.optional {
                out.push(UNBOUND);
                continue;
            }
            let fit = || self.inputs.iter().filter(|i| p.takes(&i.kind)).filter_map(|i| i.id);
            let named = |id: &u8| t.def(*id).is_some_and(|d| d.name.eq_ignore_ascii_case(p.name.as_bytes()));
            let there = fit().find(named).or_else(|| fit().next());
            out.push(match there.filter(|_| reuse) {
                Some(id) => id,
                None => self.add_input(t, p.kind(), p.name.as_bytes(), true)?,
            });
        }
        Ok(out)
    }
}

/// The value of a new input, as the CK makes it.
pub fn default_data(kind: &str) -> Result<Vec<Field>> {
    let three = |k: u32| [k.to_le_bytes(), [0; 4], [0; 4]].concat();
    Ok(vec![match kind {
        "Bool" => field(b"CNAM", [0]),
        "Int" | "Float" | "ObjectList" => field(b"CNAM", [0; 4]),
        // Near Editor Location.
        "Location" => field(b"PLDT", three(3)),
        // Object Type, None.
        "SingleRef" | "TargetSelector" => field(b"PTDA", three(2)),
        "Topic" => field(b"PDTO", [0; 8]),
        _ => return Err(Error::Kind(kind.into())),
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(t: &Tree) -> String {
        let d = t.parents();
        t.branches.iter().zip(d).map(|(b, d)| format!("{}{} ", d.1, b.kind)).collect()
    }

    #[test]
    fn inputs_of_a_new_procedure() {
        let mut p = Package::read(&[field(b"PKCU", [0; 12]), field(b"XNAM", [253])]).unwrap();
        let mut t = p.tree().unwrap();
        // Only the destination must be there; the counter starts anew after 254.
        assert_eq!(p.bind(&mut t, "Travel", true).unwrap(), [253, UNBOUND, UNBOUND]);
        assert_eq!(p.bind(&mut t, "Guard", false).unwrap(), [254, UNBOUND, UNBOUND, UNBOUND]);
        assert_eq!((t.next, p.bind(&mut t, "Sit", true).unwrap()), (0, vec![0]));
        assert_eq!((t.next, p.inputs[2].kind.as_str()), (1, "SingleRef"));
        // By name first (Location 254 is not there, so the first that fits), with `reuse` only.
        assert_eq!(p.bind(&mut t, "HoldPosition", true).unwrap(), [253]);
        t.defs.iter_mut().find(|d| d.id == 254).unwrap().name = b"location".to_vec();
        assert_eq!(p.bind(&mut t, "HoldPosition", true).unwrap(), [254]);
        assert_eq!(p.bind(&mut t, "HoldPosition", false).unwrap(), [1]);
        // The number of an input that is gone is not given again until the counter comes to it.
        p.remove_input(&mut t, 1);
        assert_eq!(p.bind(&mut t, "Sleep", false).unwrap(), [2]);
    }

    #[test]
    fn carried() {
        let leaf = |n: &str| Branch::procedure(n, vec![]);
        let mut t = Tree { next: 0, branches: Vec::new(), defs: Vec::new(), rest: Vec::new() };
        t.add(None, Branch::composite("Sequence"));
        t.add(Some(0), leaf("a"));
        let b = t.add(Some(0), Branch::composite("Stacked")).unwrap();
        t.add(Some(b), leaf("c"));
        t.add(Some(b), leaf("d"));
        t.add(Some(0), leaf("e"));
        let show = |t: &Tree| -> String {
            let name = |b: &Branch| if let Body::Procedure { name, .. } = &b.body { name.clone() } else { b.kind[..2].to_string() };
            t.branches.iter().zip(t.parents()).map(|(b, p)| format!("{}{} ", name(b), p.1)).collect()
        };
        assert_eq!(show(&t), "Se0 a1 St1 c2 d2 e1 ");
        let was = t.clone();
        for (i, to, place, want, at) in [
            (1, 2, Carry::After, "Se0 St1 c2 d2 a1 e1 ", 4),
            (1, 2, Carry::Into, "Se0 St1 c2 d2 a2 e1 ", 4),
            (5, 1, Carry::Before, "Se0 e1 a1 St1 c2 d2 ", 1),
            (5, 3, Carry::After, "Se0 a1 St1 c2 e2 d2 ", 4),
            (2, 1, Carry::Before, "Se0 St1 c2 d2 a1 e1 ", 1),
            (2, 5, Carry::After, "Se0 a1 e1 St1 c2 d2 ", 3),
            (4, 0, Carry::Into, "Se0 a1 St1 c2 e1 d1 ", 5),
        ] {
            let mut t = was.clone();
            assert_eq!(t.carry(i, to, place), Some(at), "{want}");
            assert_eq!(show(&t), want);
            assert_eq!(t.end(0), Some(6));
        }
        for (i, to, place) in [(0, 1, Carry::After), (2, 3, Carry::Before), (2, 2, Carry::Into), (1, 5, Carry::Into), (1, 0, Carry::After)] {
            let mut t = was.clone();
            assert_eq!(t.carry(i, to, place), None);
            assert_eq!(show(&t), show(&was));
        }
    }

    #[test]
    fn moves() {
        let mut t = Tree { next: 0, branches: Vec::new(), defs: Vec::new(), rest: Vec::new() };
        assert_eq!(t.add(None, Branch::composite("Sequence")), Some(0));
        assert_eq!(t.add(None, Branch::composite("Random")), None);
        assert_eq!(t.add(Some(0), Branch::composite("Stacked")), Some(1));
        assert_eq!(t.add(Some(1), Branch::procedure("Sit", vec![UNBOUND])), Some(2));
        assert_eq!(t.add(Some(2), Branch::composite("Random")), None);
        assert_eq!(t.add(Some(0), Branch::composite("Random")), Some(3));
        assert_eq!(names(&t), "0Sequence 1Stacked 2Procedure 1Random ");
        assert_eq!(t.shift(1, true), Some(2));
        assert_eq!(names(&t), "0Sequence 1Random 1Stacked 2Procedure ");
        assert_eq!(t.shift(2, true), None);
        assert_eq!(t.into_previous(2), Some(2));
        assert_eq!(names(&t), "0Sequence 1Random 2Stacked 3Procedure ");
        assert_eq!(t.out(3), Some(3));
        assert_eq!(names(&t), "0Sequence 1Random 2Stacked 2Procedure ");
        assert_eq!(t.shift(3, false), Some(2));
        assert_eq!(t.out(2), Some(3));
        assert_eq!(names(&t), "0Sequence 1Random 2Stacked 1Procedure ");
        assert_eq!(t.out(0), None);
        assert_eq!(t.out(1), None);
        assert_eq!(Tree::read(&t.encode()).unwrap(), t);
        t.remove(1);
        assert_eq!(names(&t), "0Sequence 1Procedure ");
        t.remove(0);
        assert!(t.branches.is_empty());
    }
}
