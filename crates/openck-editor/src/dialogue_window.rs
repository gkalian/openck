//! The Dialogue window (Character → Filtered Dialogue…, docs/ck/dialogue.md): quests on the left, on the right a tab for
//! each category of topics with branches, topics and infos. An info opens in a window of its own.

use std::collections::{BTreeSet, HashMap};

use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{CATEGORIES, Form, RowState, SUBTYPES, Session, Talk, TalkInfo, VoiceLine};

use crate::batch::{Choices, form_combo, forms};
use crate::forms::{FormView, branch_flags, topic_head};
use crate::look;
use crate::i18n::tl;
use crate::voice_take::TakeWin;

#[derive(Default)]
pub struct TalkOut {
    pub open: Option<GlobalId>,
    pub changed: bool,
    pub error: Option<String>,
    pub status: Option<String>,
    /// Export the dialogue of the quest.
    pub export: Option<GlobalId>,
    /// A voice file was written: the list of the game's files is to be read again.
    pub files: bool,
}

/// What a name is asked for.
#[derive(Clone, Copy, PartialEq)]
enum Fresh {
    Branch,
    Topic,
}

/// An info that is dragged.
#[derive(Clone, Copy)]
struct Dragged(GlobalId);

enum Act {
    Ask(Fresh),
    /// Into a topic after an info; without one to its end.
    Move(GlobalId, GlobalId, Option<GlobalId>),
    Hear(GlobalId),
    NewInfo(GlobalId, Option<GlobalId>),
    Delete(GlobalId),
}

#[derive(Default)]
pub struct TalkWin {
    pub open: bool,
    read: Option<u64>,
    talk: Talk,
    rows: HashMap<GlobalId, TalkInfo>,
    find: String,
    pub quest: Option<GlobalId>,
    tab: usize,
    /// `None` — all topics of the tab.
    branch: Option<GlobalId>,
    topic: Option<GlobalId>,
    info: Option<GlobalId>,
    npcs: Choices,
    voices: Choices,
    npc: Option<GlobalId>,
    voice: Option<GlobalId>,
    /// The infos the filters leave.
    said: Option<BTreeSet<GlobalId>>,
    /// The chosen topic and branch as they are edited here.
    topic_form: Option<Form>,
    branch_form: Option<Form>,
    view: FormView,
    fresh: Option<(Fresh, String)>,
    /// Scroll the list of quests to the chosen one.
    jump: bool,
    /// Only the branches that start a talk.
    top_only: bool,
    /// Responses of a quest by all the voices that can say them, and the responses alone.
    assets: Option<(GlobalId, usize, usize)>,
    /// The voice files of an info, shown under the list.
    files: Option<(GlobalId, Vec<VoiceLine>)>,
    /// The window where a voice is recorded.
    take: Option<TakeWin>,
}

/// The path of a voice file without its extension.
fn stem(file: &str) -> &str {
    file.rsplit_once('.').map_or(file, |x| x.0)
}

/// Names of forms changed by the active plugin are marked with an asterisk, as in the Object Window.
fn name(edid: &str, form: GlobalId, state: RowState) -> String {
    let id = if edid.is_empty() { form.to_string() } else { edid.to_string() };
    if state == RowState::Untouched { id } else { format!("{id} *") }
}

impl TalkWin {
    /// Open at a quest by its editor ID and at a tab: `MQ101/2`.
    pub fn go(&mut self, s: &mut Session, at: &str) {
        self.open = true;
        let (quest, tab) = at.split_once('/').unwrap_or((at, ""));
        if quest.is_empty() {
            return;
        }
        self.reread(s);
        self.quest = self.talk.quests.iter().find(|q| q.edid.eq_ignore_ascii_case(quest)).map(|q| q.form);
        self.tab = tab.parse::<usize>().unwrap_or(0).min(CATEGORIES.len() - 1);
        self.topic = self.topics().first().copied();
        self.jump = true;
        self.take(s);
    }

    /// The window of a voice for the first response of an info (`--tool voice:FORMID`).
    pub fn record_first(&mut self, s: &Session, info: GlobalId) {
        self.open = true;
        self.take = s.voice_lines(info).into_iter().next().map(|l| TakeWin::new(l, s.voice_maker()));
    }

    /// Open with what an actor can say.
    pub fn of_actor(&mut self, s: &mut Session, npc: GlobalId) {
        self.open = true;
        self.reread(s);
        (self.npc, self.voice) = (Some(npc), None);
        self.said = Some(s.talk_said_by(&self.talk, self.npc, None));
        self.quest = self.quest.filter(|q| self.talk.topics.values().any(|t| t.quest == Some(*q) && self.seen(t.form)));
    }

    fn reread(&mut self, s: &mut Session) {
        self.talk = s.talk();
        self.rows.clear();
        self.assets = None;
        self.files = None;
        self.npcs = forms(s, &[Sig(*b"NPC_")]);
        self.voices = forms(s, &[Sig(*b"VTYP")]);
        if self.quest.is_some_and(|q| !self.talk.quests.iter().any(|x| x.form == q)) {
            self.quest = None;
        }
        self.branch = self.branch.filter(|b| self.talk.branches.contains_key(b));
        self.topic = self.topic.filter(|t| self.talk.topics.contains_key(t));
        self.view.stale();
        self.take(s);
    }

    /// Open the chosen topic and branch for editing.
    fn take(&mut self, s: &Session) {
        self.topic_form = self.topic.and_then(|t| s.open_form(t).ok());
        self.branch_form = self.branch.and_then(|b| s.open_form(b).ok());
    }

    /// Write what was edited in the topic and the branch. `false` if it could not be written.
    pub fn save(&mut self, s: &mut Session, out: &mut TalkOut) -> bool {
        let mut ok = true;
        for f in [&mut self.topic_form, &mut self.branch_form] {
            let Some(form) = f.as_mut().filter(|f| f.is_changed() && f.editable) else { continue };
            match s.apply(form) {
                Ok(_) => {
                    out.changed = true;
                    let g = form.form;
                    *f = s.open_form(g).ok();
                }
                Err(e) => {
                    out.error = Some(e.to_string());
                    // Kept, it would be tried again every frame.
                    form.value = form.original.clone();
                    ok = false;
                }
            }
        }
        ok
    }

    fn seen(&self, topic: GlobalId) -> bool {
        self.said.as_ref().is_none_or(|x| self.talk.topics[&topic].infos.iter().any(|i| x.contains(i)))
    }

    /// The topics of the quest on the tab, of the chosen branch if there is one.
    fn topics(&self) -> Vec<GlobalId> {
        let of = |t: &&openck_session::TalkTopic| {
            t.quest == self.quest && usize::from(t.category) == self.tab && (self.branch.is_none() || t.branch == self.branch)
        };
        let mut v: Vec<_> = self.talk.topics.values().filter(of).filter(|t| self.seen(t.form)).collect();
        v.sort_by_key(|t| (t.subtype, t.edid.to_lowercase()));
        v.into_iter().map(|t| t.form).collect()
    }

    pub fn show(&mut self, ui: &mut Ui, s: &mut Session, generation: u64) -> TalkOut {
        let mut out = TalkOut::default();
        if self.read != Some(generation) {
            self.read = Some(generation);
            self.reread(s);
        }
        let was = (self.quest, self.tab, self.branch, self.topic);
        let mut act = None;
        let whole = ui.available_rect_before_wrap();
        egui::SidePanel::left("talk_quests").resizable(true).default_width(230.0).show_inside(ui, |ui| self.left(ui, s, &mut out));
        egui::CentralPanel::default().show_inside(ui, |ui| {
            if self.quest.is_none() {
                ui.label(RichText::new(tl("Choose a quest")).weak());
                return;
            }
            self.tabs(ui);
            self.lists(ui, s, &mut act, &mut out);
        });
        ui.expand_to_include_rect(whole);
        self.end(ui, s, was, act, &mut out);
        self.record(ui.ctx(), &mut out);
        out
    }

    /// The same on a tab of the quest window: one quest and one category.
    pub fn page(&mut self, ui: &mut Ui, s: &mut Session, quest: GlobalId, tab: usize, generation: u64, out: &mut TalkOut) {
        if self.read != Some(generation) {
            self.read = Some(generation);
            self.reread(s);
        }
        if (self.quest, self.tab) != (Some(quest), tab) {
            self.save(s, out);
            (self.quest, self.tab) = (Some(quest), tab);
            (self.branch, self.topic, self.info) = (None, None, None);
            self.take(s);
        }
        let was = (self.quest, self.tab, self.branch, self.topic);
        let mut act = None;
        self.lists(ui, s, &mut act, out);
        self.end(ui, s, was, act, out);
        self.record(ui.ctx(), out);
    }

    /// Something typed is not in the plugin yet.
    pub fn pending(&self) -> bool {
        [&self.topic_form, &self.branch_form].into_iter().flatten().any(|f| f.editable && f.is_changed())
    }

    fn lists(&mut self, ui: &mut Ui, s: &Session, act: &mut Option<Act>, out: &mut TalkOut) {
        let id = ui.id();
        // Only these two have branches.
        if self.tab < 2 {
            egui::SidePanel::left(id.with("talk_branches")).resizable(true).default_width(190.0).show_inside(ui, |ui| self.branches(ui, act));
        }
        egui::SidePanel::left(id.with("talk_topics")).resizable(true).default_width(210.0).show_inside(ui, |ui| self.topic_list(ui, act));
        egui::CentralPanel::default().show_inside(ui, |ui| self.infos(ui, s, act, out));
    }

    fn end(&mut self, ui: &mut Ui, s: &mut Session, was: (Option<GlobalId>, usize, Option<GlobalId>, Option<GlobalId>), act: Option<Act>, out: &mut TalkOut) {
        self.ask(ui.ctx(), s, out);
        if let Some(a) = act {
            self.act(s, a, out);
        }
        if was != (self.quest, self.tab, self.branch, self.topic) {
            // What was edited belongs to the forms chosen before.
            self.save(s, out);
            self.take(s);
        } else if ui.ctx().memory(|m| m.focused()).is_none() && !ui.ctx().is_using_pointer() {
            self.save(s, out);
        }
        if let Some(g) = self.view.open.take() {
            out.open = Some(g);
        }
    }

    fn left(&mut self, ui: &mut Ui, s: &mut Session, out: &mut TalkOut) {
        ui.label(tl("Filter NPC"));
        let npc = form_combo(ui, "talk_npc", s, self.npc, &self.npcs);
        ui.label(tl("Filter Voice Type"));
        let voice = form_combo(ui, "talk_voice", s, self.voice, &self.voices);
        if npc.is_some() || voice.is_some() {
            self.npc = npc.unwrap_or(self.npc);
            self.voice = voice.unwrap_or(self.voice);
            self.said = (self.npc.is_some() || self.voice.is_some()).then(|| s.talk_said_by(&self.talk, self.npc, self.voice));
        }
        ui.horizontal(|ui| {
            ui.label(tl("Voice Assets"));
            if ui.add_enabled(self.quest.is_some(), egui::Button::new(tl("Calculate"))).clicked()
                && let Some(q) = self.quest
            {
                self.assets = Some((q, s.voice_assets(q), s.quest_lines(q)));
            }
            if let Some((_, files, lines)) = self.assets.filter(|a| Some(a.0) == self.quest) {
                ui.label(format!("{files} ({}: {lines})", tl("Responses")));
            }
        });
        if ui.add_enabled(self.quest.is_some(), egui::Button::new(tl("Export Dialogue"))).clicked() {
            out.export = self.quest;
        }
        ui.separator();
        ui.label(tl("View Quests"));
        ui.add(egui::TextEdit::singleline(&mut self.find).hint_text(tl("Filter")).desired_width(f32::INFINITY));
        let want = self.find.trim().to_lowercase();
        // Quests that say something to the filters.
        let heard: Option<BTreeSet<GlobalId>> =
            self.said.is_some().then(|| self.talk.topics.values().filter(|t| self.seen(t.form)).filter_map(|t| t.quest).collect());
        let list: Vec<usize> = (0..self.talk.quests.len())
            .filter(|&i| {
                let q = &self.talk.quests[i];
                (want.is_empty() || q.edid.to_lowercase().contains(&want)) && heard.as_ref().is_none_or(|h| h.contains(&q.form))
            })
            .collect();
        let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        let mut area = egui::ScrollArea::vertical().id_salt("quests").auto_shrink(false);
        if std::mem::take(&mut self.jump)
            && let Some(i) = list.iter().position(|&i| Some(self.talk.quests[i].form) == self.quest)
        {
            area = area.vertical_scroll_offset((i as f32 - 3.0).max(0.0) * (h + ui.spacing().item_spacing.y));
        }
        look::list(ui, 0.0);
        area.show_rows(ui, h, list.len(), |ui, rows| {
            for &i in &list[rows] {
                let q = &self.talk.quests[i];
                let r = look::row(ui, self.quest == Some(q.form), name(&q.edid, q.form, q.state));
                if r.double_clicked() {
                    out.open = Some(q.form);
                }
                if r.clicked() && self.quest != Some(q.form) {
                    self.quest = Some(q.form);
                    // The first tab that has something, if this one is empty.
                    if q.topics[self.tab] == 0 {
                        self.tab = q.topics.iter().position(|n| *n > 0).unwrap_or(self.tab);
                    }
                    (self.branch, self.topic, self.info) = (None, None, None);
                }
            }
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let counts = self.talk.quests.iter().find(|q| Some(q.form) == self.quest).map(|q| q.topics).unwrap_or_default();
        let text = |(i, t): (usize, &&'static str)| if counts[i] > 0 { format!("{} ({})", tl(t), counts[i]) } else { tl(t).to_string() };
        let names: Vec<String> = CATEGORIES.iter().enumerate().map(text).collect();
        let mut at = self.tab;
        look::tab_row(ui, &names, &mut at);
        if at != self.tab {
            self.tab = at;
            (self.branch, self.topic, self.info) = (None, None, None);
        }
    }

    fn branches(&mut self, ui: &mut Ui, act: &mut Option<Act>) {
        ui.horizontal(|ui| {
            ui.strong(tl("Branches"));
            if ui.small_button("➕").on_hover_text(tl("New Branch")).clicked() {
                *act = Some(Act::Ask(Fresh::Branch));
            }
            ui.checkbox(&mut self.top_only, tl("Top-level only"));
        });
        let mut v: Vec<_> = self.talk.branches.values().filter(|b| b.quest == self.quest && b.category as usize == self.tab).collect();
        v.retain(|b| self.said.is_none() || self.talk.topics.values().any(|t| t.branch == Some(b.form) && self.seen(t.form)));
        v.retain(|b| !self.top_only || b.flags & 1 != 0);
        v.sort_by_cached_key(|b| b.edid.to_lowercase());
        let mut chosen = self.branch;
        // Room for the data of the chosen branch.
        let below = if self.branch_form.is_some() { 130.0 } else { 4.0 };
        look::short_list(ui, 0.0, |ui| {
            egui::ScrollArea::vertical().id_salt("branches").auto_shrink(false).max_height((ui.available_height() - below).max(60.0)).show(ui, |ui| {
                if look::row(ui, chosen.is_none(), format!("({})", tl("all"))).clicked() {
                    chosen = None;
                }
                for b in v {
                    let r = look::row(ui, chosen == Some(b.form), name(&b.edid, b.form, b.state));
                    if r.clicked() {
                        chosen = Some(b.form);
                    }
                    r.context_menu(|ui| {
                        if ui.button(tl("New Branch")).clicked() {
                            *act = Some(Act::Ask(Fresh::Branch));
                            ui.close_menu();
                        }
                        if ui.button(tl("Delete")).clicked() {
                            *act = Some(Act::Delete(b.form));
                            ui.close_menu();
                        }
                    });
                }
            });
        });
        if chosen != self.branch {
            self.branch = chosen;
            self.topic = chosen.and_then(|b| self.talk.branches[&b].start);
            self.info = None;
        }
        if let Some(f) = &mut self.branch_form {
            ui.separator();
            ui.strong(tl("Branch Data"));
            ui.add_enabled_ui(f.editable, |ui| branch_flags(ui, f, &mut self.view));
            ui.label(tl("Starting Topic"));
            let topics = self.talk.topics.values().filter(|t| t.branch == self.branch);
            let list: Choices = topics.map(|t| (t.form, name(&t.edid, t.form, RowState::Untouched))).collect();
            let start = f.link(b"SNAM");
            let shown = list.iter().find(|(g, _)| Some(*g) == start).map_or_else(|| format!("({})", tl("none")), |(_, t)| t.clone());
            egui::ComboBox::from_id_salt("start").selected_text(shown).truncate().width(ui.available_width() - 8.0).show_ui(ui, |ui| {
                for (g, t) in &list {
                    if ui.selectable_label(Some(*g) == start, t).clicked()
                        && let Err(e) = f.set_link(b"SNAM", Some(*g))
                    {
                        ui.label(e.to_string());
                    }
                }
            });
        }
    }

    fn topic_list(&mut self, ui: &mut Ui, act: &mut Option<Act>) {
        ui.horizontal(|ui| {
            ui.strong(tl("Topics"));
            // A topic of these tabs always belongs to a branch.
            ui.add_enabled_ui(self.tab >= 2 || self.branch.is_some(), |ui| {
                if ui.small_button("➕").on_hover_text(tl("New Topic")).clicked() {
                    *act = Some(Act::Ask(Fresh::Topic));
                }
            });
        });
        let list = self.topics();
        let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        look::list(ui, 0.0);
        egui::ScrollArea::vertical().id_salt("topics").auto_shrink(false).show_rows(ui, h, list.len(), |ui, rows| {
            for g in &list[rows] {
                let t = &self.talk.topics[g];
                // Topics outside branches are known by what they are said at, and mostly have no ID.
                let sub = SUBTYPES.get(t.subtype as usize).map_or("?", |x| x.0);
                let text = match (self.tab < 2, t.edid.is_empty()) {
                    (true, _) => name(&t.edid, t.form, t.state),
                    (false, true) => name(sub, t.form, t.state),
                    (false, false) => format!("{sub}: {}", name(&t.edid, t.form, t.state)),
                };
                let r = look::row(ui, self.topic == Some(*g), text);
                if !t.text.is_empty() {
                    r.clone().on_hover_text(&t.text);
                }
                if r.dnd_hover_payload::<Dragged>().is_some() {
                    ui.painter().rect_stroke(r.rect, 0.0, ui.visuals().selection.stroke, egui::StrokeKind::Inside);
                }
                // On its own topic nothing is done: the order is changed in the list of infos.
                if let Some(i) = r.dnd_release_payload::<Dragged>().filter(|i| !t.infos.contains(&i.0)) {
                    *act = Some(Act::Move(i.0, *g, None));
                }
                if r.clicked() {
                    self.topic = Some(*g);
                    self.info = None;
                }
                r.context_menu(|ui| {
                    if ui.add_enabled(self.tab >= 2 || self.branch.is_some(), egui::Button::new(tl("New Topic"))).clicked() {
                        *act = Some(Act::Ask(Fresh::Topic));
                        ui.close_menu();
                    }
                    if ui.button(tl("Delete")).clicked() {
                        *act = Some(Act::Delete(*g));
                        ui.close_menu();
                    }
                });
            }
        });
    }

    fn infos(&mut self, ui: &mut Ui, s: &Session, act: &mut Option<Act>, out: &mut TalkOut) {
        let Some(topic) = self.topic.filter(|t| self.talk.topics.contains_key(t)) else {
            ui.label(RichText::new(tl("Choose a topic")).weak());
            return;
        };
        if let Some(f) = &mut self.topic_form {
            ui.add_enabled_ui(f.editable, |ui| topic_head(ui, s, f, &mut self.view));
        }
        let mut list = self.talk.topics[&topic].infos.clone();
        if let Some(said) = &self.said {
            list.retain(|i| said.contains(i));
        }
        let at = self.info.filter(|i| list.contains(i));
        ui.horizontal(|ui| {
            if ui.button(tl("New")).clicked() {
                *act = Some(Act::NewInfo(topic, at.or(self.talk.topics[&topic].infos.last().copied())));
            }
            if ui.add_enabled(at.is_some(), egui::Button::new(tl("Edit"))).clicked() {
                out.open = at;
            }
            if ui.add_enabled(at.is_some(), egui::Button::new(tl("Delete"))).clicked() {
                *act = at.map(Act::Delete);
            }
            if ui.add_enabled(at.is_some(), egui::Button::new(tl("Voice"))).clicked() {
                *act = at.map(Act::Hear);
            }
            ui.label(RichText::new(format!("{}: {}", tl("Infos"), list.len())).weak());
        });
        if self.files.as_ref().is_some_and(|f| Some(f.0) == at) {
            egui::TopBottomPanel::bottom(ui.id().with("talk_voice_files")).resizable(true).default_height(120.0).show_inside(ui, |ui| self.voice_files(ui, s, out));
        }
        let h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        const HEAD: [(&str, f32); 11] = [
            ("Info", 280.0),
            ("ID", 76.0),
            ("Editor ID", 90.0),
            ("Flags", 90.0),
            ("# Resp", 46.0),
            ("Speaker NPC", 100.0),
            ("Target NPC", 80.0),
            ("Is Voice Type", 100.0),
            ("In Faction", 90.0),
            ("Conditions", 260.0),
            ("Has Result Script", 60.0),
        ];
        look::list(ui, h);
        egui::ScrollArea::horizontal().id_salt("infos_scroll").show(ui, |ui| {
            let mut t = TableBuilder::new(ui).id_salt("infos").striped(true).resizable(true).auto_shrink(false).sense(egui::Sense::click_and_drag());
            for (_, w) in HEAD {
                t = t.column(Column::initial(w).at_least(30.0).clip(true));
            }
            t.header(h, |mut r| {
                for (t, _) in HEAD {
                    r.col(|ui| {
                        ui.strong(tl(t));
                    });
                }
            })
            .body(|body| {
                body.rows(h, list.len(), |mut row| {
                    let g = list[row.index()];
                    row.set_selected(self.info == Some(g));
                    let i = self.rows.entry(g).or_insert_with(|| s.talk_info(g));
                    let text = if i.text.trim().is_empty() { "EMPTY".into() } else { i.text.replace('\n', " | ") };
                    let text = if i.shared { format!("<<Shared>> {text}") } else { text };
                    let cells = [
                        text,
                        g.to_string(),
                        i.edid.clone(),
                        i.letters.clone(),
                        i.responses.to_string(),
                        i.speaker.clone(),
                        i.target.clone(),
                        i.voice.clone(),
                        i.faction.clone(),
                        i.conditions.replace('\n', " "),
                        if i.script { "Y".into() } else { String::new() },
                    ];
                    let tips = [(0, i.text.clone()), (9, i.conditions.clone())];
                    for (k, c) in cells.into_iter().enumerate() {
                        row.col(|ui| {
                            let r = ui.add(egui::Label::new(c).selectable(false).truncate());
                            if let Some((_, tip)) = tips.iter().find(|(n, tip)| *n == k && !tip.is_empty()) {
                                r.on_hover_text(tip);
                            }
                        });
                    }
                    let r = row.response();
                    // With a filter the neighbours of an info are not all seen.
                    r.dnd_set_drag_payload(Dragged(g));
                    if self.said.is_none()
                        && let Some(i) = r.dnd_release_payload::<Dragged>().filter(|i| i.0 != g)
                    {
                        // Down after the row it is let go on, up before it.
                        let place = |x: GlobalId| list.iter().position(|y| *y == x);
                        let (to, own) = (place(g).unwrap_or(0), place(i.0));
                        let after = if own.is_some_and(|o| o < to) { Some(g) } else { to.checked_sub(1).map(|n| list[n]) };
                        *act = Some(Act::Move(i.0, topic, after));
                    }
                    if r.clicked() || r.secondary_clicked() {
                        self.info = Some(g);
                    }
                    if r.double_clicked() {
                        out.open = Some(g);
                    }
                    r.context_menu(|ui| {
                        for (t, a) in [("Edit", 0), ("New", 1), ("Voice", 3), ("Delete", 2)] {
                            if ui.button(tl(t)).clicked() {
                                match a {
                                    0 => out.open = Some(g),
                                    1 => *act = Some(Act::NewInfo(topic, Some(g))),
                                    3 => *act = Some(Act::Hear(g)),
                                    _ => *act = Some(Act::Delete(g)),
                                }
                                ui.close_menu();
                            }
                        }
                    });
                })
            });
        });
    }

    /// The window of a take, and the row of its file once it is there.
    fn record(&mut self, ctx: &egui::Context, out: &mut TalkOut) {
        let Some(w) = &mut self.take else { return };
        if let Some(made) = w.show(ctx) {
            for l in self.files.iter_mut().flat_map(|f| &mut f.1).filter(|l| l.voice == w.line.voice && l.number == w.line.number && stem(&l.file) == stem(&made.file)) {
                (l.file, l.there) = (made.file.clone(), true);
            }
            out.status = Some(format!("{}: {}", tl("Voice saved"), made.file));
            out.files = true;
        }
        if !w.open {
            self.take = None;
        }
    }

    /// Who can say the chosen info, and the buttons to hear it and to record it.
    fn voice_files(&mut self, ui: &mut Ui, s: &Session, out: &mut TalkOut) {
        let Some((_, lines)) = &self.files else { return };
        let there = lines.iter().filter(|l| l.there).count();
        let (mut close, mut record) = (false, None);
        ui.horizontal(|ui| {
            ui.strong(tl("Voice"));
            ui.label(format!("{}: {there} / {}", tl("Files"), lines.len()));
            if ui.small_button(tl("Stop playing")).clicked() {
                crate::sound::stop();
            }
            close = ui.small_button("✖").clicked();
        });
        let h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        egui::ScrollArea::vertical().id_salt("voice_files").auto_shrink(false).show_rows(ui, h, lines.len(), |ui, rows| {
            for l in &lines[rows] {
                ui.horizontal(|ui| {
                    if ui.add_enabled(l.there, egui::Button::new("▶").small()).on_disabled_hover_text(tl("There is no file")).clicked()
                        && let Err(e) = crate::sound::play_file(s, &l.file)
                    {
                        out.error = Some(e);
                    }
                    if ui.small_button("⏺").on_hover_text(tl("Record Voice")).clicked() {
                        record = Some(l.clone());
                    }
                    ui.label(format!("{} · {}", l.number, l.voice));
                    ui.add(egui::Label::new(RichText::new(&l.text).weak()).truncate()).on_hover_text(&l.file);
                });
            }
        });
        if close {
            self.files = None;
        }
        if let Some(l) = record {
            self.take = Some(TakeWin::new(l, s.voice_maker()));
        }
    }

    fn act(&mut self, s: &mut Session, a: Act, out: &mut TalkOut) {
        // What is typed in the topic goes first: a step of its own.
        if !self.save(s, out) {
            return;
        }
        match a {
            Act::Ask(f) => self.fresh = Some((f, String::new())),
            Act::Hear(g) => {
                self.info = Some(g);
                self.files = Some((g, s.voice_lines(g)));
            }
            Act::Move(i, to, after) => {
                let own = self.talk.topics.get(&to).is_some_and(|t| t.infos.contains(&i));
                let r = if own { s.talk_put_info(i, to, after) } else { s.talk_move_info(i, to) };
                match r {
                    Ok(()) => out.changed = true,
                    Err(e) => out.error = Some(e.to_string()),
                }
            }
            Act::NewInfo(t, after) => match s.talk_new_info(t, after) {
                Ok(g) => {
                    self.info = Some(g);
                    out.open = Some(g);
                    out.changed = true;
                }
                Err(e) => out.error = Some(e.to_string()),
            },
            // As in the CK: a branch does not live without the topic it starts with.
            Act::Delete(g) if self.talk.branches.values().any(|b| b.start == Some(g)) => {
                out.error = Some(tl("This is the entry topic for a branch and cannot be deleted.").into());
            }
            Act::Delete(g) => match s.delete(g) {
                Ok(d) => {
                    out.changed = true;
                    let users = if d.users.is_empty() { String::new() } else { format!(". {}: {}", tl("Forms that refer to it"), d.users.len()) };
                    let what = if d.reverted { tl("The master's version is back") } else { tl("Deleted") };
                    out.status = Some(format!("{what}: {g}{users}"));
                }
                Err(e) => out.error = Some(e.to_string()),
            },
        }
    }

    /// The window that asks for the ID of a new branch or topic.
    fn ask(&mut self, ctx: &egui::Context, s: &mut Session, out: &mut TalkOut) {
        let (Some((what, id)), Some(quest)) = (&mut self.fresh, self.quest) else { return };
        let what = *what;
        let (mut done, mut keep) = (false, true);
        let title = if what == Fresh::Branch { tl("New Branch") } else { tl("New Topic") };
        look::dialog(ctx, "talk_new", title, |ui| {
            ui.horizontal(|ui| {
                ui.label(tl("ID"));
                let r = ui.text_edit_singleline(id);
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    done = true;
                } else {
                    r.request_focus();
                }
            });
            if what == Fresh::Branch {
                ui.label(RichText::new(tl("The starting topic gets the same ID with Topic at the end")).weak());
            }
            look::buttons(ui, |ui| {
                done |= look::push_if(ui, !id.trim().is_empty(), "OK").clicked();
                keep = !look::push(ui, "Cancel").clicked();
            });
        });
        let id = id.trim().to_string();
        if !keep {
            self.fresh = None;
        } else if done && !id.is_empty() {
            self.fresh = None;
            let tab = self.tab as u8;
            let r = match what {
                Fresh::Branch => s.talk_new_branch(quest, &id, &format!("{id}Topic"), tab).map(|(b, t)| (Some(b), t)),
                Fresh::Topic => {
                    // The first subtype of the tab; the list next to the text changes it.
                    let sub = SUBTYPES.iter().position(|x| x.1 == tab).unwrap_or(0) as u16;
                    s.talk_new_topic(quest, self.branch, &id, sub, tab).map(|t| (self.branch, t))
                }
            };
            match r {
                Ok((b, t)) => {
                    out.changed = true;
                    self.talk = s.talk();
                    (self.branch, self.topic, self.info) = (b, Some(t), None);
                }
                Err(e) => out.error = Some(e.to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{folder, game, rec};

    /// The columns of the list of infos, and the topic a branch starts with.
    #[test]
    fn infos_as_the_ck_lists_them() {
        let id = |v: u32| v.to_le_bytes().to_vec();
        let ask = |value: f32, function: u16, param: u32, on: u32| {
            let mut b = vec![0; 4];
            b.extend(value.to_le_bytes());
            b.extend(function.to_le_bytes());
            b.extend([0; 2]);
            for x in [param, 0, on, 0, u32::MAX] {
                b.extend(x.to_le_bytes());
            }
            (b"CTDA", b)
        };
        let quest: Vec<(&[u8; 4], Vec<u8>)> =
            vec![(b"DNAM", vec![0; 12]), (b"NEXT", vec![]), (b"ANAM", id(1)), (b"ALST", id(0)), (b"ALID", b"Man\0".to_vec()), (b"FNAM", id(0)), (b"ALED", vec![])];
        let flags = [0x4000u16 | 0x100 | 0x80 | 0x20 | 0x10 | 7, 2731].map(u16::to_le_bytes).concat();
        let list = vec![
            rec(b"QUST", 0x810, "Quest", quest),
            rec(b"NPC_", 0x811, "Bob", vec![]),
            rec(b"FACT", 0x812, "Guild", vec![]),
            rec(b"VTYP", 0x813, "", vec![]),
            rec(b"DLBR", 0x814, "Branch", vec![(b"QNAM", id(0x810)), (b"SNAM", id(0x815))]),
            rec(b"DIAL", 0x815, "Topic", vec![(b"QNAM", id(0x810)), (b"BNAM", id(0x814)), (b"DATA", vec![0; 4]), (b"SNAM", b"CUST".to_vec())]),
            rec(
                b"INFO",
                0x816,
                "",
                vec![
                    (b"ENAM", flags),
                    ask(0.0, 72, 0x811, 0),
                    ask(1.0, 72, 0x812, 0),
                    ask(1.0, 566, 0, 0),
                    ask(1.0, 566, 7, 1),
                    ask(1.0, 426, 0x813, 0),
                    ask(1.0, 71, 0x812, 1),
                    (b"RNAM", b"Hi\0".to_vec()),
                ],
            ),
        ];
        let mut s = game("infos", list);
        let i = s.talk_info(GlobalId(0x816));
        assert_eq!(i.letters, "EGSIPCWVFO(1.00)");
        assert_eq!([&i.speaker[..], &i.target, &i.voice, &i.faction], ["NOT Bob Alias: Man", "INVALID ALIAS", "(00000813)", ""]);

        let mut w = TalkWin { talk: s.talk(), ..TalkWin::default() };
        let mut out = TalkOut::default();
        w.act(&mut s, Act::Delete(GlobalId(0x815)), &mut out);
        assert!(out.error.is_some() && !out.changed);
        w.act(&mut s, Act::Hear(GlobalId(0x816)), &mut out);
        assert_eq!(w.files.as_ref().map(|f| f.0), Some(GlobalId(0x816)));
        let _ = std::fs::remove_dir_all(folder("infos"));
    }
}
