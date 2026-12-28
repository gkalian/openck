//! Quests and dialogues of the set by the winning record versions, docs/formats/quests.md.
//!
//! - [`Dialogue`]: quests (stages, objectives, aliases), branches, topics, responses, scenes, dialogue views and
//!   packages
//!   with their links;
//! - [`check::check`]: what is broken in these links;
//! - [`story::StoryManager`]: the Story Manager tree;
//! - [`views::View`]: Dialogue View window layout files (`Data\DialogueViews\<FormID>.xml`).

pub mod check;
pub mod export;
mod read;
pub mod story;
pub mod views;

use std::collections::BTreeMap;

use openck_plugins::GlobalId;

pub use check::{Issue, Problem, check};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error("DialogueView: {0}")]
    View(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stage {
    pub index: u16,
    pub flags: u8,
    /// Journal entries.
    pub entries: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Objective {
    pub index: u16,
    /// Objective aliases.
    pub targets: Vec<i32>,
}

/// Where an alias takes another alias from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AliasLink {
    /// Of the same quest.
    Own(i32),
    /// Of another quest (`ALEQ` + `ALEA`).
    External(GlobalId, i32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alias {
    pub id: i32,
    pub name: String,
    /// A location alias (`ALLS`), not a reference alias (`ALST`).
    pub location: bool,
    pub links: Vec<AliasLink>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quest {
    pub edid: String,
    pub flags: u16,
    pub stages: Vec<Stage>,
    pub objectives: Vec<Objective>,
    pub aliases: Vec<Alias>,
}

impl Quest {
    pub fn alias(&self, id: i32) -> Option<&Alias> {
        self.aliases.iter().find(|a| a.id == id)
    }

    pub fn has_stage(&self, index: u32) -> bool {
        self.stages.iter().any(|s| u32::from(s.index) == index)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branch {
    pub edid: String,
    pub quest: Option<GlobalId>,
    pub start: Option<GlobalId>,
    /// 1 — Top-Level, 2 — Blocking, 4 — Exclusive.
    pub flags: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Topic {
    pub edid: String,
    pub quest: Option<GlobalId>,
    pub branch: Option<GlobalId>,
    /// Subtype: `CUST`, `SCEN`, `HELO`…
    pub subtype: String,
    /// Responses of all plugins: the game's order is by plugin, within a plugin as in the file.
    pub infos: Vec<GlobalId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub topic: Option<GlobalId>,
    /// Where a response leads (`TCLT`): topics.
    pub links: Vec<GlobalId>,
    /// The shared response whose response text is taken (`DNAM`).
    pub shared: Option<GlobalId>,
    pub responses: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ActionKind {
    #[default]
    Dialogue,
    Package,
    Timer,
    Other(u16),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Action {
    pub kind: ActionKind,
    pub index: u32,
    pub alias: i32,
    pub start: u32,
    pub end: u32,
    pub topic: Option<GlobalId>,
    pub packages: Vec<GlobalId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub edid: String,
    pub quest: Option<GlobalId>,
    pub phases: u32,
    /// Actor aliases.
    pub actors: Vec<i32>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogueView {
    pub edid: String,
    pub quest: Option<GlobalId>,
    pub branches: Vec<GlobalId>,
    pub topics: Vec<GlobalId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub edid: String,
    /// `None` means the package itself is the template.
    pub template: Option<GlobalId>,
    pub owner: Option<GlobalId>,
    /// How many inputs are declared (`PKCU`) and the template version they are laid out by.
    pub declared: u32,
    pub version: u32,
    /// Numbers (`UNAM`) and types (`ANAM`) of the inputs, in order.
    pub inputs: Vec<(u8, String)>,
}

/// Quests and dialogues of the set.
#[derive(Debug, Default)]
pub struct Dialogue {
    pub quests: BTreeMap<GlobalId, Quest>,
    pub branches: BTreeMap<GlobalId, Branch>,
    pub topics: BTreeMap<GlobalId, Topic>,
    pub infos: BTreeMap<GlobalId, Info>,
    pub scenes: BTreeMap<GlobalId, Scene>,
    pub views: BTreeMap<GlobalId, DialogueView>,
    pub packages: BTreeMap<GlobalId, Package>,
}

impl Dialogue {
    /// The quest's topics, in FormID order.
    pub fn topics_of(&self, quest: GlobalId) -> impl Iterator<Item = (GlobalId, &Topic)> {
        self.topics
            .iter()
            .filter(move |(_, t)| t.quest == Some(quest))
            .map(|(g, t)| (*g, t))
    }

    /// Where one can get from a topic: by its responses' links, without repeats.
    pub fn next_topics(&self, topic: GlobalId) -> Vec<GlobalId> {
        let mut out = Vec::new();
        for i in self.topics.get(&topic).map_or(&[][..], |t| &t.infos) {
            for l in self.infos.get(i).map_or(&[][..], |i| &i.links) {
                if !out.contains(l) {
                    out.push(*l);
                }
            }
        }
        out
    }

    /// The branch's topics reachable from its starting topic.
    pub fn reachable(&self, branch: GlobalId) -> Vec<GlobalId> {
        let mut out: Vec<GlobalId> = self.branches.get(&branch).and_then(|b| b.start).into_iter().collect();
        let mut i = 0;
        while i < out.len() {
            for t in self.next_topics(out[i]) {
                if !out.contains(&t) {
                    out.push(t);
                }
            }
            i += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests;
