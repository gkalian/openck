//! The Story Manager window (SM Event Node in the Object Window, docs/ck/story-manager.md): the tree of nodes with their
//! quests, under it the properties and the conditions of the chosen node.

use std::collections::{BTreeMap, HashSet};

use eframe::egui::{self, RichText, Ui};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, Session, StoryManager, story_events};

use crate::forms::{self, FormView};
use crate::batch::combo_at;
use crate::i18n::tl;
use crate::layout::{Board, Push, UNIT, button};
use crate::{idle, look, node};

/// The types of records this window edits.
pub const NODES: [&[u8; 4]; 3] = [b"SMEN", b"SMBN", b"SMQN"];

#[derive(Default)]
pub struct StoryOut {
    pub open: Option<GlobalId>,
    pub changed: bool,
    pub error: Option<String>,
}

/// A line of the tree: a node, or a quest of a node.
#[derive(Clone, Copy, PartialEq)]
struct Line {
    node: GlobalId,
    quest: Option<GlobalId>,
    depth: usize,
}

enum Act {
    New(&'static [u8; 4]),
    /// To another place among its neighbours.
    Shift(isize),
    Paste,
    Delete,
}

#[derive(Default)]
pub struct StoryWin {
    pub open: bool,
    read: Option<u64>,
    tree: StoryManager,
    /// The number of the active plugin.
    active: usize,
    events: Vec<([u8; 4], &'static str)>,
    /// Editor IDs of the nodes' quests.
    quests: BTreeMap<GlobalId, String>,
    /// `None` — all events.
    event: Option<[u8; 4]>,
    unfolded: HashSet<GlobalId>,
    node: Option<GlobalId>,
    quest: Option<GlobalId>,
    cut: Option<GlobalId>,
    find: String,
    found: Option<Vec<Line>>,
    form: Option<Form>,
    view: FormView,
    fresh: Option<(&'static [u8; 4], String, [u8; 4])>,
    /// OK was pressed.
    pub done: bool,
    /// Scroll the tree to the chosen line.
    jump: bool,
}

impl StoryWin {
    /// Open at a node.
    pub fn go(&mut self, s: &mut Session, g: Option<GlobalId>, out: &mut StoryOut) {
        self.open = true;
        if !self.save(s, out) {
            return;
        }
        self.reread(s, out);
        if let Some(g) = g.filter(|g| self.tree.nodes.contains_key(g)) {
            self.event = None;
            self.choose(s, g, None);
        }
    }

    fn reread(&mut self, s: &mut Session, out: &mut StoryOut) {
        match s.story() {
            Ok(t) => self.tree = t,
            Err(e) => out.error = Some(e.to_string()),
        }
        self.active = s.active;
        if self.events.is_empty() {
            self.events = story_events();
            self.unfolded.extend(self.tree.roots.iter().copied());
        }
        self.quests = self.tree.nodes.values().flat_map(|n| &n.quests).map(|&q| (q, s.editor_id(q))).collect();
        let nodes = &self.tree.nodes;
        self.node = self.node.filter(|g| nodes.contains_key(g));
        self.cut = self.cut.filter(|g| nodes.contains_key(g));
        self.quest = self.quest.filter(|q| self.node.is_some_and(|g| nodes[&g].quests.contains(q)));
        self.found = self.found.is_some().then(|| self.matches());
        self.view.stale();
        // What is being edited stays.
        if !self.form.as_ref().is_some_and(|f| f.is_changed() && Some(f.form) == self.node) {
            self.form = self.node.and_then(|g| s.open_form(g).ok());
        }
    }

    /// Choose a line and unfold what it lies in.
    fn choose(&mut self, s: &Session, g: GlobalId, quest: Option<GlobalId>) {
        if self.node != Some(g) {
            self.form = s.open_form(g).ok();
            self.view = FormView::default();
        }
        (self.node, self.quest, self.jump) = (Some(g), quest, true);
        if quest.is_some() {
            self.unfolded.insert(g);
        }
        let mut up = self.tree.nodes.get(&g).and_then(|n| n.parent);
        // Broken data may have a loop of parents.
        for _ in 0..self.tree.nodes.len() {
            let Some(p) = up else { break };
            self.unfolded.insert(p);
            up = self.tree.nodes.get(&p).and_then(|n| n.parent);
        }
    }

    /// Write what was edited in the node. `false` if it could not be written.
    pub fn save(&mut self, s: &mut Session, out: &mut StoryOut) -> bool {
        let Some(f) = self.form.as_mut().filter(|f| f.is_changed() && f.editable) else { return true };
        match s.apply(f) {
            Ok(_) => {
                out.changed = true;
                self.form = s.open_form(f.form).ok();
                true
            }
            Err(e) => {
                out.error = Some(e.to_string());
                // Kept, it would be tried again every frame.
                f.value = f.original.clone();
                false
            }
        }
    }

    fn event_name(&self, e: [u8; 4]) -> String {
        self.events.iter().find(|x| x.0 == e).map_or_else(|| String::from_utf8_lossy(&e).into_owned(), |x| x.1.to_string())
    }

    fn name(&self, l: Line) -> String {
        if let Some(q) = l.quest {
            let id = &self.quests[&q];
            return if id.is_empty() { q.to_string() } else { id.clone() };
        }
        let n = &self.tree.nodes[&l.node];
        match n.event {
            Some(e) if n.edid.is_empty() => self.event_name(e),
            Some(e) => format!("{} ({})", self.event_name(e), n.edid),
            None if n.edid.is_empty() => l.node.to_string(),
            None => n.edid.clone(),
        }
    }

    /// The lines of the tree from the top down; `all` — the folded ones too.
    fn lines(&self, all: bool) -> Vec<Line> {
        let tops: Vec<GlobalId> = match self.event {
            None => self.tree.roots.clone(),
            Some(e) => self.tree.nodes.iter().filter(|(_, n)| n.event == Some(e)).map(|(g, _)| *g).collect(),
        };
        let mut stack: Vec<Line> = tops.iter().rev().map(|&node| Line { node, quest: None, depth: 0 }).collect();
        let mut out = Vec::new();
        while let Some(l) = stack.pop() {
            out.push(l);
            if l.quest.is_some() || !(all || self.unfolded.contains(&l.node)) || l.depth > self.tree.nodes.len() {
                continue;
            }
            let (n, depth) = (&self.tree.nodes[&l.node], l.depth + 1);
            stack.extend(n.quests.iter().rev().map(|q| Line { node: l.node, quest: Some(*q), depth }));
            stack.extend(n.children.iter().rev().map(|c| Line { node: *c, quest: None, depth }));
        }
        out
    }

    fn matches(&self) -> Vec<Line> {
        let want = self.find.trim().to_lowercase();
        if want.is_empty() {
            return Vec::new();
        }
        self.lines(true).into_iter().filter(|l| self.name(*l).to_lowercase().contains(&want)).collect()
    }

    /// Look for a text (`--tool story:ТЕКСТ`).
    pub fn search(&mut self, s: &Session, text: &str) {
        self.find = text.into();
        if !text.is_empty() {
            self.find_next(s);
            self.found = Some(self.matches());
        }
    }

    fn find_next(&mut self, s: &Session) {
        let all = self.lines(true);
        let at = all.iter().position(|l| Some(l.node) == self.node && l.quest == self.quest);
        let place = |l: &Line| all.iter().position(|x| x == l);
        let found = self.matches();
        if let Some(l) = found.iter().find(|l| place(l) > at).or(found.first()).copied() {
            self.choose(s, l.node, l.quest);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, s: &mut Session, generation: u64) -> StoryOut {
        let mut out = StoryOut::default();
        if self.read != Some(generation) {
            self.read = Some(generation);
            self.reread(s, &mut out);
        }
        let (mut act, mut pick) = (None, None);
        // The places of dialog 397: the first row, the tree and the properties under it take what the window has.
        let board = Board::new(ui);
        let whole = ui.available_rect_before_wrap();
        self.head(ui, board, s, &mut pick);
        let (low, side) = (whole.bottom() - 150.0 * UNIT.y, 7.0 * UNIT.x);
        let mut tree = egui::Rect::from_min_max(whole.min + egui::vec2(side, 19.0 * UNIT.y), egui::pos2(whole.right() - side, low - 4.0));
        if self.found.is_some() {
            let list = tree.with_min_x(tree.right() - 260.0);
            tree.max.x = list.left() - side;
            self.found(&mut ui.new_child(egui::UiBuilder::new().max_rect(list)), &mut pick);
        }
        self.lines_ui(&mut ui.new_child(egui::UiBuilder::new().max_rect(tree).layout(egui::Layout::top_down(egui::Align::Min))), &mut act, &mut pick, &mut out);
        let mut under = ui.new_child(egui::UiBuilder::new().max_rect(whole.with_min_y(low)).layout(egui::Layout::top_down(egui::Align::Min)));
        if let Some(f) = &mut self.form {
            let at = self.quest.and_then(|q| self.tree.nodes.get(&f.form)?.quests.iter().position(|x| *x == q));
            match at {
                Some(i) => _ = self.view.rows.insert(node::QUESTS.name, i),
                None => _ = self.view.rows.remove(node::QUESTS.name),
            }
            // Its conditions are shown in place of those of the node.
            if self.view.effect.as_ref().map(|q| q.form) != self.quest {
                self.view.effect = self.quest.and_then(|q| s.open_form(q).ok()).map(Box::new);
            }
            under.push_id(f.form.0, |ui| {
                egui::ScrollArea::both().id_salt("story_form").auto_shrink(false).show(ui, |ui| ui.add_enabled_ui(f.editable, |ui| forms::show(ui, s, f, &mut self.view)));
            });
            if self.view.press.take() == Some(Push::All) {
                self.view.all = true;
            }
        } else {
            under.label(RichText::new(tl("Choose a node")).weak());
        }
        ui.expand_to_include_rect(whole);
        self.ask(ui.ctx(), s, &mut out);
        if let Some(l) = pick {
            // What was edited belongs to the node chosen before.
            if self.save(s, &mut out) {
                let jump = self.jump;
                self.choose(s, l.node, l.quest);
                // A clicked line is already in sight.
                self.jump = jump;
            }
        }
        if let Some(a) = act {
            self.act(s, a, &mut out);
        } else if ui.ctx().memory(|m| m.focused()).is_none() && !ui.ctx().is_using_pointer() {
            self.save(s, &mut out);
        }
        if let Some(g) = self.view.open.take() {
            out.open = Some(g);
        }
        out
    }

    fn head(&mut self, ui: &mut Ui, b: Board, s: &Session, pick: &mut Option<Line>) {
        b.text(ui, (7, 4, 43, 10), tl("Event Type"), egui::Align::Min);
        // The ones that have a node.
        let mut have: Vec<_> = self.tree.nodes.values().filter_map(|n| n.event).map(|e| (self.event_name(e), e)).collect();
        have.sort();
        have.dedup();
        let shown = self.event.map_or_else(|| format!("({})", tl("all")), |e| self.event_name(e));
        let name = |i: usize| if i == 0 { format!("({})", tl("all")) } else { have[i - 1].0.clone() };
        let hit = b.at(ui, (52, 2, 172, 12), true, |ui| {
            let w = ui.available_width();
            combo_at(ui, "story_event", &shown, have.len() + 1, name, w).0
        });
        if let Some(i) = hit.flatten() {
            self.event = i.checked_sub(1).map(|i| have[i].1);
            if let Some((g, _)) = self.tree.nodes.iter().find(|(_, n)| self.event.is_some() && n.event == self.event) {
                self.unfolded.insert(*g);
                *pick = Some(Line { node: *g, quest: None, depth: 0 });
            }
        }
        if b.at(ui, (248, 2, 68, 14), true, |ui| button(ui, tl("Expand All")).clicked()) {
            self.unfolded = self.tree.nodes.keys().copied().collect();
        }
        if b.at(ui, (326, 2, 68, 14), true, |ui| button(ui, tl("Collapse All")).clicked()) {
            self.unfolded.clear();
        }
        let r = b.at(ui, (419, 2, 80, 14), true, |ui| ui.add_sized(ui.available_size(), egui::TextEdit::singleline(&mut self.find)));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if b.at(ui, (507, 2, 36, 14), true, |ui| button(ui, tl("Find Next")).clicked()) || enter {
            // The form is saved before another node takes its place.
            let was = (self.node, self.quest);
            if self.form.as_ref().is_none_or(|f| !f.is_changed()) {
                self.find_next(s);
            }
            if was != (self.node, self.quest) {
                ui.ctx().request_repaint();
            }
        }
        if b.at(ui, (552, 2, 40, 14), true, |ui| button(ui, tl("Find All")).clicked()) {
            self.found = Some(self.matches());
        }
        // What is typed is written before the window closes.
        if b.at(ui, (603, 2, 50, 14), true, |ui| button(ui, tl("OK")).clicked()) {
            self.done = true;
        }
    }

    fn lines_ui(&mut self, ui: &mut Ui, act: &mut Option<Act>, pick: &mut Option<Line>, out: &mut StoryOut) {
        let lines = self.lines(false);
        const ROW: f32 = 17.0;
        let mut area = egui::ScrollArea::both().id_salt("story_tree").auto_shrink(false);
        if std::mem::take(&mut self.jump)
            && let Some(i) = lines.iter().position(|l| Some(l.node) == self.node && l.quest == self.quest)
        {
            area = area.vertical_scroll_offset((i as f32 - 4.0).max(0.0) * ROW);
        }
        let (mut turned, mut cut) = (None, None);
        look::list(ui, 0.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        area.show_rows(ui, ROW, lines.len(), |ui, rows| {
            for l in &lines[rows] {
                let n = &self.tree.nodes[&l.node];
                let full = l.quest.is_none() && !(n.children.is_empty() && n.quests.is_empty());
                // Changed by the active plugin, as in the Object Window.
                let star = if l.quest.is_none() && n.plugin == self.active { " *" } else { "" };
                let on = self.node == Some(l.node) && self.quest == l.quest;
                let (turn, hit, r) = idle::line(ui, ROW, l.depth, full.then(|| self.unfolded.contains(&l.node)), &format!("{}{star}", self.name(*l)), on);
                if hit {
                    *pick = Some(*l);
                }
                if turn {
                    turned = Some(l.node);
                }
                let Some(q) = l.quest else {
                    r.context_menu(|ui| self.menu(ui, l.node, act, &mut cut));
                    continue;
                };
                if r.double_clicked() {
                    out.open = Some(q);
                }
            }
        });
        if let Some(g) = turned.filter(|g| !self.unfolded.remove(g)) {
            self.unfolded.insert(g);
        }
        self.cut = cut.or(self.cut);
    }

    /// The menu of a node: the window of the CK has no buttons for these.
    fn menu(&self, ui: &mut Ui, g: GlobalId, act: &mut Option<Act>, cut: &mut Option<GlobalId>) {
        let n = &self.tree.nodes[&g];
        let holds = n.sig.0 != *b"SMQN";
        let place = n.parent.and_then(|p| {
            let l = &self.tree.nodes.get(&p)?.children;
            Some((l.iter().position(|x| *x == g)?, l.len()))
        });
        for (on, t, a) in [
            (holds, "New Branch Node", Act::New(b"SMBN")),
            (holds, "New Quest Node", Act::New(b"SMQN")),
            (holds, "New Event Node", Act::New(b"SMEN")),
            (place.is_some_and(|p| p.0 > 0), "Move Up", Act::Shift(-1)),
            (place.is_some_and(|p| p.0 + 1 < p.1), "Move Down", Act::Shift(1)),
            (holds && self.cut.is_some_and(|c| c != g), "Paste", Act::Paste),
            (n.parent.is_some(), "Delete", Act::Delete),
        ] {
            if ui.add_enabled(on, egui::Button::new(tl(t))).clicked() {
                *act = Some(a);
                ui.close_menu();
            }
        }
        if ui.add_enabled(n.parent.is_some(), egui::Button::new(tl("Cut"))).clicked() {
            *cut = Some(g);
            ui.close_menu();
        }
    }

    fn found(&mut self, ui: &mut Ui, pick: &mut Option<Line>) {
        let Some(list) = &self.found else { return };
        let mut close = false;
        ui.horizontal(|ui| {
            ui.strong(format!("{}: {}", tl("Found"), list.len()));
            close = ui.small_button("✖").clicked();
        });
        let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        let mut jump = false;
        look::list(ui, 0.0);
        egui::ScrollArea::vertical().id_salt("story_matches").auto_shrink(false).show_rows(ui, h, list.len(), |ui, rows| {
            for l in &list[rows] {
                let on = self.node == Some(l.node) && self.quest == l.quest;
                if look::row(ui, on, self.name(*l)).clicked() {
                    *pick = Some(*l);
                    jump = true;
                }
            }
        });
        self.jump |= jump;
        if close {
            self.found = None;
        }
    }

    fn act(&mut self, s: &mut Session, a: Act, out: &mut StoryOut) {
        // What is typed in the node goes first: a step of its own.
        if !self.save(s, out) {
            return;
        }
        let Some(g) = self.node else { return };
        let r = match a {
            Act::New(sig) => {
                self.fresh = Some((sig, String::new(), self.events.first().map_or([0; 4], |e| e.0)));
                return;
            }
            Act::Shift(by) => {
                let Some(p) = self.tree.nodes[&g].parent else { return };
                let at = self.tree.nodes[&p].children.iter().position(|x| *x == g).unwrap_or(0);
                s.story_move(g, p, at.saturating_add_signed(by))
            }
            Act::Paste => {
                let Some(c) = self.cut else { return };
                s.story_move(c, g, usize::MAX).inspect(|_| {
                    self.cut = None;
                    self.unfolded.insert(g);
                })
            }
            Act::Delete => s.story_delete(g).inspect(|_| self.node = self.tree.nodes[&g].parent),
        };
        match r {
            Ok(()) => {
                out.changed = true;
                self.quest = None;
                self.reread(s, out);
                self.jump = true;
            }
            Err(e) => out.error = Some(e.to_string()),
        }
    }

    /// The window that asks for the ID of a new node.
    fn ask(&mut self, ctx: &egui::Context, s: &mut Session, out: &mut StoryOut) {
        let (Some((sig, id, event)), Some(parent)) = (&mut self.fresh, self.node) else { return };
        let (sig, mut done, mut keep) = (*sig, false, true);
        let title = tl(match sig {
            b"SMBN" => "New Branch Node",
            b"SMQN" => "New Quest Node",
            _ => "New Event Node",
        });
        look::dialog(ctx, "story_new", title, |ui| {
            ui.horizontal(|ui| {
                ui.label(tl("ID"));
                let r = ui.text_edit_singleline(id);
                done = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.memory(|m| m.focused()).is_none() && !done {
                    r.request_focus();
                }
            });
            if sig == b"SMEN" {
                ui.horizontal(|ui| {
                    ui.label(tl("Event Type"));
                    let shown = self.events.iter().find(|e| e.0 == *event).map_or("", |e| e.1);
                    egui::ComboBox::from_id_salt("story_new_event").selected_text(shown).width(220.0).show_ui(ui, |ui| {
                        for (e, name) in &self.events {
                            ui.selectable_value(event, *e, *name);
                        }
                    });
                });
            }
            look::buttons(ui, |ui| {
                done |= look::push_if(ui, !id.trim().is_empty(), "OK").clicked();
                keep = !look::push(ui, "Cancel").clicked();
            });
        });
        let (id, event) = (id.trim().to_string(), *event);
        if !keep {
            self.fresh = None;
        } else if done && !id.is_empty() {
            self.fresh = None;
            match s.story_add(parent, sig, &id, (sig == b"SMEN").then_some(event)) {
                Ok(g) => {
                    out.changed = true;
                    self.reread(s, out);
                    self.choose(s, g, None);
                }
                Err(e) => out.error = Some(e.to_string()),
            }
        }
    }
}

/// Whether forms of this type are edited in the tree.
pub fn is_node(sig: Sig) -> bool {
    NODES.contains(&&sig.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    #[test]
    fn story_window() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-story-window.esp".into()),
        })
        .unwrap();
        let (mut w, mut out) = (StoryWin::default(), StoryOut::default());
        w.go(&mut s, None, &mut out);
        let all = w.lines(true);
        let quests: usize = w.tree.nodes.values().map(|n| n.quests.len()).sum();
        assert_eq!(all.len(), w.tree.nodes.len() + quests);
        // Only the root is unfolded.
        assert_eq!(w.lines(false).len(), 1 + w.tree.nodes[&w.tree.roots[0]].children.len());
        let ctx = egui::Context::default();
        let draw = |w: &mut StoryWin, s: &mut Session| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let o = w.show(ui, s, 1);
                    assert!(!o.changed && o.error.is_none(), "{:?}", o.error);
                });
            });
        };
        // Find goes through every match and comes back to the first.
        w.find = "WERoad".into();
        let found = w.matches();
        assert!(found.len() > 2, "{}", found.len());
        for l in found.iter().chain(found.first()) {
            w.find_next(&s);
            assert_eq!((w.node, w.quest), (Some(l.node), l.quest));
            assert!(w.lines(false).iter().any(|x| x == l));
            draw(&mut w, &mut s);
        }
        w.found = Some(found);
        let kill = w.tree.nodes.iter().find(|(_, n)| n.event == Some(*b"KILL")).map(|(g, _)| *g).unwrap();
        w.event = Some(*b"KILL");
        assert_eq!(w.lines(false)[0].node, kill);
        // A branch is made, cut and put under another one.
        w.choose(&s, kill, None);
        let mut nodes = Vec::new();
        for id in ["TestA", "TestB"] {
            nodes.push(s.story_add(kill, b"SMBN", id, None).unwrap());
        }
        w.reread(&mut s, &mut out);
        w.cut = Some(nodes[1]);
        w.choose(&s, nodes[0], None);
        w.act(&mut s, Act::Paste, &mut out);
        assert_eq!(w.tree.nodes[&nodes[0]].children, [nodes[1]]);
        w.choose(&s, nodes[0], None);
        w.act(&mut s, Act::Shift(-1), &mut out);
        let l = &w.tree.nodes[&kill].children;
        assert_eq!(l[l.len() - 2], nodes[0]);
        draw(&mut w, &mut s);
        w.act(&mut s, Act::Delete, &mut out);
        assert_eq!((w.node, w.tree.nodes.contains_key(&nodes[1])), (Some(kill), false));
        assert!(out.error.is_none(), "{:?}", out.error);
    }
}
