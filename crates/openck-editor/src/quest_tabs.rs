//! The tabs of the quest window that hold forms of their own (docs/ck/form-windows.md#квест): Dialogue Views, the topics
//! by their categories and the scenes with their board; and the buttons of Quest Data about dialogue and scripts.
//!
//! Topics are written as in the Dialogue window, when the choice changes; the scene goes with the quest's OK and Apply,
//! or when another scene is chosen.

use eframe::egui::{self, Align, Align2, Color32, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use openck_plugins::GlobalId;
use openck_session::{Form, Session, ViewNode, view_nodes};

use crate::dialogue_window::{TalkOut, TalkWin};
use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::W::{Id, Own, Place, Press, Text};
use crate::layout::{At, Board, Layout, Push, button, note};
use crate::list_box::{self, Can, Col};
use crate::look::{buttons, dialog_of, push, push_if};

/// The scene chosen on the tab Scenes.
struct Nested {
    form: Form,
    view: FormView,
    /// The session has changed: it is read again unless it is being edited.
    old: bool,
}

/// The picture of a dialogue view.
struct Picture {
    view: GlobalId,
    nodes: Vec<ViewNode>,
    links: Vec<(usize, usize, usize)>,
    all_text: bool,
    /// Made in the active plugin: it can be edited.
    own: bool,
    /// A node that is being moved and how far.
    drag: Option<(usize, egui::Vec2)>,
    /// What the menu offers to add: read when it is opened.
    rest: Option<[Vec<(GlobalId, String)>; 2]>,
    /// The info the menu was opened on.
    info: Option<GlobalId>,
}

/// What was done on the canvas.
enum Did {
    Open(GlobalId),
    Move(usize, [f32; 2]),
    Put(GlobalId),
    Take(GlobalId),
    Refresh,
    NewBranch,
    /// At a branch or a topic, and the info that is to lead to the new one.
    NewTopic(Option<GlobalId>, Option<GlobalId>),
    NewInfo(GlobalId, Option<GlobalId>),
    Erase(GlobalId),
    CopyInfo(GlobalId),
    MoveInfo(GlobalId),
    /// The branches of the view that go with one: they are asked about, then taken out, or that one is deleted.
    Branch(GlobalId, bool),
    Kind(u8),
    /// From an info to a topic: there is to be a link, or none.
    Link(GlobalId, GlobalId, bool),
    WalkAway(GlobalId, GlobalId, bool),
    Invisible(GlobalId, GlobalId, bool),
}

enum Ask {
    Recompile,
    Voices(Vec<(GlobalId, String)>),
    NewView(String),
    DropView(GlobalId),
    /// In a view.
    NewBranch(GlobalId, String),
    /// In a view, at a branch or a topic, from an info.
    NewTopic(GlobalId, Option<GlobalId>, Option<GlobalId>, String, Vec<u16>, usize),
    /// Of a view: a branch, whether it is deleted, and how many go with it.
    Joined(GlobalId, GlobalId, bool, usize),
    /// Of a view: an info, whether only topics of the same type are listed, the topics and the chosen one.
    MoveInfo(GlobalId, GlobalId, bool, Vec<(GlobalId, String)>, usize),
}

/// What the quest window holds besides the quest.
#[derive(Default)]
pub struct Parts {
    talk: Option<Box<TalkWin>>,
    scene: Option<Box<Nested>>,
    views: Option<Vec<(GlobalId, String)>>,
    view: Option<GlobalId>,
    picture: Option<Picture>,
    zoom: Option<f32>,
    lines: Option<usize>,
    assets: Option<usize>,
    ask: Option<Ask>,
    /// The number of the last change of the session.
    pub generation: u64,
    /// For the application: what to open, to say and to compile.
    pub out: TalkOut,
    pub compile: Vec<String>,
}

impl Parts {
    pub fn stale(&mut self) {
        if let Some(n) = &mut self.scene {
            n.old = true;
            n.view.stale();
        }
        (self.views, self.picture, self.lines, self.assets) = (None, None, None, None);
    }

    /// Something here is not in the plugin yet.
    pub fn pending(&self) -> bool {
        self.talk.as_ref().is_some_and(|t| t.pending()) || self.scene.as_ref().is_some_and(|n| n.form.is_changed() || n.view.has_code())
    }

    /// Put it there. `false` if something was not written; why is in `out`.
    pub fn write(&mut self, s: &mut Session) -> bool {
        self.write_talk(s) & self.write_scene(s)
    }

    fn write_talk(&mut self, s: &mut Session) -> bool {
        self.talk.as_mut().is_none_or(|t| !t.pending() || t.save(s, &mut self.out))
    }

    fn write_scene(&mut self, s: &mut Session) -> bool {
        let Some(n) = &mut self.scene else { return true };
        if !n.form.editable {
            return true;
        }
        let wrote = !n.view.has_code() || n.view.write_code(s, &mut n.form);
        self.compile.extend(n.view.compile.take());
        if !wrote {
            self.out.error = n.view.error.take();
            return false;
        }
        if !n.form.is_changed() {
            return true;
        }
        match s.apply(&n.form).and_then(|_| s.open_form(n.form.form)) {
            Ok(f) => {
                n.form = f;
                self.out.changed = true;
                true
            }
            Err(e) => {
                self.out.error = Some(e.to_string());
                false
            }
        }
    }

    fn choose(&mut self, s: &mut Session, scene: GlobalId) {
        if self.scene.as_ref().is_some_and(|n| n.form.form == scene) || !self.write_scene(s) {
            return;
        }
        match s.open_form(scene) {
            Ok(form) => {
                self.scene = Some(Box::new(Nested { form, view: FormView::default(), old: false }));
            }
            Err(e) => self.out.error = Some(e.to_string()),
        }
    }
}

// ---- Topics ----

/// The topics of a category.
pub fn talk<const TAB: usize>(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    ui.set_style(ui.ctx().style());
    let mut t = view.parts.talk.take().unwrap_or_default();
    let generation = view.parts.generation;
    let mut inner = ui.new_child(UiBuilder::new().max_rect(ui.max_rect()).layout(egui::Layout::top_down(Align::Min)));
    t.page(&mut inner, s, form.form, TAB, generation, &mut view.parts.out);
    view.parts.talk = Some(t);
}

/// What is typed in a topic is written when its tab is left: called for the other tabs.
pub fn left(s: &mut Session, view: &mut FormView, name: &str) {
    if view.parts.talk.is_some() && !openck_session::CATEGORIES.contains(&name) {
        view.parts.write_talk(s);
    }
}

// ---- Scenes ----

const LIST: (i16, i16, i16, i16) = (9, 9, 126, 404);
/// The scene to show first, by its number: for `--tool form:ID/8=Scenes:2`.
pub const SCENES: &str = "Scenes";

pub fn scenes(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let quest = form.form;
    if let Some(i) = view.rows.remove(SCENES) {
        let g = s.scenes_of(quest).get(i).map(|x| x.0);
        g.into_iter().for_each(|g| view.parts.choose(s, g));
    }
    // It was deleted or changed elsewhere.
    if let Some(n) = view.parts.scene.as_mut().filter(|n| n.old && !n.form.is_changed()) {
        match s.open_form(n.form.form) {
            Ok(f) => (n.form, n.old) = (f, false),
            Err(_) => view.parts.scene = None,
        }
    }
    let mut open = None;
    match view.parts.scene.take() {
        Some(mut n) => {
            // References are asked for by the window, not by the tab.
            std::mem::swap(&mut n.view.refs, &mut view.refs);
            crate::layout::part(ui, s, &mut n.form, &mut n.view, crate::scene_dialogs::on_tab());
            std::mem::swap(&mut n.view.refs, &mut view.refs);
            open = n.view.open.take();
            view.moved |= std::mem::take(&mut n.view.moved);
            view.error = n.view.error.take().or(view.error.take());
            view.parts.compile.extend(n.view.compile.take());
            view.parts.scene = Some(n);
        }
        None => {
            let b = Board::new(ui);
            b.at(ui, LIST, true, |ui| crate::scene_list::of_quest(ui, s, quest, None, view));
            let was = view.open.take();
            open = was.or(open);
            let v = ui.visuals().clone();
            // The controls are there from the start, grey until a scene is chosen.
            let mut empty = String::new();
            b.text(ui, (155, 16, 10, 10), tl("ID"), Align::Min);
            b.at(ui, (168, 14, 103, 12), false, |ui| ui.add_sized(ui.available_size(), egui::TextEdit::singleline(&mut empty)));
            for (place, text) in [((290, 15, 58, 13), "Edit Data"), ((357, 14, 103, 13), "Edit Actor Behavior"), ((690, 14, 103, 13), "Edit Actor Flags"), ((449, 391, 12, 13), "+"), ((467, 391, 12, 13), "-")] {
                b.at(ui, place, false, |ui| crate::layout::button(ui, tl(text)));
            }
            for (place, text) in [((473, 12, 53, 17), "Begin on quest start"), ((538, 13, 52, 17), "Stop quest on end"), ((595, 16, 87, 11), "Interruptible"), ((486, 390, 58, 14), "Show all text")] {
                b.at(ui, place, false, |ui| crate::layout::tick(ui, &mut false, text));
            }
            ui.painter().rect(b.rect((152, 37, 644, 352)), 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
        }
    }
    if let Some(g) = open {
        if s.scenes_of(quest).iter().any(|x| x.0 == g) {
            view.parts.choose(s, g);
        } else {
            view.open = Some(g);
        }
    }
}

// ---- Dialogue Views ----

/// The view to show first, by its number, as [`SCENES`].
pub const VIEWS: &str = "Dialogue Views";

pub fn views(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let quest = form.form;
    let b = Board::new(ui);
    b.text(ui, (9, 7, 84, 10), tl("Dialog Views"), Align::Min);
    let list = view.parts.views.get_or_insert_with(|| s.views_of(quest)).clone();
    if let Some(x) = view.rows.remove(VIEWS).and_then(|i| list.get(i)) {
        view.parts.view = Some(x.0);
    }
    let cur = view.parts.view.and_then(|g| list.iter().position(|x| x.0 == g));
    const COLS: [Col; 2] = [Col { title: "EditorID", share: 0.58, center: false }, Col { title: "FormID", share: 0.42, center: false }];
    let can = Can { new: &["New"], delete: true, open: true, ..Can::default() };
    let out = b.at(ui, (7, 18, 147, 380), true, |ui| {
        let (id, size) = (ui.id().with("views"), ui.available_size());
        list_box::show(ui, id, size, &COLS, list.len(), cur.unwrap_or(usize::MAX), can, &mut |i, c| {
            if c == 0 { list[i].1.clone().into() } else { format!("{:08X}", list[i].0.0).into() }
        })
    });
    if let Some(x) = list.get(out.row) {
        view.parts.view = Some(x.0);
    }
    if out.new.is_some() {
        view.parts.ask = Some(Ask::NewView(String::new()));
    } else if let Some(x) = out.delete.and_then(|i| list.get(i)) {
        view.parts.ask = Some(Ask::DropView(x.0));
    }
    let area = b.rect((169, 7, 633, 371));
    paper(ui, area);
    if let Some(g) = view.parts.view.filter(|g| list.iter().any(|x| x.0 == *g)) {
        picture(ui, area, s, quest, view, g);
        all_text(ui, &b, s, view, g);
    }
    zoom(ui, &b, view, [(431, 385, 12, 13), (449, 385, 12, 13)]);
    asked(ui, s, quest, view);
}

fn paper(ui: &Ui, area: Rect) {
    let v = ui.visuals();
    ui.painter().rect(area, 0.0, v.extreme_bg_color, v.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
}

fn zoom(ui: &mut Ui, b: &Board, view: &mut FormView, places: [(i16, i16, i16, i16); 2]) {
    for (place, t, by) in [(places[0], "+", 1.25), (places[1], "-", 0.8)] {
        if b.at(ui, place, true, |ui| button(ui, t).clicked()) {
            view.parts.zoom = Some((view.parts.zoom.unwrap_or(1.0) * by).clamp(0.2, 3.0));
        }
    }
}

/// Whether a branch of the picture starts with the topic: it does not live without it.
fn starts(s: &Session, view: &FormView, g: GlobalId) -> bool {
    let nodes = view.parts.picture.iter().flat_map(|p| &p.nodes);
    nodes.filter(|n| n.branch).filter_map(|n| s.open_form(n.form?).ok()).any(|b| b.link(b"SNAM") == Some(g))
}

/// The picture of a view in its place. What is done on it is written at once; `true` if something was.
fn picture(ui: &mut Ui, area: Rect, s: &mut Session, quest: GlobalId, view: &mut FormView, g: GlobalId) -> bool {
        if view.parts.picture.as_ref().is_none_or(|p| p.view != g) {
            let (nodes, links) = view_nodes(s, quest, g);
            let all_text = s.open_form(g).ok().and_then(|f| f.bytes(b"DNAM")).is_some_and(|b| b.first().is_some_and(|x| *x != 0));
            view.parts.picture = Some(Picture { view: g, nodes, links, all_text, own: s.view_own(g), drag: None, rest: None, info: None });
        }
        let zoom = view.parts.zoom.unwrap_or(1.0);
        let did = view.parts.picture.as_mut().and_then(|p| canvas(ui, area.shrink(1.0), s, quest, p, zoom));
        let r = match did {
            None => None,
            Some(Did::Open(g)) => {
                view.open = Some(g);
                None
            }
            Some(Did::Move(i, to)) => Some(s.view_place(g, i, to)),
            Some(Did::Put(x)) => Some(s.view_put(g, x)),
            Some(Did::Take(x)) => Some(s.view_take(g, x)),
            Some(Did::Refresh) => Some(s.view_refresh(g)),
            Some(Did::NewBranch) => {
                view.parts.ask = Some(Ask::NewBranch(g, String::new()));
                None
            }
            Some(Did::NewTopic(near, info)) => {
                view.parts.ask = Some(Ask::NewTopic(g, near, info, String::new(), s.view_subtypes(g, near), 0));
                None
            }
            Some(Did::NewInfo(topic, after)) => Some(s.view_new_info(g, topic, after).map(|x| view.open = Some(x))),
            Some(Did::Erase(x)) if starts(s, view, x) => Some(Err(openck_session::Error::Other(tl("This is the entry topic for a branch and cannot be deleted.").into()))),
            Some(Did::Erase(x)) => Some(s.view_erase(g, x)),
            Some(Did::CopyInfo(x)) => Some(s.view_copy_info(g, x).map(drop)),
            Some(Did::MoveInfo(x)) => {
                view.parts.ask = Some(Ask::MoveInfo(g, x, true, s.view_targets(quest, x, true), usize::MAX));
                None
            }
            Some(Did::Branch(b, erase)) => {
                let n = s.view_joined(g, b).len();
                if n > 1 {
                    view.parts.ask = Some(Ask::Joined(g, b, erase, n - 1));
                    None
                } else {
                    Some(if erase { s.view_erase(g, b) } else { s.view_take(g, b) })
                }
            }
            Some(Did::Kind(k)) => Some(s.view_set_kind(g, k)),
            Some(Did::WalkAway(info, topic, on)) => Some(s.view_walk_away(g, info, topic, on)),
            Some(Did::Invisible(info, topic, on)) => Some(s.view_invisible(g, info, topic, on)),
            Some(Did::Link(info, topic, on)) => Some(s.view_link(g, info, topic, on)),
        };
        match r {
            None => return false,
            Some(Ok(())) => {
                view.parts.picture = None;
                view.parts.out.changed = true;
            }
            Some(Err(e)) => view.parts.out.error = Some(e.to_string()),
        }
        view.parts.out.changed
}

// ---- The window of a view ----

/// The picture of the view whose window this is. The name typed in the window is not lost by an edit of the picture:
/// both are of one record, so the edit waits for OK or Apply.
pub fn own_view(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let area = ui.max_rect();
    paper(ui, area);
    let Some(quest) = form.link(b"QNAM") else {
        ui.label(tl("The view has no quest"));
        return;
    };
    let mut inner = ui.new_child(UiBuilder::new().max_rect(area));
    if form.is_changed() {
        inner.disable();
    }
    let was = std::mem::take(&mut view.parts.out.changed);
    picture(&mut inner, area, s, quest, view, form.form);
    asked(ui, s, quest, view);
    let now = std::mem::replace(&mut view.parts.out.changed, was);
    view.parts.out.changed |= now;
    if now
        && let Ok(f) = s.open_form(form.form)
    {
        *form = f;
    }
}

pub fn own_zoom<const IN: bool>(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let (t, by) = if IN { ("+", 1.25) } else { ("-", 0.8) };
    if button(ui, t).clicked() {
        view.parts.zoom = Some((view.parts.zoom.unwrap_or(1.0) * by).clamp(0.2, 3.0));
    }
}

pub fn own_text(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = form.bytes(b"DNAM").is_some_and(|b| b.first().is_some_and(|x| *x != 0));
    if crate::layout::tick(ui, &mut on, "Show all text") {
        view.note(form.set_bytes(b"DNAM", Some(&[u8::from(on)])));
    }
    if let Some(p) = &mut view.parts.picture {
        p.all_text = on;
    }
}

pub fn own_quest(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if let Some(q) = form.link(b"QNAM") {
        let name = s.editor_id(q);
        if ui.add(egui::Label::new(egui::RichText::new(&name).underline()).truncate().sense(Sense::click())).on_hover_text(name).clicked() {
            view.open = Some(q);
        }
    }
}

/// The dialog 5505 has only the picture, the zoom and OK; the rest of the lower row is ours.
#[rustfmt::skip]
static VIEW_AT: [At; 12] = [
    At((5, 4, 644, 352), Own(own_view)),
    At((7, 360, 12, 13), Own(own_zoom::<true>)),
    At((25, 360, 12, 13), Own(own_zoom::<false>)),
    At((44, 362, 14, 10), Text("ID", Align::Max)),
    At((62, 360, 130, 13), Id),
    At((198, 362, 34, 10), Text("Quest", Align::Max)),
    At((236, 362, 100, 10), Own(own_quest)),
    At((342, 361, 80, 11), Own(own_text)),
    At((426, 361, 64, 11), Press(Push::All)),
    At((492, 359, 50, 14), Press(Push::Apply)),
    At((546, 359, 50, 14), Press(Push::Cancel)),
    At((600, 359, 50, 14), Press(Push::Ok)),
];

pub static VIEW: Layout = Layout { sig: b"DLVW", size: [654.0, 378.0], top: &[&[Place(&VIEW_AT)]], pages: &[] };

fn all_text(ui: &mut Ui, b: &Board, s: &mut Session, view: &mut FormView, g: GlobalId) {
    let Some(p) = &mut view.parts.picture else { return };
    let mut on = p.all_text;
    if !b.at(ui, (468, 384, 100, 14), true, |ui| ui.checkbox(&mut on, tl("Show all text")).changed()) {
        return;
    }
    p.all_text = on;
    let r = s.open_form(g).and_then(|mut f| {
        f.set_bytes(b"DNAM", Some(&[u8::from(on)]))?;
        s.apply(&f)
    });
    match r {
        Ok(changed) => view.parts.out.changed |= changed,
        Err(e) => view.parts.out.error = Some(e.to_string()),
    }
}

/// The nodes of a view with their links; a double click opens the topic or the info. In a view of the active plugin the
/// nodes are moved, branches and topics come from the menu or from the Object Window.
fn canvas(ui: &mut Ui, area: Rect, s: &mut Session, quest: GlobalId, p: &mut Picture, zoom: f32) -> Option<Did> {
    let mut hit = None;
    let mut inner = ui.new_child(UiBuilder::new().id_salt(("canvas", p.view.0)).max_rect(area));
    inner.set_clip_rect(area.intersect(ui.clip_rect()));
    let least = p.nodes.iter().fold(pos2(f32::MAX, f32::MAX), |m, n| m.min(pos2(n.at[0], n.at[1])));
    let k = zoom;
    let place = |n: &ViewNode| Rect::from_min_size(((pos2(n.at[0], n.at[1]) - least) * k + vec2(12.0, 12.0)).to_pos2(), vec2(n.at[2], n.at[3]) * k);
    let size = p.nodes.iter().fold(vec2(0.0, 0.0), |m, n| m.max(place(n).max.to_vec2())) + vec2(24.0, 24.0);
    egui::ScrollArea::both().auto_shrink([false, false]).drag_to_scroll(true).show(&mut inner, |ui| {
        let (whole, _) = ui.allocate_exact_size(size.max(ui.available_size()), Sense::hover());
        let back = ui.interact(whole, ui.id().with("back"), if p.own { Sense::click() } else { Sense::hover() });
        let v = ui.visuals().clone();
        let ink = v.widgets.inactive.fg_stroke.color;
        let font = egui::FontId::proportional((11.0 * zoom).clamp(5.0, 22.0));
        let to = |r: Rect| r.translate(whole.min.to_vec2());
        let row_height = 16.0 * k;
        // The node being moved, and with a frame its topics.
        let held: Vec<usize> = p.drag.map_or(Vec::new(), |(i, _)| {
            let a = place(&p.nodes[i]);
            let with = |n: &ViewNode| p.nodes[i].branch && !n.branch && a.contains(place(n).center());
            p.nodes.iter().enumerate().filter(|(j, n)| *j == i || with(n)).map(|x| x.0).collect()
        });
        let shift = p.drag.map_or(vec2(0.0, 0.0), |d| d.1);
        let place = |i: usize| to(place(&p.nodes[i])).translate(if held.contains(&i) { shift } else { vec2(0.0, 0.0) });
        let sense = if p.own { Sense::click_and_drag() } else { Sense::click() };
        // The top of a row of a topic.
        let row_top = |n: &ViewNode, r: usize| (n.caption + n.heights.iter().take(r).sum::<f32>()) * k;
        let mut drag = p.drag;
        let mut moved = None;
        let mut pull = |i: usize, r: &egui::Response| {
            if r.dragged() {
                drag = Some((i, drag.filter(|d| d.0 == i).map_or(vec2(0.0, 0.0), |d| d.1) + r.drag_delta()));
            }
            if r.drag_stopped()
                && let Some((_, by)) = drag.take()
            {
                moved = Some(Did::Move(i, [p.nodes[i].at[0] + by.x / k, p.nodes[i].at[1] + by.y / k]));
            }
        };
        let mut info = p.info;
        if back.secondary_clicked() {
            info = None;
        }
        let mut menus: Vec<(egui::Response, Option<(GlobalId, bool)>)> = vec![(back, None)];
        let paint = ui.painter().clone();
        let text = |r: Rect, t: &str, color: Color32| {
            let r = r.shrink2(vec2(4.0 * k, 0.0));
            let mut job = egui::text::LayoutJob::simple(t.replace("<b>", "").replace("</b>", "").replace(['\r', '\n'], " "), font.clone(), color, r.width().max(1.0));
            job.wrap.max_rows = ((r.height() / (font.size * 1.25)) as usize).max(1);
            let g = paint.layout_job(job);
            paint.with_clip_rect(r.intersect(ui.clip_rect())).galley(Align2::LEFT_CENTER.anchor_size(r.left_center(), g.size()).min, g, color);
        };
        // The frames of branches lie under the topics.
        for (i, n) in p.nodes.iter().enumerate().filter(|(_, n)| n.branch) {
            let r = place(i);
            let hold = ui.interact(r, ui.id().with(("frame", i)), sense);
            pull(i, &hold);
            if hold.double_clicked() {
                hit = n.form.map(Did::Open);
            }
            if hold.secondary_clicked() {
                info = None;
            }
            menus.push((hold, n.form.map(|g| (g, n.branch))));
            paint.rect(r, 4.0, v.faint_bg_color, Stroke::new(1.0_f32, v.weak_text_color()), egui::StrokeKind::Inside);
            text(Rect::from_min_size(r.min, vec2(r.width(), row_height)), &n.title, v.strong_text_color());
        }
        for (from, row, target) in &p.links {
            let Some(n) = p.nodes.get(*from).filter(|_| *target < p.nodes.len()) else { continue };
            let (a, z) = (place(*from), place(*target));
            let y = n.heights.get(*row).map_or(a.center().y, |h| (a.top() + row_top(n, *row) + h * k / 2.0).min(a.bottom()));
            let back = z.center().x < a.center().x;
            let (start, end) = (pos2(if back { a.left() } else { a.right() }, y), pos2(if back { z.right() } else { z.left() }, z.center().y));
            let line = Stroke::new(1.0_f32, v.selection.bg_fill);
            paint.line_segment([start, end], line);
            let d = (end - start).normalized();
            let side = d.rot90() * 3.0;
            paint.add(egui::Shape::convex_polygon(vec![end, end - d * 7.0 + side, end - d * 7.0 - side], line.color, Stroke::NONE));
        }
        for (i, n) in p.nodes.iter().enumerate().filter(|(_, n)| !n.branch) {
            let r = place(i);
            paint.rect(r, 0.0, v.window_fill, Stroke::new(1.0_f32, ink), egui::StrokeKind::Inside);
            let head = Rect::from_min_size(r.min, vec2(r.width(), (n.caption * k).min(r.height())));
            paint.rect_filled(head.shrink(1.0), 0.0, v.widgets.open.weak_bg_fill);
            text(head, &n.title, v.strong_text_color());
            let click = ui.interact(r, ui.id().with(("node", i)), sense);
            pull(i, &click);
            let mut at = None;
            for (k, (g, t)) in n.rows.iter().enumerate() {
                let Some(high) = n.heights.get(k) else { break };
                let line = Rect::from_min_size(pos2(r.left(), r.top() + row_top(n, k)), vec2(r.width(), high * zoom));
                paint.hline(line.x_range(), line.top(), Stroke::new(1.0_f32, v.widgets.noninteractive.bg_stroke.color));
                text(line, t, ink);
                if click.hover_pos().is_some_and(|p| line.contains(p)) {
                    at = Some((*g, t));
                }
            }
            if click.double_clicked() {
                hit = at.and_then(|x| x.0).or(n.form).map(Did::Open);
            }
            if click.secondary_clicked() {
                info = at.and_then(|x| x.0);
            }
            let click = match at {
                Some((_, t)) if p.all_text => click.on_hover_text(t),
                _ => click.on_hover_text(&n.title),
            };
            menus.push((click, n.form.map(|g| (g, n.branch))));
        }
        hit = hit.take().or(moved);
        p.drag = drag;
        p.info = info;
        if p.own {
            let mut open = false;
            for (r, node) in &menus {
                r.context_menu(|ui| {
                    open = true;
                    let rest = p.rest.get_or_insert_with(|| s.view_rest(quest, p.view));
                    let links = p.info.map(|i| (i, links_of(&p.nodes, &p.links, i), marks_of(s, i)));
                    hit = hit.take().or(menu(ui, rest, *node, links, s.view_kind(p.view), p.nodes.is_empty()));
                });
            }
            if !open {
                p.rest = None;
            }
        }
        if p.nodes.is_empty() {
            paint.text(whole.min + vec2(12.0, 12.0), Align2::LEFT_TOP, tl("The view is empty"), font.clone(), v.weak_text_color());
        }
    });
    if p.own && inner.rect_contains_pointer(area) && inner.input(|i| i.pointer.any_released()) {
        hit = hit.or(egui::DragAndDrop::take_payload::<GlobalId>(inner.ctx()).map(|g| Did::Put(*g)));
    }
    hit
}

/// Topics with their names, and whether an info leads there.
type Links = Vec<(GlobalId, String, bool)>;

/// The topics of the picture for an info.
fn links_of(nodes: &[ViewNode], links: &[(usize, usize, usize)], info: GlobalId) -> Links {
    let from = |l: &&(usize, usize, usize)| nodes.get(l.0).and_then(|n| n.rows.get(l.1)).is_some_and(|r| r.0 == Some(info));
    let to: Vec<usize> = links.iter().filter(from).map(|l| l.2).collect();
    let topics = nodes.iter().enumerate().filter(|(_, n)| !n.branch);
    let mut all: Vec<_> = topics.filter_map(|(i, n)| Some((n.form?, n.title.clone(), to.contains(&i)))).collect();
    all.sort_by_cached_key(|x| x.1.to_lowercase());
    all
}

/// Whether an info is an invisible continue, and the topic it goes to when the player walks away.
type Marks = (bool, Option<GlobalId>);

fn marks_of(s: &Session, info: GlobalId) -> Marks {
    use openck_session::info_flag;
    let Ok(f) = s.open_form(info) else { return (false, None) };
    let b = f.bytes(b"ENAM").unwrap_or_default();
    let flags = b.get(..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    (flags & info_flag::INVISIBLE_CONTINUE != 0, f.link(b"TWAT").filter(|_| flags & info_flag::WALK_AWAY != 0))
}

/// The commands of the CK for an empty place, a branch, a topic or an info. What the CK does by dragging an arrow and by a
/// click on it is in «Link To» and in the menus of the links of the info.
fn menu(ui: &mut Ui, rest: &[Vec<(GlobalId, String)>; 2], node: Option<(GlobalId, bool)>, links: Option<(GlobalId, Links, Marks)>, kind: u8, empty: bool) -> Option<Did> {
    let mut did = None;
    let mut item = |ui: &mut Ui, name: &str, what: Did| {
        if ui.button(name).clicked() {
            did = Some(what);
        }
    };
    match (node, links) {
        (Some((topic, false)), Some((info, topics, (invisible, away)))) => {
            item(ui, tl("Edit info"), Did::Open(info));
            item(ui, tl("New info"), Did::NewInfo(topic, Some(info)));
            item(ui, tl("Delete info"), Did::Erase(info));
            item(ui, tl("Copy info"), Did::CopyInfo(info));
            item(ui, tl("Move to topic"), Did::MoveInfo(info));
            ui.separator();
            ui.menu_button(tl("Link To"), |ui| {
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    item(ui, tl("New Linked Topic"), Did::NewTopic(Some(topic), Some(info)));
                    for (g, t, _) in topics.iter().filter(|x| !x.2) {
                        item(ui, t, Did::Link(info, *g, true));
                    }
                });
            });
            for (g, t, _) in topics.iter().filter(|x| x.2) {
                ui.menu_button(format!("→ {t}"), |ui| {
                    item(ui, tl("Break Link"), Did::Link(info, *g, false));
                    let on = away == Some(*g);
                    item(ui, tl(if on { "Unmark as Walk Away" } else { "Mark as Walk Away" }), Did::WalkAway(info, *g, !on));
                    let name = if invisible { "Unmark as Invisible Continue" } else { "Mark as Invisible Continue" };
                    item(ui, tl(name), Did::Invisible(info, *g, !invisible));
                });
            }
        }
        (Some((topic, false)), None) => {
            item(ui, tl("Edit topic"), Did::Open(topic));
            item(ui, tl("New info"), Did::NewInfo(topic, None));
            item(ui, tl("Delete topic"), Did::Erase(topic));
            ui.separator();
            item(ui, tl("Remove from View"), Did::Take(topic));
        }
        (Some((branch, true)), _) => {
            item(ui, tl("Edit branch"), Did::Open(branch));
            item(ui, tl("Add topic"), Did::NewTopic(Some(branch), None));
            item(ui, tl("Remove branch from current view"), Did::Branch(branch, false));
            item(ui, tl("Delete branch"), Did::Branch(branch, true));
        }
        (None, _) => {
            // Views of player and favor dialogue are made of branches, the others of topics.
            if kind < 2 {
                item(ui, tl("Create branch"), Did::NewBranch);
                pick(ui, "Insert branch into current view", &rest[0], &mut item);
            } else {
                item(ui, tl("Add topic"), Did::NewTopic(None, None));
                pick(ui, "Insert topic into current view", &rest[1], &mut item);
            }
            if empty {
                ui.menu_button(tl("Set dialogue type for current view"), |ui| {
                    // The scenes have views of their own.
                    for (i, name) in openck_session::CATEGORIES.iter().enumerate().filter(|x| x.0 != 2) {
                        let on = i == usize::from(kind);
                        item(ui, &format!("{} {}", if on { "•" } else { "   " }, tl(name)), Did::Kind(i as u8));
                    }
                });
            }
        }
    }
    ui.separator();
    item(ui, tl("Refresh"), Did::Refresh);
    if did.is_some() {
        ui.close_menu();
    }
    did
}

fn pick(ui: &mut Ui, name: &'static str, list: &[(GlobalId, String)], item: &mut impl FnMut(&mut Ui, &str, Did)) {
    ui.add_enabled_ui(!list.is_empty(), |ui| {
        ui.menu_button(tl(name), |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| list.iter().for_each(|(g, t)| item(ui, t, Did::Put(*g))));
        });
    });
}

// ---- Quest Data ----

/// The buttons about scripts and dialogue, by their number from the top.
pub fn tool<const N: usize>(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const NAMES: [&str; 4] = ["Recompile All Papyrus Scripts", "Export Scene Dialogue", "Export Quest Dialogue", "Calculate voice assets"];
    let quest = form.form;
    if button(ui, tl(NAMES[N])).clicked() {
        match N {
            0 => view.parts.ask = Some(Ask::Recompile),
            1 => {
                let list = s.scene_voices(quest);
                if list.is_empty() {
                    view.parts.out.error = Some(tl("Nothing is said in the scenes of the quest").into());
                } else {
                    view.parts.ask = Some(Ask::Voices(list));
                }
            }
            2 => {
                let name = format!("dialogueExport{}.txt", s.editor_id(quest));
                let dialog = rfd::FileDialog::new().set_title(tl("Export Quest Dialogue")).set_directory(&s.game).set_file_name(name);
                if let Some(path) = dialog.add_filter(tl("Text File (Tab Delimited)"), &["txt"]).save_file() {
                    written(view, &path, s.export_quest_dialogue(quest, &path));
                }
            }
            _ => view.parts.assets = Some(s.voice_assets(quest)),
        }
    }
    if N == 0 {
        asked(ui, s, quest, view);
    }
}

fn written(view: &mut FormView, path: &std::path::Path, r: openck_session::Result<usize>) {
    match r {
        Ok(n) => view.parts.out.status = Some(format!("{}: {} ({} {n})", tl("Written"), path.display(), tl("lines"))),
        Err(e) => view.parts.out.error = Some(e.to_string()),
    }
}

fn number(ui: &mut Ui, x: Option<usize>) {
    crate::layout::button_like(ui, &x.map_or(String::new(), |x| x.to_string()));
}

pub fn assets(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    number(ui, view.parts.assets);
}

pub fn lines(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let n = *view.parts.lines.get_or_insert_with(|| s.quest_lines(form.form));
    number(ui, Some(n));
}

/// The question on the screen.
fn asked(ui: &mut Ui, s: &mut Session, quest: GlobalId, view: &mut FormView) {
    let Some(mut a) = view.parts.ask.take() else { return };
    if let Ask::Voices(list) = &a {
        let items: Vec<(i64, String)> = list.iter().map(|x| (i64::from(x.0.0), x.1.clone())).collect();
        match crate::scene_list::several(ui, "scene voices", &items) {
            None => view.parts.ask = Some(a),
            Some(on) if !on.is_empty() => {
                let on: Vec<GlobalId> = on.into_iter().map(|x| GlobalId(x as u32)).collect();
                if let Some(dir) = rfd::FileDialog::new().set_title(tl("Export Scene Dialogue")).set_directory(&s.game).pick_folder() {
                    written(view, &dir, s.export_scene_dialogue(quest, &on, &dir));
                }
            }
            Some(_) => {}
        }
        return;
    }
    let mut end = None;
    let (title, yes, no) = match a {
        Ask::Recompile => ("Recompile All Papyrus Scripts", "Yes", "No"),
        Ask::DropView(_) => ("Confirm", "Yes", "No"),
        Ask::NewBranch(..) => ("New Branch ID", "OK", "Cancel"),
        Ask::NewTopic(..) => ("New Topic ID", "OK", "Cancel"),
        Ask::Joined(..) => ("Warning", "Yes", "No"),
        Ask::MoveInfo(..) => ("Select topic", "OK", "Cancel"),
        _ => ("New Dialogue View ID", "OK", "Cancel"),
    };
    let shut = dialog_of(ui.ctx(), "quest ask", tl(title), None, |ui| {
        let mut ready = true;
        match &mut a {
            Ask::Recompile => _ = ui.label(tl("Are you sure you want to recompile all the scripts?")),
            Ask::DropView(g) => _ = ui.label(format!("{}\n{}", tl("Delete the dialogue view?"), s.editor_id(*g))),
            Ask::NewView(t) | Ask::NewBranch(_, t) | Ask::NewTopic(_, _, _, t, ..) => {
                let r = ui.add(egui::TextEdit::singleline(t).desired_width(300.0));
                ready = !t.trim().is_empty();
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    end = Some(ready);
                } else if !ui.memory(|m| m.any_popup_open()) {
                    r.request_focus();
                }
            }
            Ask::Voices(_) => {}
            Ask::Joined(_, _, erase, n) => {
                let t = if *erase { "Deleting and removing this branch will also remove all connected branches. Continue?" } else { "Removing this branch will also remove all connected branches. Continue?" };
                ui.label(format!("{} ({n})", tl(t)));
            }
            Ask::MoveInfo(_, info, same, list, at) => {
                if ui.checkbox(same, tl("Current dialogue type only")).changed() {
                    (*list, *at) = (s.view_targets(quest, *info, *same), usize::MAX);
                }
                egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, false]).show_rows(ui, 18.0, list.len(), |ui, range| {
                    for i in range {
                        let r = ui.selectable_label(*at == i, &list[i].1);
                        if r.clicked() {
                            *at = i;
                        }
                        if r.double_clicked() {
                            end = Some(true);
                        }
                    }
                });
                ready = *at < list.len();
            }
        }
        if let Ask::NewTopic(.., list, at) = &mut a {
            let name = |i: usize| list.get(i).map_or("", |x| openck_session::SUBTYPES[usize::from(*x)].0);
            egui::ComboBox::from_label(tl("Subtype")).selected_text(name(*at)).show_ui(ui, |ui| (0..list.len()).for_each(|i| _ = ui.selectable_value(at, i, name(i))));
        }
        ui.add_space(8.0);
        buttons(ui, |ui| {
            if push_if(ui, ready, yes).clicked() {
                end = Some(true);
            }
            if push(ui, no).clicked() {
                end = Some(false);
            }
        });
    });
    let done = match (end, a) {
        (None, a) if !shut => {
            view.parts.ask = Some(a);
            return;
        }
        (Some(true), Ask::Recompile) => {
            let all = s.quest_scripts(quest);
            if all.is_empty() {
                note(view, tl("The quest has no scripts with sources"));
            }
            view.parts.compile.extend(all);
            return;
        }
        (Some(true), Ask::NewView(t)) => s.view_add(quest, t.trim()).map(Some),
        (Some(true), Ask::NewBranch(g, t)) => s.view_new_branch(g, t.trim()).map(|_| Some(g)),
        (Some(true), Ask::NewTopic(g, near, info, t, list, at)) => s.view_new_topic(g, t.trim(), near, info, list.get(at).copied()).map(|_| Some(g)),
        (Some(true), Ask::Joined(g, b, erase, _)) => if erase { s.view_erase_branch(g, b) } else { s.view_take_joined(g, b) }.map(|_| Some(g)),
        (Some(true), Ask::MoveInfo(g, info, _, list, at)) => match list.get(at) {
            Some(t) => s.view_move_info(g, info, t.0).map(|_| Some(g)),
            None => return,
        },
        (Some(true), Ask::DropView(g)) => s.view_delete(g).map(|_| None),
        _ => return,
    };
    match done {
        Ok(g) => {
            view.parts.view = g;
            (view.parts.views, view.parts.picture) = (None, None);
            view.parts.out.changed = true;
        }
        Err(e) => view.parts.out.error = Some(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_esp::Sig;
    use openck_session::{Active, OpenOptions};

    /// Every tab of a quest with dialogue and scenes is drawn and changes nothing; a scene edited on its tab goes to the
    /// plugin with the window, and the choice of another one writes it too.
    #[test]
    fn tabs_with_other_forms() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-tabs-test.esp".into()) }).unwrap();
        let q = s.forms_of(Sig(*b"QUST")).into_iter().find(|g| s.editor_id(*g) == "MQ101").unwrap();
        let mut form = s.open_form(q).unwrap();
        let mut view = FormView::default();
        let ctx = egui::Context::default();
        let screen = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0))), ..Default::default() };
        let draw = |s: &mut Session, form: &mut Form, view: &mut FormView| {
            for _ in 0..2 {
                let _ = ctx.run(screen.clone(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| crate::forms::show(ui, s, form, view));
                });
            }
        };
        let scenes = s.scenes_of(q);
        for page in 0..15 {
            view.page = page;
            if page == 7 {
                view.rows.insert(SCENES, 1);
            }
            if page == 4 {
                view.rows.insert(VIEWS, 0);
            }
            draw(&mut s, &mut form, &mut view);
            assert!(!form.is_changed() && !view.parts.pending() && !view.parts.out.changed, "{page}");
            assert!(view.parts.out.error.is_none() && view.error.is_none(), "{page}");
        }
        assert!(view.parts.lines.is_some_and(|n| n > 100));
        assert!(view.parts.picture.as_ref().is_some_and(|p| !p.nodes.is_empty()));

        // A view with links.
        let linked = s.forms_of(Sig(*b"DLVW")).into_iter().find_map(|g| {
            let of = s.open_form(g).ok()?.link(b"QNAM")?;
            (!view_nodes(&s, of, g).1.is_empty()).then_some((of, g))
        });
        let (of, g) = linked.unwrap();
        let mut other = s.open_form(of).unwrap();
        let mut views = FormView::default();
        views.page = 4;
        views.parts.view = Some(g);
        draw(&mut s, &mut other, &mut views);
        assert!(!other.is_changed() && views.parts.picture.as_ref().is_some_and(|p| p.view == g && !p.links.is_empty()));

        let n = view.parts.scene.as_mut().unwrap();
        assert_eq!(n.form.form, scenes[1].0);
        let was = n.form.bytes(b"FNAM").unwrap();
        n.form.set_bytes(b"FNAM", Some(&[was[0] ^ 1, was[1], was[2], was[3]])).unwrap();
        assert!(view.parts.pending() && view.has_code());
        view.page = 7;
        view.parts.choose(&mut s, scenes[0].0);
        assert!(view.parts.out.changed && !view.parts.pending());
        assert_eq!(s.open_form(scenes[1].0).unwrap().bytes(b"FNAM").unwrap()[0], was[0] ^ 1);
        assert_eq!(view.parts.scene.as_ref().unwrap().form.form, scenes[0].0);
        view.stale();
        draw(&mut s, &mut form, &mut view);
        assert!(!view.parts.scene.as_ref().unwrap().old);
    }
}
