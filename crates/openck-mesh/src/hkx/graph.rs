//! The behavior graph: state machines, states, transitions, clips, docs/formats/hkx.md#граф-поведения. Other nodes only
//! by
//! name and links; their fields are not parsed.

use openck_lang::pick;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::hkx::{Error, Hkx, Result, View, behaviors};

/// Graph object number.
pub type Id = usize;

#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    /// Event; `None` means a transition only by condition.
    pub event: Option<usize>,
    pub to: i32,
    /// States of nested state machines (from and to), if the flags enable them.
    pub nested: [i32; 2],
    pub priority: i16,
    pub flags: u16,
    /// Transition blending and condition.
    pub effect: Option<Id>,
    pub condition: Option<Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub object: Id,
    pub name: String,
    pub id: i32,
    pub probability: f32,
    pub enabled: bool,
    pub generator: Option<Id>,
    pub transitions: Vec<Transition>,
    /// Events on enter and exit.
    pub enter: Vec<usize>,
    pub exit: Vec<usize>,
}

/// A clip event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trigger {
    pub time: f32,
    pub event: usize,
    /// Time is counted from the end.
    pub from_end: bool,
}

/// A graph variable drives a node field.
#[derive(Clone, Debug, PartialEq)]
pub struct Bound {
    pub member: String,
    pub variable: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Machine { start: i32, states: Vec<State>, wildcard: Vec<Transition> },
    Clip { animation: String, start: f32, speed: f32, mode: u8, triggers: Vec<Trigger> },
    /// Another behavior file.
    Reference { behavior: String },
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: Id,
    pub class: String,
    pub name: String,
    pub kind: Kind,
    pub bound: Vec<Bound>,
    /// All objects the node points to.
    pub links: Vec<Id>,
}

/// The file's graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub name: String,
    pub root: Option<Id>,
    pub events: Vec<String>,
    pub variables: Vec<String>,
    pub nodes: BTreeMap<Id, Node>,
}

/// What is wrong with the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The start state is not among the states.
    NoStart { machine: Id, start: i32 },
    /// A transition to a state that does not exist.
    NoState { machine: Id, to: i32 },
    /// An event outside the list.
    NoEvent { node: Id, event: usize },
    /// Two states with the same number.
    SameState { machine: Id, id: i32 },
    /// The state has nothing to show.
    Empty { machine: Id, state: i32 },
    NoVariable { node: Id, variable: i32 },
}

/// Nodes are `hkbNode` objects: their name and bindings are at the same place.
fn is_node(class: &str) -> bool {
    let tail = ["Generator", "Modifier", "StateMachine", "BehaviorGraph", "ModifierList", "TransitionEffect"];
    (class.starts_with("hkb") || class.starts_with("BS")) && tail.iter().any(|t| class.ends_with(t)) || class == "hkbModifierList"
}

struct Loader<'a> {
    file: &'a Hkx,
    /// (section, place) → number.
    ids: HashMap<(usize, usize), Id>,
    classes: Vec<String>,
}

impl<'a> Loader<'a> {
    fn id(&self, v: Option<View>) -> Option<Id> {
        self.ids.get(&v.map(|v| (v.section, v.at))?).copied()
    }

    fn class(&self, v: &View) -> &str {
        self.ids.get(&(v.section, v.at)).map_or("", |i| &self.classes[*i])
    }

    /// A pointer to an object of this class.
    fn of(&self, v: &View<'a>, off: usize, class: &str) -> Option<View<'a>> {
        v.ptr(off).filter(|p| self.class(p) == class)
    }

    fn events(&self, v: &View, off: usize) -> Result<Vec<usize>> {
        let Some(p) = self.of(v, off, "hkbStateMachineEventPropertyArray") else { return Ok(Vec::new()) };
        let (a, n) = p.array(16, 16)?;
        (0..n).map(|i| Ok(a.u32(16 * i)? as usize)).collect()
    }

    fn transitions(&self, v: &View, off: usize) -> Result<Vec<Transition>> {
        let Some(p) = self.of(v, off, "hkbStateMachineTransitionInfoArray") else { return Ok(Vec::new()) };
        let (a, n) = p.array(16, 72)?;
        let one = |i: usize| -> Result<Transition> {
            let t = a.step(72 * i);
            let event = t.u32(48)? as i32;
            Ok(Transition {
                event: usize::try_from(event).ok(),
                to: t.u32(52)? as i32,
                nested: [t.u32(56)? as i32, t.u32(60)? as i32],
                priority: t.i16(64)?,
                flags: t.u16(66)?,
                effect: self.id(t.ptr(32)),
                condition: self.id(t.ptr(40)),
            })
        };
        (0..n).map(one).collect()
    }

    fn state(&self, v: View) -> Result<State> {
        Ok(State {
            object: self.id(Some(v)).ok_or(Error::Eof(pick("state", "состояние")))?,
            name: v.text(96)?,
            id: v.u32(104)? as i32,
            probability: v.f32(108)?,
            enabled: v.bytes(112, 1)?[0] != 0,
            generator: self.id(v.ptr(88)),
            transitions: self.transitions(&v, 80)?,
            enter: self.events(&v, 64)?,
            exit: self.events(&v, 72)?,
        })
    }

    fn kind(&self, v: &View<'a>, class: &str) -> Result<Kind> {
        Ok(match class {
            "hkbStateMachine" => {
                let (a, n) = v.array(144, 8)?;
                let states = (0..n).filter_map(|i| a.step(8 * i).ptr(0)).filter(|p| self.class(p) == "hkbStateMachineStateInfo");
                Kind::Machine { start: v.u32(104)? as i32, states: states.map(|p| self.state(p)).collect::<Result<_>>()?, wildcard: self.transitions(v, 160)? }
            }
            "hkbClipGenerator" => {
                let mut triggers = Vec::new();
                if let Some(p) = self.of(v, 80, "hkbClipTriggerArray") {
                    let (a, n) = p.array(16, 32)?;
                    for i in 0..n {
                        let t = a.step(32 * i);
                        triggers.push(Trigger { time: t.f32(0)?, event: t.u32(8)? as usize, from_end: t.bytes(24, 1)?[0] != 0 });
                    }
                }
                Kind::Clip { animation: v.text(72)?, start: v.f32(96)?, speed: v.f32(100)?, mode: v.bytes(114, 1)?[0], triggers }
            }
            "hkbBehaviorReferenceGenerator" => Kind::Reference { behavior: v.text(72)? },
            _ => Kind::Other,
        })
    }
}

impl Graph {
    /// The file's graphs (a file has one or none).
    pub fn read(h: &Hkx) -> Result<Option<Graph>> {
        let objects = h.objects();
        let l = Loader {
            file: h,
            ids: objects.iter().enumerate().map(|(i, o)| ((o.section, o.at), i)).collect(),
            classes: objects.iter().map(|o| o.class.clone()).collect(),
        };
        let Some(root) = objects.iter().find(|o| o.class == "hkbBehaviorGraph") else { return Ok(None) };
        let v = h.view(root.section, root.at);
        let text = behaviors(h)?.into_iter().next().unwrap_or_default();
        let mut g = Graph { name: v.text(56)?, root: l.id(v.ptr(128)), events: text.events, variables: text.variables, nodes: BTreeMap::new() };
        // Whose field it is: the object that started last before it.
        let mut starts: Vec<(usize, usize, Id)> = objects.iter().enumerate().map(|(i, o)| (o.section, o.at, i)).collect();
        starts.sort_unstable();
        let mut links: HashMap<Id, BTreeSet<Id>> = HashMap::new();
        for (section, s) in l.file.sections.iter().enumerate() {
            for p in &s.global {
                let k = starts.partition_point(|x| (x.0, x.1) <= (section, p[0] as usize));
                let from = k.checked_sub(1).map(|k| starts[k]).filter(|x| x.0 == section);
                if let (Some(from), Some(to)) = (from, l.ids.get(&(p[1] as usize, p[2] as usize))) {
                    links.entry(from.2).or_default().insert(*to);
                }
            }
        }
        for (i, o) in objects.iter().enumerate() {
            let v = h.view(o.section, o.at);
            let node = is_node(&o.class);
            let mut bound = Vec::new();
            if node && let Some(b) = l.of(&v, 16, "hkbVariableBindingSet") {
                let (a, n) = b.array(16, 40)?;
                for k in 0..n {
                    bound.push(Bound { member: a.text(40 * k)?, variable: a.u32(40 * k + 28)? as i32 });
                }
            }
            g.nodes.insert(i, Node {
                id: i,
                class: o.class.clone(),
                name: if node { v.text(56)? } else { String::new() },
                kind: l.kind(&v, &o.class)?,
                bound,
                links: links.remove(&i).into_iter().flatten().collect(),
            });
        }
        Ok(Some(g))
    }

    /// Objects reachable from the root.
    pub fn reachable(&self) -> BTreeSet<Id> {
        let mut seen: BTreeSet<Id> = self.root.into_iter().collect();
        let mut stack: Vec<Id> = seen.iter().copied().collect();
        while let Some(i) = stack.pop() {
            for n in self.nodes.get(&i).map_or(&[][..], |n| &n.links) {
                if seen.insert(*n) {
                    stack.push(*n);
                }
            }
        }
        seen
    }

    /// The graph's animation files.
    pub fn animations(&self) -> BTreeSet<&str> {
        let mut out = BTreeSet::new();
        for n in self.nodes.values() {
            if let Kind::Clip { animation, .. } = &n.kind {
                out.insert(animation.as_str());
            }
        }
        out
    }

    /// What an event does: state machine, state, from (`None` means from any), to.
    pub fn on_event(&self, event: &str) -> Vec<(Id, Option<i32>, i32)> {
        let Some(e) = self.events.iter().position(|x| x.eq_ignore_ascii_case(event)) else { return Vec::new() };
        let mut out = Vec::new();
        for n in self.nodes.values() {
            if let Kind::Machine { states, wildcard, .. } = &n.kind {
                out.extend(wildcard.iter().filter(|t| t.event == Some(e)).map(|t| (n.id, None, t.to)));
                for s in states {
                    out.extend(s.transitions.iter().filter(|t| t.event == Some(e)).map(|t| (n.id, Some(s.id), t.to)));
                }
            }
        }
        out
    }

    pub fn check(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        for n in self.nodes.values() {
            for b in &n.bound {
                if usize::try_from(b.variable).map_or(b.variable != -1, |v| v >= self.variables.len()) {
                    out.push(Problem::NoVariable { node: n.id, variable: b.variable });
                }
            }
            let mut event = |e: usize| {
                if e >= self.events.len() && e != u32::MAX as usize {
                    out.push(Problem::NoEvent { node: n.id, event: e });
                }
            };
            match &n.kind {
                Kind::Clip { triggers, .. } => triggers.iter().for_each(|t| event(t.event)),
                Kind::Machine { start, states, wildcard } => {
                    let all = || states.iter().flat_map(|s| &s.transitions).chain(wildcard);
                    all().filter_map(|t| t.event).chain(states.iter().flat_map(|s| s.enter.iter().chain(&s.exit)).copied()).for_each(&mut event);
                    let mut ids = BTreeSet::new();
                    for s in states {
                        if !ids.insert(s.id) {
                            out.push(Problem::SameState { machine: n.id, id: s.id });
                        }
                        if s.generator.is_none() {
                            out.push(Problem::Empty { machine: n.id, state: s.id });
                        }
                    }
                    // A variable can choose the start state.
                    let chosen = n.bound.iter().any(|b| b.member == "startStateId");
                    if !chosen && !ids.contains(start) {
                        out.push(Problem::NoStart { machine: n.id, start: *start });
                    }
                    let lost: BTreeSet<i32> = all().map(|t| t.to).filter(|t| !ids.contains(t)).collect();
                    out.extend(lost.into_iter().map(|to| Problem::NoState { machine: n.id, to }));
                }
                _ => {}
            }
        }
        out
    }
}
