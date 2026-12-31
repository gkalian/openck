//! The pictures of dialogue views (docs/formats/quests.md): the file `Data\\DialogueViews\\<FormID>.xml` beside the record
//! DLVW. A view of the active plugin can be edited: an edit is a step of the history, and the file is written when the
//! plugin is saved. In memory the FormIDs of the file are global, so new masters do not spoil them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use openck_dialogue::quest::views::{BranchKind, FRAME, NewTopic, NodeKind, View, path, topic_height, topic_size};
use openck_esp::{Backups, FormId, Sig, save_atomic};
use openck_edit::forms::Deleted;
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;

use crate::folders::{find, u32_at};
use crate::talk_files::Topic;
use crate::{Result, Session, other};

/// Flags of an info (ENAM).
const INVISIBLE_CONTINUE: u8 = 1 << 6;
const WALK_AWAY: u8 = 1 << 7;

/// The mark of an edit of a view among the numbers of the history.
pub(crate) const VIEW: u64 = 1 << 63;
/// The width of a new topic and the space between two.
const WIDE: f32 = 400.0;
const GAP: f32 = 40.0;
/// The space for links between two columns.
const COLUMN: f32 = 110.0;

/// No bounds yet.
const NOWHERE: [f32; 4] = [f32::MAX, f32::MAX, 0.0, 0.0];

/// The bounds round two.
fn join(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    if a == NOWHERE {
        return b;
    }
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}

/// What moves as one: the forms, the bounds before and now.
type Block = (Vec<GlobalId>, [f32; 4], [f32; 4]);

/// Where the topics of a picture stand.
fn topics_at(v: Option<&View>) -> HashMap<GlobalId, [f32; 4]> {
    v.into_iter().flat_map(|v| &v.nodes).filter(|n| n.kind == NodeKind::Topic).filter_map(|n| Some((GlobalId(n.form?), n.bounds))).collect()
}

/// The pictures that were edited.
#[derive(Default)]
pub(crate) struct Views {
    now: HashMap<GlobalId, Option<View>>,
    /// The edits by their numbers: the picture before and after.
    edits: Vec<(GlobalId, Option<View>, Option<View>)>,
    /// What the files hold.
    written: BTreeMap<GlobalId, Option<View>>,
    /// The masters of the active plugin when the files were written: the names of the files and the FormIDs in them are by
    /// these, whatever masters were added since.
    masters: Vec<usize>,
}

impl Views {
    pub fn new(masters: Vec<usize>) -> Views {
        Views { masters, ..Views::default() }
    }

    /// Undo or redo the edit `n`.
    pub fn turn(&mut self, n: u64, redo: bool) {
        if let Some((g, old, new)) = self.edits.get((n & !VIEW) as usize) {
            self.now.insert(*g, if redo { new } else { old }.clone());
        }
    }
}

/// A node of the picture of a dialogue view: a topic with its infos, or the frame of a branch.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewNode {
    pub branch: bool,
    pub form: Option<GlobalId>,
    pub title: String,
    pub rows: Vec<(Option<GlobalId>, String)>,
    /// The corner and the size.
    pub at: [f32; 4],
    /// The heights of the title and of the rows.
    pub caption: f32,
    pub heights: Vec<f32>,
}

/// The picture of a view: as the CK or an edit left it, or, without a file, the topics of its branches in columns by the
/// steps from the starting one. A link: the node and its row (`usize::MAX` — the node itself), the node it leads to.
pub fn view_nodes(s: &Session, quest: GlobalId, view: GlobalId) -> (Vec<ViewNode>, Vec<(usize, usize, usize)>) {
    let Some(p) = s.view_now(quest, view) else { return Default::default() };
    let nodes = p.nodes.iter().map(|n| ViewNode {
        branch: n.kind == NodeKind::Branch,
        form: n.form.map(GlobalId),
        title: n.title.clone(),
        rows: n.rows.iter().map(|(g, t)| (g.map(GlobalId), t.clone())).collect(),
        at: n.bounds,
        caption: n.caption,
        heights: n.heights.clone(),
    });
    let find = |id: u32| p.nodes.iter().position(|n| n.id == id);
    let links = p.links.iter().filter_map(|l| Some((find(l.from)?, usize::try_from(l.from_row).unwrap_or(usize::MAX), find(l.to)?)));
    (nodes.collect(), links.collect())
}

impl Session {
    /// The picture of a view from its file; `None` if there is none.
    pub fn view_picture(&self, view: GlobalId) -> Option<View> {
        if let Some(v) = self.views.now.get(&view) {
            return v.clone();
        }
        let home = *self.set.chain(view).first()?;
        let own = home == self.active;
        let id = self.set.to_local(home, view)?.0;
        let path = path(if own { self.view_file_id(id) } else { id });
        // A file written after the start is not in the index of `fs`.
        let b = std::fs::read(self.game.join("Data").join(&path)).ok().or_else(|| self.fs.read(&path).ok().flatten())?;
        let mut v = View::parse(&b).ok()?;
        // FormIDs in the file are of the plugin the view was made in. One not in UTF-8 stays as it is.
        let _ = v.map_forms(|x| match self.views.masters.get((x >> 24) as usize) {
            _ if !own => self.set.to_global(home, FormId(x)).0,
            Some(&m) => self.set.plugins[m].entry.slot.global(x & 0xFF_FFFF),
            None => self.set.plugins[home].entry.slot.global(x & 0xFF_FFFF),
        });
        Some(v)
    }

    /// The number of a view of the active plugin in the name of its file on the disk.
    fn view_file_id(&self, id: u32) -> u32 {
        (self.views.masters.len() as u32) << 24 | id & 0xFF_FFFF
    }

    /// The branches of a quest and its topics without a branch, that are not in the view yet.
    pub fn view_rest(&mut self, quest: GlobalId, view: GlobalId) -> [Vec<(GlobalId, String)>; 2] {
        let (branches, topics) = self.view_parts(view);
        let made = self.forms_of(Sig(*b"DLBR"));
        let named = |v: Vec<GlobalId>| {
            let mut v: Vec<_> = v.into_iter().map(|g| (g, self.editor_id(g))).collect();
            v.sort_by_cached_key(|x| x.1.to_lowercase());
            v
        };
        let of = |g: &GlobalId| self.set.winner(*g).and_then(|(p, r)| Some(self.set.to_global(p, FormId(u32_at(&find(&r.fields().ok()?, b"QNAM")?.data, 0)?))));
        let all = made.into_iter().filter(|g| of(g) == Some(quest) && !branches.contains(g)).collect();
        let free = self.topics_for(|_, q| q == Some(quest)).into_iter().filter(|t| t.branch.is_none() && !topics.contains(&t.form)).map(|t| t.form).collect();
        [named(all), named(free)]
    }

    /// Only the pictures of views made in the active plugin are edited: the files of the game are not written over.
    pub fn view_own(&self, view: GlobalId) -> bool {
        self.set.chain(view) == [self.active]
    }

    fn view_now(&self, quest: GlobalId, view: GlobalId) -> Option<View> {
        self.view_picture(view).filter(|p| !p.nodes.is_empty()).or_else(|| self.view_build(quest, view, &HashMap::new()).ok())
    }

    /// The picture by the record; the topics that have a place keep it.
    fn view_build(&self, quest: GlobalId, view: GlobalId, places: &HashMap<GlobalId, [f32; 4]>) -> Result<View> {
        let (branches, extra) = self.view_parts(view);
        let topics: HashMap<GlobalId, Topic> = self.topics_for(|_, q| q == Some(quest)).into_iter().map(|t| (t.form, t)).collect();
        let mut v = View::new();
        let mut nodes: HashMap<GlobalId, (u32, Vec<GlobalId>)> = HashMap::new();
        let mut top = places.values().map(|b| b[1] + b[3] + 2.0 * FRAME + GAP).fold(FRAME, f32::max);
        for b in branches.into_iter().map(Some).chain([None]) {
            let mut mine: Vec<&Topic> = match b {
                Some(_) => topics.values().filter(|t| t.branch == b).collect(),
                None => extra.iter().filter_map(|t| topics.get(t)).collect(),
            };
            mine.retain(|t| !nodes.contains_key(&t.form));
            mine.sort_by_key(|t| t.form);
            let record = b.and_then(|b| self.set.winner(b)).map(|(p, r)| (p, r.fields().unwrap_or_default()));
            let field = |sig| record.as_ref().and_then(|(p, f)| Some((*p, u32_at(&find(f, sig)?.data, 0)?)));
            let start = field(b"SNAM").map(|(p, x)| self.set.to_global(p, FormId(x)));
            // How many steps from the starting topic.
            let mut step: BTreeMap<GlobalId, usize> = start.into_iter().map(|t| (t, 0)).collect();
            let mut next: std::collections::VecDeque<GlobalId> = start.into_iter().collect();
            while let Some(t) = next.pop_front() {
                let d = step[&t] + 1;
                for x in topics.get(&t).map_or(Vec::new(), |t| self.next_topics(&t.infos)) {
                    if topics.get(&x).is_some_and(|x| x.branch == b) && !step.contains_key(&x) {
                        step.insert(x, d);
                        next.push_back(x);
                    }
                }
            }
            // The frame lies under its topics.
            let frame = match b {
                Some(b) => Some(v.add_branch(b.0, &self.editor_id(b), BranchKind::of(field(b"DNAM").map_or(0, |x| x.1)), [0.0, top - FRAME, WIDE, 2.0 * FRAME])?),
                None => None,
            };
            let kept: Vec<&[f32; 4]> = mine.iter().filter_map(|t| places.get(&t.form)).collect();
            let from = if kept.is_empty() { top } else { kept.iter().map(|b| b[1] + b[3] + GAP).fold(f32::MIN, f32::max) };
            let left = kept.iter().map(|b| b[0]).reduce(f32::min).unwrap_or(FRAME);
            let (mut down, mut ids): (HashMap<usize, f32>, Vec<u32>) = (HashMap::new(), Vec::new());
            for t in &mine {
                let rows: Vec<(u32, String)> = t.infos.iter().map(|i| (i.0, self.talk_info(*i).text.replace(['\r', '\n'], " "))).collect();
                let col = step.get(&t.form).copied().unwrap_or(0);
                let (at, width) = match places.get(&t.form) {
                    Some(b) => ([b[0], b[1]], b[2]),
                    None => {
                        let y = down.entry(col).or_insert(from);
                        let (caption, heights) = topic_size(&t.edid, &t.text, &rows, WIDE);
                        let at = [left + col as f32 * (WIDE + COLUMN), *y];
                        *y += topic_height(caption, &heights) + GAP;
                        (at, WIDE)
                    }
                };
                let id = v.add_topic(&NewTopic { form: t.form.0, name: &t.edid, prompt: &t.text, rows: &rows, at, width })?;
                nodes.insert(t.form, (id, t.infos.clone()));
                ids.push(id);
            }
            if let Some(f) = frame {
                v.fit(f, &ids)?;
            }
            // What was laid out by itself takes the space below.
            if kept.is_empty() {
                top = down.values().copied().fold(top + 2.0 * FRAME, f32::max) + 2.0 * FRAME;
            }
        }
        let mut from: Vec<_> = nodes.values().collect();
        from.sort_by_key(|n| n.0);
        for (id, infos) in from {
            for (k, i) in infos.iter().enumerate() {
                for t in self.next_topics(&[*i]).iter().filter_map(|t| nodes.get(t)) {
                    v.add_link(*id, k as i32, t.0)?;
                }
            }
        }
        Ok(v)
    }

    fn view_store(&mut self, view: GlobalId, new: View) {
        let old = self.view_picture(view);
        self.view_turn(view, old, Some(new));
    }

    /// Another picture, or none, in the step of the history that is being made.
    fn view_turn(&mut self, view: GlobalId, old: Option<View>, new: Option<View>) {
        if old == new {
            return;
        }
        self.views.written.entry(view).or_insert_with(|| old.clone());
        self.views.now.insert(view, new.clone());
        self.history.outside(pick("Dialogue View", "Вид диалогов"), VIEW | self.views.edits.len() as u64);
        self.views.edits.push((view, old, new));
    }

    /// Delete a view of the active plugin; its file goes when the plugin is saved.
    pub(crate) fn view_drop(&mut self, view: GlobalId) -> Result<Deleted> {
        // Where the file is, the record says.
        let old = self.view_picture(view);
        self.placing(pick("Delete Dialogue View", "Удаление вида диалогов"), |s| {
            let d = s.delete_form(view)?;
            s.view_turn(view, old, None);
            Ok(d)
        })
    }

    fn view_open(&self, view: GlobalId) -> Result<GlobalId> {
        if !self.view_own(view) {
            return other(tr!("{} is in a master: only a view created in the active plugin can be edited",
                "{} лежит в мастере: править можно только вид, созданный в активном плагине", self.describe(view)));
        }
        let quest = self.set.winner(view).and_then(|(p, r)| Some((p, u32_at(&find(&r.fields().ok()?, b"QNAM")?.data, 0)?)));
        match quest {
            Some((p, q)) => Ok(self.set.to_global(p, FormId(q))),
            None => other(pick("the view has no quest", "у вида нет квеста")),
        }
    }

    /// Move a node, by its number in the picture; a frame goes with its topics.
    pub fn view_place(&mut self, view: GlobalId, node: usize, to: [f32; 2]) -> Result<()> {
        let quest = self.view_open(view)?;
        let Some(mut v) = self.view_now(quest, view) else { return Ok(()) };
        let Some(id) = v.nodes.get(node).map(|n| n.id) else { return Ok(()) };
        v.place(id, to[0], to[1])?;
        self.view_store(view, v);
        Ok(())
    }

    /// Move down the places that stood under a topic (or a `whole` branch) that has grown since `before` in the picture `new`.
    fn make_room(&self, before: &HashMap<GlobalId, [f32; 4]>, places: &mut HashMap<GlobalId, [f32; 4]>, new: &View, whole: bool) -> bool {
        let now = topics_at(Some(new));
        let branch: HashMap<GlobalId, Option<GlobalId>> = self.topics_for(|t, _| now.contains_key(&t)).into_iter().map(|t| (t.form, t.branch)).collect();
        let home = |g: &GlobalId| branch.get(g).copied().flatten();
        let mut blocks: BTreeMap<GlobalId, Block> = BTreeMap::new();
        for (g, b) in now.iter() {
            let key = home(g).filter(|_| whole).unwrap_or(*g);
            let old = before.get(g);
            let block = blocks.entry(key).or_insert_with(|| (Vec::new(), NOWHERE, NOWHERE));
            block.0.extend(old.map(|_| *g));
            block.1 = old.map_or(block.1, |o| join(block.1, *o));
            block.2 = join(block.2, *b);
        }
        let mut blocks: Vec<_> = blocks.into_values().filter(|b| !b.0.is_empty()).collect();
        blocks.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
        let mut down = vec![0f32; blocks.len()];
        for i in 0..blocks.len() {
            let (forms, old, new) = &blocks[i];
            let bottom = old[1] + old[3];
            let grown = new[1] + new[3] - bottom;
            if grown <= 0.0 {
                continue;
            }
            for (k, (others, at, _)) in blocks.iter().enumerate().skip(i + 1) {
                let beside = at[0] >= new[0] + new[2] || at[0] + at[2] <= new[0];
                if at[1] >= bottom && !beside && (whole || home(&forms[0]) == home(&others[0])) {
                    down[k] += grown;
                }
            }
        }
        for ((forms, ..), d) in blocks.iter().zip(&down) {
            forms.iter().for_each(|g| places.get_mut(g).unwrap()[1] += d);
        }
        down.iter().any(|d| *d > 0.0)
    }

    /// Read the texts, the infos and the links again; the topics stay where they are, unless one above them has grown.
    pub fn view_refresh(&mut self, view: GlobalId) -> Result<()> {
        let quest = self.view_open(view)?;
        let old = self.view_picture(view);
        let before = topics_at(old.as_ref());
        let mut places = before.clone();
        let mut v = self.view_build(quest, view, &places)?;
        // First what stands under a grown topic of the same branch, then the branches under a grown one.
        for whole in [false, true] {
            if self.make_room(&before, &mut places, &v, whole) {
                v = self.view_build(quest, view, &places)?;
            }
        }
        self.view_store(view, v);
        Ok(())
    }

    /// Put a branch with its topics into a view, or a topic; a topic of a branch brings the whole branch, as in the views
    /// of the game.
    pub fn view_put(&mut self, view: GlobalId, form: GlobalId) -> Result<()> {
        let quest = self.view_open(view)?;
        let link = |sig| self.set.winner(form).and_then(|(p, r)| Some(self.set.to_global(p, FormId(u32_at(&find(&r.fields().ok()?, sig)?.data, 0).filter(|x| *x != 0)?))));
        if link(b"QNAM") != Some(quest) {
            return other(tr!("{} is not of this quest", "{} — не из этого квеста", self.describe(form)));
        }
        let (list, form) = match self.sig_of(form) {
            Some(Sig(x)) if x == *b"DLBR" => ("Branches", form),
            Some(Sig(x)) if x == *b"DIAL" => link(b"BNAM").map_or(("Topics", form), |b| ("Branches", b)),
            _ => return other(pick("branches and topics are added to a view", "в вид добавляются ветки и темы")),
        };
        let (branches, topics) = self.view_parts(view);
        if branches.contains(&form) || topics.contains(&form) {
            return Ok(());
        }
        self.view_change(view, |f| {
            let to = f.list_add(list)?;
            f.set_bytes_at(&to, &form.0.to_le_bytes())
        })
    }

    /// Take a branch or a topic without one out of a view; the records stay.
    pub fn view_take(&mut self, view: GlobalId, form: GlobalId) -> Result<()> {
        self.view_open(view)?;
        let (branches, topics) = self.view_parts(view);
        let at = |v: &[GlobalId]| v.iter().position(|g| *g == form);
        match (at(&branches), at(&topics)) {
            (Some(i), _) => self.view_change(view, |f| f.list_remove("Branches", i)),
            (_, Some(i)) => self.view_change(view, |f| f.list_remove("Topics", i)),
            _ => other(pick("a topic goes into a view together with its branch", "тема входит в вид вместе с веткой")),
        }
    }

    /// The kind of dialogue a view shows: the number of a category. With 0 and 1 it holds branches, else topics.
    pub fn view_kind(&self, view: GlobalId) -> u8 {
        self.set.winner(view).and_then(|(_, r)| u32_at(&find(&r.fields().ok()?, b"ENAM")?.data, 0)).map_or(0, |x| x.min(7) as u8)
    }

    /// «Set dialogue type for current view»: only while there is nothing in it.
    pub fn view_set_kind(&mut self, view: GlobalId, kind: u8) -> Result<()> {
        self.view_open(view)?;
        if self.view_parts(view) != (vec![], vec![]) {
            return other(pick("the dialogue type is set only for an empty view",
                "тип диалога задаётся только пустому виду"));
        }
        if kind > 7 {
            return other(tr!("no dialogue type {kind}", "типа диалога {kind} нет"));
        }
        self.view_change(view, |f| f.set_bytes(b"ENAM", Some(&u32::from(kind).to_le_bytes())))
    }

    /// The branches of a view that a branch leads to by its links, or that lead to it, the branch among them.
    pub fn view_joined(&self, view: GlobalId, branch: GlobalId) -> Vec<GlobalId> {
        let mut next: HashMap<GlobalId, Vec<GlobalId>> = HashMap::new();
        let topics = self.topics_for(|_, _| true);
        let home: HashMap<GlobalId, GlobalId> = topics.iter().filter_map(|t| Some((t.form, t.branch?))).collect();
        for t in &topics {
            let Some(b) = t.branch else { continue };
            next.entry(b).or_default().extend(self.next_topics(&t.infos).iter().filter_map(|t| home.get(t)));
        }
        let reach = |from: GlobalId| {
            let (mut seen, mut queue) = (HashSet::from([from]), vec![from]);
            while let Some(b) = queue.pop() {
                queue.extend(next.get(&b).into_iter().flatten().filter(|x| seen.insert(**x)));
            }
            seen
        };
        let mine = reach(branch);
        self.view_parts(view).0.into_iter().filter(|b| mine.contains(b) || reach(*b).contains(&branch)).collect()
    }

    /// «Remove branch from current view»: with all that are joined to it.
    pub fn view_take_joined(&mut self, view: GlobalId, branch: GlobalId) -> Result<()> {
        let all = self.view_joined(view, branch);
        self.placing(pick("Remove Branch from View",
            "Ветка убрана из вида"), |s| all.into_iter().try_for_each(|b| s.view_take(view, b)))
    }

    /// «Delete branch»: the ones joined to it leave the view, their records stay.
    pub fn view_erase_branch(&mut self, view: GlobalId, branch: GlobalId) -> Result<()> {
        let all = self.view_joined(view, branch);
        self.placing(pick("Delete Branch", "Удаление ветки"), |s| {
            all.into_iter().filter(|b| *b != branch).try_for_each(|b| s.view_take(view, b))?;
            s.view_erase(view, branch)
        })
    }

    /// «Copy info» of a view.
    pub fn view_copy_info(&mut self, view: GlobalId, info: GlobalId) -> Result<GlobalId> {
        self.view_open(view)?;
        self.placing(pick("Copy Response", "Копия реплики"), |s| {
            let g = s.talk_copy_info(info)?;
            s.view_refresh(view)?;
            Ok(g)
        })
    }

    /// «Move to topic» of a view.
    pub fn view_move_info(&mut self, view: GlobalId, info: GlobalId, to: GlobalId) -> Result<()> {
        self.view_open(view)?;
        self.placing(pick("Move Response", "Перенос реплики"), |s| {
            s.talk_move_info(info, to)?;
            s.view_refresh(view)
        })
    }

    /// The topics an info of a quest may be moved to: of the same kind of dialogue, or all.
    pub fn view_targets(&self, quest: GlobalId, info: GlobalId, same: bool) -> Vec<(GlobalId, String)> {
        let topics = self.topics_for(|_, q| q == Some(quest));
        let Some(home) = topics.iter().find(|t| t.infos.contains(&info)) else { return Vec::new() };
        let mut out: Vec<_> = topics.iter().filter(|t| t.form != home.form && (!same || t.category == home.category)).map(|t| (t.form, t.edid.clone())).collect();
        out.sort_by_cached_key(|x| x.1.to_lowercase());
        out
    }

    /// A new branch of the quest of a view with its starting topic, put into the view: one step.
    pub fn view_new_branch(&mut self, view: GlobalId, edid: &str) -> Result<GlobalId> {
        let quest = self.view_open(view)?;
        self.placing(&tr!("New Branch {edid}", "Новая ветка {edid}"), |s| {
            let (b, _) = s.talk_new_branch(quest, edid, &format!("{edid}Topic"), 0)?;
            s.view_put(view, b)?;
            Ok(b)
        })
    }

    /// The branch and the category a topic made at a branch or a topic of a view gets.
    fn view_at(&self, view: GlobalId, near: Option<GlobalId>) -> (Option<GlobalId>, u8) {
        let near = near.and_then(|g| self.open_form(g).ok());
        let branch = near.and_then(|f| if f.sig.0 == *b"DLBR" { Some(f.form) } else { f.link(b"BNAM") });
        (branch, branch.and_then(|b| self.open_form(b).ok()?.bytes(b"TNAM")?.first().copied()).unwrap_or(self.view_kind(view)))
    }

    /// The subtypes a topic made there may have.
    pub fn view_subtypes(&self, view: GlobalId, near: Option<GlobalId>) -> Vec<u16> {
        let category = self.view_at(view, near).1;
        (0u16..).zip(&crate::SUBTYPES).filter(|x| x.1.1 == category).map(|x| x.0).collect()
    }

    /// A new topic of the quest of a view, put into the view: one step. `near` is the branch or the topic it is made at: it
    /// goes to the same branch; without one it stands by itself. `from` is the info that leads to it.
    pub fn view_new_topic(&mut self, view: GlobalId, edid: &str, near: Option<GlobalId>, from: Option<GlobalId>, subtype: Option<u16>) -> Result<GlobalId> {
        let quest = self.view_open(view)?;
        let (branch, category) = self.view_at(view, near);
        let subtype = subtype.unwrap_or_else(|| crate::SUBTYPES.iter().position(|x| x.1 == category).unwrap_or(0) as u16);
        self.placing(&tr!("New Topic {edid}", "Новая тема {edid}"), |s| {
            let t = s.talk_topic(quest, branch, edid, subtype, category)?;
            if let Some(info) = from {
                let mut f = s.open_form(info)?;
                f.add_link("Link To", t)?;
                s.apply_items(&f)?;
            }
            s.view_put(view, t)?;
            s.view_refresh(view)?;
            Ok(t)
        })
    }

    /// Make an info of a view lead to a topic, or no longer.
    pub fn view_link(&mut self, view: GlobalId, info: GlobalId, topic: GlobalId, on: bool) -> Result<()> {
        self.view_open(view)?;
        if self.sig_of(info) != Some(Sig(*b"INFO")) || self.sig_of(topic) != Some(Sig(*b"DIAL")) {
            return other(pick("a link goes from a response to a topic", "связь ведёт от реплики к теме"));
        }
        self.placing(pick("Link Response to Topic", "Связь реплики с темой"), |s| {
            let mut f = s.open_form(info)?;
            let at = f.links("Link To").iter().position(|g| *g == topic);
            match (at, on) {
                (None, true) => f.add_link("Link To", topic)?,
                (Some(i), false) => f.list_remove("Link To", i)?,
                _ => return Ok(()),
            }
            s.apply_items(&f)?;
            s.view_refresh(view)
        })
    }

    /// A new info of a topic of a view, after another one of it or the last: one step.
    pub fn view_new_info(&mut self, view: GlobalId, topic: GlobalId, after: Option<GlobalId>) -> Result<GlobalId> {
        self.view_open(view)?;
        self.placing(pick("New Response", "Новая реплика"), |s| {
            let g = s.talk_new_info(topic, after)?;
            s.view_refresh(view)?;
            Ok(g)
        })
    }

    /// Delete a branch, a topic or an info that is seen in a view: one step.
    pub fn view_erase(&mut self, view: GlobalId, form: GlobalId) -> Result<()> {
        self.view_open(view)?;
        self.placing(pick("Delete on the View", "Удаление на картинке"), |s| {
            let (branches, topics) = s.view_parts(view);
            if branches.contains(&form) || topics.contains(&form) {
                s.view_take(view, form)?;
            }
            s.delete_form(form)?;
            s.view_refresh(view)
        })
    }

    /// «Mark as Walk Away» on the link from an info to a topic: the topic is what is said when the player walks away.
    pub fn view_walk_away(&mut self, view: GlobalId, info: GlobalId, topic: GlobalId, on: bool) -> Result<()> {
        self.view_mark(view, info, WALK_AWAY, on, |f| f.set_link(b"TWAT", on.then_some(topic)))
    }

    /// «Mark as Invisible Continue» on the link from an info to a topic: the other links of the info go.
    pub fn view_invisible(&mut self, view: GlobalId, info: GlobalId, topic: GlobalId, on: bool) -> Result<()> {
        self.view_mark(view, info, INVISIBLE_CONTINUE, on, |f| {
            for i in (0..f.links("Link To").len()).rev().filter(|_| on) {
                if f.links("Link To")[i] != topic {
                    f.list_remove("Link To", i)?;
                }
            }
            Ok(())
        })
    }

    fn view_mark(&mut self, view: GlobalId, info: GlobalId, bit: u8, on: bool, rest: impl FnOnce(&mut crate::Form) -> Result<()>) -> Result<()> {
        self.view_open(view)?;
        self.placing(pick("Mark Link", "Пометка связи"), |s| {
            let mut f = s.open_form(info)?;
            // The flags and the hours until reset.
            let mut b = f.bytes(b"ENAM").filter(|b| b.len() == 4).unwrap_or_else(|| vec![0; 4]);
            b[0] = if on { b[0] | bit } else { b[0] & !bit };
            f.set_bytes(b"ENAM", Some(&b))?;
            rest(&mut f)?;
            s.apply_items(&f)?;
            s.view_refresh(view)
        })
    }

    fn view_change(&mut self, view: GlobalId, change: impl FnOnce(&mut crate::Form) -> Result<()>) -> Result<()> {
        self.placing(pick("Dialogue View", "Вид диалогов"), |s| {
            let mut f = s.open_form(view)?;
            change(&mut f)?;
            s.apply_items(&f)?;
            s.view_refresh(view)
        })
    }

    /// The number of masters has changed since the files were written, and with it the numbers of all own views: their files
    /// get new names. The CK does not do it: it looks for a file by the new number and draws the view anew.
    fn move_views(&mut self, backups: &Backups) -> Result<()> {
        let masters = self.set.plugins[self.active].masters.clone();
        if masters.len() != self.views.masters.len() {
            let mut all: Vec<GlobalId> = self.forms_of(Sig(*b"DLVW")).into_iter().filter(|g| self.view_own(*g)).collect();
            all.extend(self.views.written.keys().filter(|g| self.set.chain(**g).is_empty()));
            for g in all {
                let Some(id) = self.set.to_local(self.active, g) else { continue };
                let old = self.game.join("Data").join(path(self.view_file_id(id.0)).replace('\\', "/"));
                let now = self.view_picture(g);
                // A file that is not read as a picture is left alone.
                if now.is_none() && !self.views.now.contains_key(&g) {
                    continue;
                }
                self.views.now.insert(g, now);
                self.views.written.insert(g, None);
                if old.exists() {
                    backups.copy(&old)?;
                    writable(&old)?;
                    std::fs::remove_file(&old)?;
                }
            }
        }
        self.views.masters = masters;
        Ok(())
    }

    /// Write the files of the edited views that are still in the plugin; what was there goes to the backups.
    pub(crate) fn write_views(&mut self) -> Result<Vec<PathBuf>> {
        let backups = Backups { dir: self.game.join("OpenCK_backup").join("DialogueViews"), keep: 20 };
        self.move_views(&backups)?;
        let mut out = Vec::new();
        for g in self.views.written.keys().copied().collect::<Vec<_>>() {
            let now = self.views.now.get(&g).cloned().flatten();
            let gone = now.is_none() && self.set.chain(g).is_empty();
            if self.views.written[&g] == now || !gone && !self.view_own(g) {
                continue;
            }
            let Some(id) = self.set.to_local(self.active, g) else { continue };
            let file = self.game.join("Data").join(path(id.0).replace('\\', "/"));
            writable(&file)?;
            match &now {
                Some(v) => {
                    let mut v = v.clone();
                    v.map_forms(|x| self.set.to_local(self.active, GlobalId(x)).map_or(0, |x| x.0))?;
                    std::fs::create_dir_all(file.parent().unwrap())?;
                    save_atomic(&file, v.to_bytes(), Some(&backups))?;
                    out.push(file);
                }
                // The edit that made the file was undone, or the view was deleted.
                None if file.exists() => {
                    backups.copy(&file)?;
                    std::fs::remove_file(&file)?;
                }
                None => {}
            }
            self.views.written.insert(g, now);
        }
        Ok(out)
    }
}

/// The CK marks its files as read-only.
fn writable(file: &std::path::Path) -> std::io::Result<()> {
    let Ok(m) = std::fs::metadata(file) else { return Ok(()) };
    let mut p = m.permissions();
    if p.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        std::fs::set_permissions(file, p)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Active, OpenOptions};

    /// A view of a quest of the game in a new plugin: a branch comes with its topics and links, moves, and is undone.
    #[test]
    fn a_view_of_a_quest() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-view-test.esp".into()) }).unwrap();
        let made = s.forms_of(Sig(*b"DLVW")).into_iter().find(|g| s.view_parts(*g).0.len() == 1 && !view_nodes(&s, GlobalId(0), *g).1.is_empty()).unwrap();
        let q = s.open_form(made).unwrap().link(b"QNAM").unwrap();
        let branch = s.view_parts(made).0[0];
        assert!(s.view_place(made, 0, [0.0, 0.0]).is_err() && s.view_put(made, branch).is_err());

        let g = s.view_add(q, "TestView").unwrap();
        assert!(view_nodes(&s, q, g).0.is_empty());
        s.view_put(g, branch).unwrap();
        assert_eq!(s.view_parts(g), (vec![branch], vec![]));
        let (nodes, links) = view_nodes(&s, q, g);
        let topics = s.topics_for(|_, _| true).into_iter().filter(|t| t.branch == Some(branch)).count();
        assert!(nodes[0].branch && nodes.iter().filter(|n| !n.branch).count() == topics && !links.is_empty());
        // Nothing lies over anything.
        for (i, a) in nodes.iter().enumerate().skip(1) {
            for b in &nodes[i + 1..] {
                assert!(a.at[0] + a.at[2] <= b.at[0] || b.at[0] + b.at[2] <= a.at[0] || a.at[1] + a.at[3] <= b.at[1] || b.at[1] + b.at[3] <= a.at[1]);
            }
        }
        let was = nodes[1].at;
        s.view_place(g, 1, [was[0] + 1000.0, was[1] + 10.0]).unwrap();
        // The records are the same: no new step.
        s.view_refresh(g).unwrap();
        let now = view_nodes(&s, q, g).0;
        assert_eq!((now[1].at[0], now[1].at[1]), (was[0] + 1000.0, was[1] + 10.0));
        assert!(now[0].at[2] > nodes[0].at[2]);
        s.undo().unwrap();
        assert_eq!(view_nodes(&s, q, g).0[1].at, was);
        s.redo().unwrap();
        s.view_take(g, branch).unwrap();
        assert!(view_nodes(&s, q, g).0.is_empty() && s.view_parts(g).0.is_empty());
        s.undo().unwrap();
        assert_eq!((view_nodes(&s, q, g).0, s.view_parts(g).0), (now, vec![branch]));
        // Deleted, the view has no picture; undone, it has the same.
        let now = view_nodes(&s, q, g).0;
        s.view_delete(g).unwrap();
        assert!(s.view_picture(g).is_none() && s.set.chain(g).is_empty());
        s.undo().unwrap();
        assert_eq!(view_nodes(&s, q, g).0, now);
        // A name beside the branch cannot be taken out alone.
        assert!(s.view_take(g, nodes[1].form.unwrap()).is_err());
    }
}
