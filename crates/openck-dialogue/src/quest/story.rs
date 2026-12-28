//! The Story Manager tree: branches (SMBN), quest nodes (SMQN), event nodes (SMEN).
//!
//! A node has a parent (`PNAM`) and a previous sibling (`SNAM`, 0 means first): the children's order is the sibling
//! chain.

use std::collections::{BTreeMap, BTreeSet};

use openck_esp::{FormId, RecordFlags, Sig};
use openck_plugins::{GlobalId, PluginSet};

use crate::quest::Result;
use crate::quest::read::{find, text, u32_at};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub sig: Sig,
    pub plugin: usize,
    pub edid: String,
    pub parent: Option<GlobalId>,
    pub previous: Option<GlobalId>,
    /// The SMEN node's event (`KILL`, `CLOC`…).
    pub event: Option<[u8; 4]>,
    /// The SMQN node's quests.
    pub quests: Vec<GlobalId>,
    /// Children in chain order; those that did not fit into the chain go at the end, by FormID.
    pub children: Vec<GlobalId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StoryProblem {
    /// The parent is not among the nodes.
    NoParent,
    /// The node is its own ancestor.
    ParentLoop,
    /// The previous sibling does not exist, or has another parent.
    BadPrevious,
    /// Another node has the same previous sibling, or there is a second "first" node: the usual picture when several
    /// plugins add nodes in one place, but the order is then ambiguous.
    Ambiguous,
    /// Siblings refer to each other in a cycle.
    SiblingLoop,
    /// The node's quest does not exist.
    NoQuest(GlobalId),
    /// The quest is started by an event, but the node sits under another: quest, the quest's event.
    EventMismatch(GlobalId, [u8; 4]),
}

#[derive(Debug, Default)]
pub struct StoryManager {
    pub nodes: BTreeMap<GlobalId, Node>,
    /// Nodes without a parent (in the game there is one).
    pub roots: Vec<GlobalId>,
    pub problems: Vec<(GlobalId, StoryProblem)>,
}

impl StoryManager {
    pub fn build(set: &PluginSet) -> Result<StoryManager> {
        let mut sm = StoryManager::default();
        for (p, l) in set.plugins.iter().enumerate() {
            for sig in [b"SMBN", b"SMQN", b"SMEN"] {
                let Some(top) = l.plugin.top_group(Sig(*sig)) else { continue };
                for e in &top.entries {
                    let openck_esp::Entry::Record(r) = e else { continue };
                    let g = set.to_global(p, r.form_id());
                    if set.winner(g).is_none_or(|(q, _)| q != p) || r.header.flags.has(RecordFlags::DELETED) {
                        continue;
                    }
                    let f = r.fields()?;
                    let id = |d: &[u8]| match u32_at(d, 0) {
                        0 => None,
                        x => Some(set.to_global(p, FormId(x))),
                    };
                    let link = |s: &[u8; 4]| find(&f, s).and_then(|x| id(&x.data));
                    let quests = match sig {
                        b"SMQN" => f.iter().filter(|x| x.sig.0 == *b"NNAM").filter_map(|x| id(&x.data)).collect(),
                        _ => Vec::new(),
                    };
                    sm.nodes.insert(
                        g,
                        Node {
                            sig: r.sig(),
                            plugin: p,
                            edid: find(&f, b"EDID").map(|x| text(&x.data)).unwrap_or_default(),
                            parent: link(b"PNAM"),
                            previous: link(b"SNAM"),
                            event: match sig {
                                b"SMEN" => find(&f, b"ENAM").and_then(|x| x.data.get(..4)?.try_into().ok()),
                                _ => None,
                            },
                            quests,
                            children: Vec::new(),
                        },
                    );
                }
            }
        }
        sm.link();
        sm.check_quests(set)?;
        sm.problems.sort();
        Ok(sm)
    }

    fn link(&mut self) {
        let mut children: BTreeMap<GlobalId, Vec<GlobalId>> = BTreeMap::new();
        for (&g, n) in &self.nodes {
            match n.parent {
                None => self.roots.push(g),
                Some(p) if self.nodes.contains_key(&p) => children.entry(p).or_default().push(g),
                Some(_) => self.problems.push((g, StoryProblem::NoParent)),
            }
        }
        for (p, list) in children {
            let ordered = self.order(&list);
            self.nodes.get_mut(&p).unwrap().children = ordered;
        }
        for &g in self.nodes.keys() {
            let mut cur = g;
            // The path to the root is no longer than the number of nodes; longer means a cycle.
            for step in 0..=self.nodes.len() {
                let Some(p) = self.nodes.get(&cur).and_then(|n| n.parent) else { break };
                if p == g || step == self.nodes.len() {
                    self.problems.push((g, StoryProblem::ParentLoop));
                    break;
                }
                cur = p;
            }
        }
    }

    /// Children of one parent by the sibling chain. Several nodes after one sibling come consecutively by FormID.
    fn order(&mut self, list: &[GlobalId]) -> Vec<GlobalId> {
        let inside: BTreeSet<GlobalId> = list.iter().copied().collect();
        let mut after: BTreeMap<Option<GlobalId>, Vec<GlobalId>> = BTreeMap::new();
        for &g in list {
            let prev = self.nodes[&g].previous;
            match prev {
                Some(x) if !inside.contains(&x) => {
                    self.problems.push((g, StoryProblem::BadPrevious));
                    after.entry(None).or_default().push(g);
                }
                x => after.entry(x).or_default().push(g),
            }
        }
        for v in after.values().filter(|v| v.len() > 1) {
            for g in &v[1..] {
                self.problems.push((*g, StoryProblem::Ambiguous));
            }
        }
        let mut out = Vec::new();
        let mut stack: Vec<GlobalId> = after.get(&None).cloned().unwrap_or_default();
        stack.reverse();
        while let Some(g) = stack.pop() {
            out.push(g);
            if let Some(next) = after.get(&Some(g)) {
                stack.extend(next.iter().rev());
            }
        }
        // Did not get there: the siblings form a cycle.
        for &g in list {
            if !out.contains(&g) {
                self.problems.push((g, StoryProblem::SiblingLoop));
                out.push(g);
            }
        }
        out
    }

    /// The event the node sits under.
    pub fn event_of(&self, g: GlobalId) -> Option<[u8; 4]> {
        let mut cur = Some(g);
        for _ in 0..=self.nodes.len() {
            let n = self.nodes.get(&cur?)?;
            if n.event.is_some() {
                return n.event;
            }
            cur = n.parent;
        }
        None
    }

    fn check_quests(&mut self, set: &PluginSet) -> Result<()> {
        let mut found = Vec::new();
        for (&g, n) in &self.nodes {
            for &q in &n.quests {
                let Some((_, r)) = set.winner(q).filter(|(_, r)| r.sig().0 == *b"QUST") else {
                    found.push((g, StoryProblem::NoQuest(q)));
                    continue;
                };
                // ENAM before the first stage is the quest's event.
                let f = r.fields()?;
                let event: Option<[u8; 4]> =
                    find(&f, b"ENAM").and_then(|x| x.data.get(..4)?.try_into().ok()).filter(|e| *e != [0; 4]);
                if let (Some(q_event), Some(node)) = (event, self.event_of(g))
                    && q_event != node
                {
                    found.push((g, StoryProblem::EventMismatch(q, q_event)));
                }
            }
        }
        self.problems.extend(found);
        Ok(())
    }
}
