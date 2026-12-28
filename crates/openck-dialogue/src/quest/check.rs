//! Checks of quest and dialogue links.

use std::collections::{BTreeMap, BTreeSet};

use openck_conditions::{Condition, ParamKind, lists, run_on};
use openck_esp::{FormId, Record, RecordFlags, Sig};
use openck_plugins::{GlobalId, PluginSet};

use crate::quest::{ActionKind, AliasLink, Dialogue, Quest, Result};

/// `GetStageDone(quest, stage)`.
const GET_STAGE_DONE: u16 = 59;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Problem {
    // A quest.
    DuplicateStage(u16),
    DuplicateObjective(u16),
    DuplicateAlias(i32),
    /// An objective points to an alias that does not exist: objective, alias.
    ObjectiveAlias(u16, i32),
    /// An alias takes data from an alias that does not exist: alias, other alias.
    AliasLink(i32, i32),
    // A branch.
    BranchNoQuest,
    BranchNoStart,
    /// The branch's starting topic is someone else's: in another branch.
    BranchStartElsewhere,
    // A topic.
    TopicNoQuest,
    /// The topic's branch does not exist or belongs to another quest.
    TopicBranch,
    /// Not a single response.
    TopicEmpty,
    /// A Custom topic of a branch that cannot be reached: not the starting one, nobody refers to it.
    TopicUnreachable,
    // A response.
    InfoNoTopic,
    /// `TCLT` does not lead to a topic.
    InfoLink(GlobalId),
    /// The shared response does not exist.
    InfoShared(GlobalId),
    /// Neither a response nor a shared response.
    InfoEmpty,
    // A scene.
    SceneNoQuest,
    /// A scene actor is an alias the quest does not have.
    SceneActor(i32),
    /// An action on an alias that is not a scene actor: action number, alias.
    ActionActor(u32, i32),
    /// Action phases outside the scene, or the end before the start.
    ActionPhases(u32),
    /// The action's topic or package does not exist.
    ActionTarget(u32),
    // A dialogue view.
    ViewNoQuest,
    /// The view's branch does not exist or belongs to another quest.
    ViewBranch(GlobalId),
    // A package.
    /// No template, or it is not a template itself.
    PackageTemplate(GlobalId),
    /// The number of inputs is not what was declared.
    PackageCount,
    /// The template has no input with this number, or its type is different.
    PackageInput(u8),
    /// The inputs are laid out by another template version.
    PackageVersion,
    // Any record.
    /// `GetStageDone` asks for a stage the quest does not have.
    ConditionStage(GlobalId, u32),
    /// A condition on an alias the quest does not have.
    ConditionAlias(i32),
    /// A script property points to an alias the quest does not have.
    ScriptAlias(GlobalId, i32),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Issue {
    pub plugin: usize,
    pub form: GlobalId,
    pub sig: Sig,
    pub problem: Problem,
}

/// Check the quests and dialogues that won in plugin `only` (`None` means in all).
pub fn check(set: &PluginSet, d: &Dialogue, only: Option<usize>) -> Result<Vec<Issue>> {
    let mut found: BTreeMap<GlobalId, BTreeSet<Problem>> = BTreeMap::new();
    let mut add = |g: GlobalId, p: Problem| {
        found.entry(g).or_default().insert(p);
    };
    quests(d, &mut add);
    dialogue(d, &mut add);
    scenes(set, d, &mut add);
    packages(d, &mut add);
    records(set, d, only, &mut add)?;
    let mut out = Vec::new();
    for (g, ps) in found {
        let Some((p, r)) = set.winner(g) else { continue };
        if only.is_some_and(|o| o != p) {
            continue;
        }
        out.extend(ps.into_iter().map(|problem| Issue {
            plugin: p,
            form: g,
            sig: r.sig(),
            problem,
        }));
    }
    Ok(out)
}

fn repeated<T: Ord + Copy>(v: impl Iterator<Item = T>) -> Vec<T> {
    let mut seen = BTreeSet::new();
    v.filter(|x| !seen.insert(*x)).collect()
}

fn quests(d: &Dialogue, add: &mut impl FnMut(GlobalId, Problem)) {
    for (&g, q) in &d.quests {
        for s in repeated(q.stages.iter().map(|s| s.index)) {
            add(g, Problem::DuplicateStage(s));
        }
        for o in repeated(q.objectives.iter().map(|o| o.index)) {
            add(g, Problem::DuplicateObjective(o));
        }
        for a in repeated(q.aliases.iter().map(|a| a.id)) {
            add(g, Problem::DuplicateAlias(a));
        }
        for o in &q.objectives {
            for &t in o.targets.iter().filter(|t| q.alias(**t).is_none()) {
                add(g, Problem::ObjectiveAlias(o.index, t));
            }
        }
        for a in &q.aliases {
            for l in &a.links {
                let bad = match l {
                    // −1 means "not set".
                    AliasLink::Own(-1) | AliasLink::External(_, -1) => None,
                    AliasLink::Own(x) => q.alias(*x).is_none().then_some(*x),
                    AliasLink::External(e, x) => {
                        let there = d.quests.get(e).and_then(|q| q.alias(*x));
                        there.is_none().then_some(*x)
                    }
                };
                if let Some(x) = bad {
                    add(g, Problem::AliasLink(a.id, x));
                }
            }
        }
    }
}

fn dialogue(d: &Dialogue, add: &mut impl FnMut(GlobalId, Problem)) {
    let no_quest = |q: &Option<GlobalId>| q.is_none_or(|q| !d.quests.contains_key(&q));
    let mut linked: BTreeSet<GlobalId> = d.infos.values().flat_map(|i| i.links.iter().copied()).collect();
    for s in d.scenes.values() {
        linked.extend(s.actions.iter().filter_map(|a| a.topic));
    }
    for (&g, b) in &d.branches {
        if no_quest(&b.quest) {
            add(g, Problem::BranchNoQuest);
        }
        match b.start.map(|t| d.topics.get(&t)) {
            Some(Some(t)) => {
                linked.extend(b.start);
                if t.branch.is_some_and(|x| x != g) {
                    add(g, Problem::BranchStartElsewhere);
                }
            }
            _ => add(g, Problem::BranchNoStart),
        }
    }
    for (&g, t) in &d.topics {
        if no_quest(&t.quest) {
            add(g, Problem::TopicNoQuest);
        }
        if let Some(b) = t.branch
            && d.branches.get(&b).is_none_or(|b| b.quest != t.quest)
        {
            add(g, Problem::TopicBranch);
        }
        if t.infos.is_empty() {
            add(g, Problem::TopicEmpty);
        } else if t.branch.is_some() && t.subtype == "CUST" && !linked.contains(&g) {
            add(g, Problem::TopicUnreachable);
        }
    }
    for (&g, i) in &d.infos {
        if i.topic.is_none_or(|t| !d.topics.contains_key(&t)) {
            add(g, Problem::InfoNoTopic);
        }
        for l in i.links.iter().filter(|l| !d.topics.contains_key(l)) {
            add(g, Problem::InfoLink(*l));
        }
        match i.shared {
            Some(s) if !d.infos.contains_key(&s) => add(g, Problem::InfoShared(s)),
            None if i.responses == 0 => add(g, Problem::InfoEmpty),
            _ => {}
        }
    }
    for (&g, v) in &d.views {
        if no_quest(&v.quest) {
            add(g, Problem::ViewNoQuest);
        }
        for b in &v.branches {
            if d.branches.get(b).is_none_or(|x| x.quest != v.quest) {
                add(g, Problem::ViewBranch(*b));
            }
        }
    }
}

fn scenes(set: &PluginSet, d: &Dialogue, add: &mut impl FnMut(GlobalId, Problem)) {
    for (&g, s) in &d.scenes {
        let quest = s.quest.and_then(|q| d.quests.get(&q));
        match quest {
            None => add(g, Problem::SceneNoQuest),
            Some(q) => {
                for &a in s.actors.iter().filter(|a| q.alias(**a).is_none()) {
                    add(g, Problem::SceneActor(a));
                }
            }
        }
        for a in &s.actions {
            if a.kind != ActionKind::Timer && !s.actors.contains(&a.alias) {
                add(g, Problem::ActionActor(a.index, a.alias));
            }
            if a.start > a.end || a.end >= s.phases {
                add(g, Problem::ActionPhases(a.index));
            }
            let bad = match a.kind {
                ActionKind::Dialogue => a.topic.is_some_and(|t| !d.topics.contains_key(&t)),
                ActionKind::Package => a.packages.iter().any(|p| set.winner(*p).is_none()),
                _ => false,
            };
            if bad {
                add(g, Problem::ActionTarget(a.index));
            }
        }
    }
}

fn packages(d: &Dialogue, add: &mut impl FnMut(GlobalId, Problem)) {
    for (&g, p) in &d.packages {
        if p.declared as usize != p.inputs.len() {
            add(g, Problem::PackageCount);
        }
        let Some(t) = p.template else { continue };
        let Some(tp) = d.packages.get(&t).filter(|x| x.template.is_none()) else {
            add(g, Problem::PackageTemplate(t));
            continue;
        };
        if tp.version != p.version {
            add(g, Problem::PackageVersion);
        }
        for (n, ty) in &p.inputs {
            if !tp.inputs.iter().any(|(m, t)| m == n && t == ty) {
                add(g, Problem::PackageInput(*n));
            }
        }
    }
}

/// The quest whose aliases the record means.
fn owner(d: &Dialogue, g: GlobalId, sig: Sig) -> Option<GlobalId> {
    match &sig.0 {
        b"QUST" => Some(g),
        b"INFO" => d.topics.get(&d.infos.get(&g)?.topic?)?.quest,
        b"SCEN" => d.scenes.get(&g)?.quest,
        b"PACK" => d.packages.get(&g)?.owner,
        _ => None,
    }
}

fn records(
    set: &PluginSet,
    d: &Dialogue,
    only: Option<usize>,
    add: &mut impl FnMut(GlobalId, Problem),
) -> Result<()> {
    for (p, l) in set.plugins.iter().enumerate() {
        if only.is_some_and(|o| o != p) {
            continue;
        }
        let mut err = None;
        l.plugin.visit(|_, r| {
            let g = set.to_global(p, r.form_id());
            if err.is_some()
                || matches!(&r.sig().0, b"LAND" | b"NAVM" | b"NAVI")
                || r.header.flags.has(RecordFlags::DELETED)
                || set.winner(g).is_none_or(|(q, _)| q != p)
            {
                return;
            }
            if let Err(e) = record(set, d, p, g, r, add) {
                err = Some(e);
            }
        });
        if let Some(e) = err {
            return Err(e);
        }
    }
    Ok(())
}

fn record(
    set: &PluginSet,
    d: &Dialogue,
    p: usize,
    g: GlobalId,
    r: &Record,
    add: &mut impl FnMut(GlobalId, Problem),
) -> Result<()> {
    let fields = r.fields()?;
    let quest: Option<&Quest> = owner(d, g, r.sig()).and_then(|q| d.quests.get(&q));
    // A damaged condition list is openck-conditions' business; here it is skipped.
    for c in lists(&fields).unwrap_or_default().iter().flat_map(|l| &l.conditions) {
        condition(set, d, p, quest, c, &mut |x| add(g, x));
    }
    for f in fields.iter().filter(|f| f.sig == openck_papyrus::vmad::VMAD) {
        let Ok(v) = openck_papyrus::vmad::Vmad::decode(&f.data, r.sig()) else { continue };
        let objects = v.all_scripts().flat_map(|s| &s.properties).flat_map(|x| x.value.objects());
        for o in objects.filter(|o| o.is_alias() && o.form != 0) {
            let q = set.to_global(p, FormId(o.form));
            if d.quests.get(&q).is_some_and(|x| x.alias(i32::from(o.alias)).is_none()) {
                add(g, Problem::ScriptAlias(q, i32::from(o.alias)));
            }
        }
    }
    Ok(())
}

fn condition(
    set: &PluginSet,
    d: &Dialogue,
    p: usize,
    quest: Option<&Quest>,
    c: &Condition,
    add: &mut impl FnMut(Problem),
) {
    if c.function == GET_STAGE_DONE {
        let q = set.to_global(p, FormId(c.params[0]));
        let stage = c.params[1];
        if d.quests.get(&q).is_some_and(|x| !x.has_stage(stage)) {
            add(Problem::ConditionStage(q, stage));
        }
    }
    let Some(quest) = quest else { return };
    let mut alias = |id: i32| {
        // −1 and −2 mean "not chosen" and "the story's item/player itself".
        if id >= 0 && quest.alias(id).is_none() {
            add(Problem::ConditionAlias(id));
        }
    };
    for k in 0..2 {
        if matches!(c.param_kind(k), ParamKind::Alias) {
            alias(c.params[k] as i32);
        }
    }
    if c.run_on == run_on::QUEST_ALIAS
        && let Some(a) = c.param3
    {
        alias(a);
    }
}
