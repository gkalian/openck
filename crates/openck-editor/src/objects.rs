//! Object Window, as in the CK: on the left the filter, «Show only active forms» and the tree of form types by
//! category (crate::categories), with the model folders under some types, on the right the forms of the chosen type
//! or folder with Count and Users.

use std::collections::{BTreeMap, HashMap};

use eframe::egui::collapsing_header::CollapsingState;
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{BatchAction, Column as TypeColumn, Row, RowState, Session, TypeInfo, UseCount, columns, has_folders};

use crate::categories::{TREE, place};
use crate::look;
use crate::i18n::tl;
use crate::toolbar::{Icons, Strip, with_form_icon};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Col {
    Edid,
    Form,
    Type,
    Count,
    Users,
    Name,
    Plugin,
    /// One of the type's own columns (openck_session::columns), by its place in the list.
    Extra(usize),
}

/// What the tree has chosen: one type, a model folder of a type (with its subfolders) or every type (*All).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Pick {
    Type(Sig),
    Folder(Sig, String),
    All,
}

impl Pick {
    fn sig(&self) -> Option<Sig> {
        match self {
            Pick::Type(s) | Pick::Folder(s, _) => Some(*s),
            Pick::All => None,
        }
    }
}

/// The folders of one type: children by parent folder (`""` for the type itself), in the CK's order.
///
/// Folders are one regardless of case (`Clutter` and `CLUTTER` are one folder) and keep the spelling met first. The
/// CK files a form's own folder by its exact spelling and a parent by the spelling its string pool met first, so it
/// can show both `Clutter` and `CLUTTER` (docs/ck/object-window.md): that spelling depends on the CK's whole run.
struct Folders {
    generation: u64,
    /// Children's paths by the parent's lowercase path.
    children: BTreeMap<String, Vec<String>>,
}

impl Folders {
    fn build(rows: &[Row], generation: u64) -> Folders {
        let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut seen: HashMap<String, String> = HashMap::new();
        for r in rows {
            let mut path = r.folder.clone();
            while !path.is_empty() {
                let key = path.to_lowercase();
                if seen.contains_key(&key) {
                    break;
                }
                let parent = path.rsplit_once('\\').map_or("", |(p, _)| p).to_string();
                // The parent's spelling met first, if any: the child goes under it.
                let parent = seen.get(&parent.to_lowercase()).cloned().unwrap_or(parent);
                let name = path.rsplit('\\').next().unwrap_or(&path);
                let full = if parent.is_empty() { name.to_string() } else { format!("{parent}\\{name}") };
                children.entry(parent.to_lowercase()).or_default().push(full.clone());
                seen.insert(key, full);
                path = parent;
            }
        }
        for kids in children.values_mut() {
            kids.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
        }
        Folders { generation, children }
    }

    fn kids(&self, parent: &str) -> Option<&Vec<String>> {
        self.children.get(&parent.to_lowercase())
    }
}

/// Whether folder `folder` is `path` or inside it, regardless of case (the CK compares the beginning of the path).
fn in_folder(folder: &str, path: &str) -> bool {
    folder.len() >= path.len()
        && folder.as_bytes()[..path.len()].eq_ignore_ascii_case(path.as_bytes())
        && (folder.len() == path.len() || folder.as_bytes()[path.len()] == b'\\')
}

/// What the tree's labels share while it is drawn.
struct Picker {
    picked: Option<Pick>,
    choose: Option<Pick>,
    /// Scroll to the picked node once.
    reveal: bool,
}

impl Picker {
    fn label(&mut self, ui: &mut egui::Ui, pick: Pick, text: impl Into<egui::WidgetText>, hover: Option<String>) {
        let on = self.picked.as_ref() == Some(&pick);
        let mut r = ui.selectable_label(on, text);
        if let Some(h) = hover {
            r = r.on_hover_text(h);
        }
        if r.clicked() {
            self.choose = Some(pick);
        }
        if self.reveal && on {
            r.scroll_to_me(Some(egui::Align::Center));
            self.reveal = false;
        }
    }

    /// The folders under `parent` and, inside the open ones, theirs.
    fn folders(&mut self, ui: &mut egui::Ui, sig: Sig, f: &Folders, parent: &str) {
        for path in f.kids(parent).into_iter().flatten() {
            let name = path.rsplit('\\').next().unwrap_or(path);
            let pick = Pick::Folder(sig, path.clone());
            if f.kids(path).is_some() {
                let id = ui.make_persistent_id(("folder", sig.0, path));
                let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
                if self.reveal && matches!(&self.picked, Some(Pick::Folder(_, f)) if f.len() > path.len() && in_folder(f, path)) {
                    state.set_open(true);
                }
                state
                    .show_header(ui, |ui| self.label(ui, pick, name, None))
                    .body(|ui| self.folders(ui, sig, f, path));
            } else {
                ui.horizontal(|ui| {
                    ui.add_space(ui.spacing().indent);
                    self.label(ui, pick, name, None);
                });
            }
        }
    }
}

pub enum Action {
    Open(GlobalId),
    New(Sig),
    Delete(GlobalId),
    UseInfo(GlobalId),
    /// Show the model in the Preview Window.
    Preview(GlobalId),
    /// Show a cell or a reference in the Render Window.
    View(GlobalId),
    /// The commands of Cell View.
    Rename(GlobalId),
    DuplicateCell(GlobalId),
    DeleteDuplicates(GlobalId),
    DeleteRefs(Vec<GlobalId>),
    /// Ask and move references into the cell.
    MoveRefs(Vec<(GlobalId, openck_world::Transform)>, GlobalId),
    /// Ask for a reference and do this with it to the references given.
    Link(BatchAction, Vec<GlobalId>),
}

type Key = (Pick, String, bool, (Col, bool), u64);

pub struct Objects {
    pub types: Vec<TypeInfo>,
    pub pick: Option<Pick>,
    pub filter: String,
    /// Only forms of the active plugin (the CK's «Show only active (*) forms»).
    pub active_only: bool,
    pub selected: Option<GlobalId>,
    /// The row under the pointer in this frame.
    pub hovered: Option<GlobalId>,
    /// Open the chosen type's category and scroll to it once (it was chosen from outside).
    reveal: bool,
    /// Model folders of the types with them, built when the type's node is opened.
    folders: HashMap<Sig, Folders>,
    sort: (Col, bool),
    /// Rows after filter and sort (type, index into the session's rows of the type), and what they were built for.
    view: Vec<(Sig, usize)>,
    built: Option<Key>,
}

impl Default for Objects {
    fn default() -> Self {
        Objects {
            types: Vec::new(),
            pick: None,
            filter: String::new(),
            active_only: false,
            selected: None,
            hovered: None,
            reveal: false,
            folders: HashMap::new(),
            sort: (Col::Edid, true),
            view: Vec::new(),
            built: None,
        }
    }
}

fn plugin_name(s: &Session, p: usize) -> &str {
    &s.set.plugins[p].entry.name
}

fn row(s: &Session, (sig, i): (Sig, usize)) -> &Row {
    &s.rows_cached(sig).unwrap()[i]
}

fn cmp(s: &Session, a: &Row, b: &Row, col: Col) -> std::cmp::Ordering {
    match col {
        Col::Edid => a.edid.to_lowercase().cmp(&b.edid.to_lowercase()),
        Col::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        Col::Form => a.form.cmp(&b.form),
        Col::Plugin => a.plugin.cmp(&b.plugin).then_with(|| plugin_name(s, a.plugin).cmp(plugin_name(s, b.plugin))),
        Col::Type | Col::Count | Col::Users | Col::Extra(_) => std::cmp::Ordering::Equal,
    }
}

impl Objects {
    /// Rebuild the type list after the set changed.
    pub fn refresh(&mut self, s: &mut Session) {
        self.types = s.types();
        self.built = None;
    }

    /// Choose a type or its model folder from outside (the command line): its category and folders open.
    pub fn choose(&mut self, sig: Sig, folder: Option<String>) {
        self.pick = Some(folder.map_or(Pick::Type(sig), |f| Pick::Folder(sig, f)));
        self.reveal = true;
    }

    fn rebuild(&mut self, s: &mut Session, pick: Pick, generation: u64) {
        let key = (pick.clone(), self.filter.clone(), self.active_only, self.sort, generation);
        if self.built.as_ref() == Some(&key) {
            return;
        }
        let sigs: Vec<Sig> = match pick.sig() {
            Some(sig) => vec![sig],
            None => self.types.iter().map(|t| t.sig).collect(),
        };
        let folder = match &pick {
            Pick::Folder(_, f) => Some(f.as_str()),
            _ => None,
        };
        for &sig in &sigs {
            s.rows(sig);
        }
        let s = &*s;
        let f = self.filter.to_lowercase();
        let hex = f.trim_start_matches("0x");
        let mut view: Vec<(Sig, usize)> = Vec::new();
        for &sig in &sigs {
            let rows = s.rows_cached(sig).unwrap_or_default();
            view.extend(
                rows.iter()
                    .enumerate()
                    .filter(|(_, r)| !self.active_only || r.state != RowState::Untouched)
                    .filter(|(_, r)| folder.is_none_or(|f| in_folder(&r.folder, f)))
                    .filter(|(_, r)| {
                        f.is_empty()
                            || r.edid.to_lowercase().contains(&f)
                            || r.name.to_lowercase().contains(&f)
                            || format!("{:08x}", r.form.0).contains(hex)
                    })
                    .map(|(i, _)| (sig, i)),
            );
        }
        let (col, asc) = self.sort;
        let order = |a: (Sig, usize), b: (Sig, usize), by: std::cmp::Ordering| {
            let (ra, rb) = (row(s, a), row(s, b));
            let o = by.then_with(|| cmp(s, ra, rb, col)).then(ra.form.cmp(&rb.form));
            if asc { o } else { o.reverse() }
        };
        match col {
            Col::Count | Col::Users => {
                let n = |c: UseCount| if col == Col::Count { c.count } else { c.users };
                let mut keyed: Vec<(u32, (Sig, usize))> =
                    view.into_iter().map(|e| (n(s.use_count(row(s, e).form).unwrap_or_default()), e)).collect();
                keyed.sort_by(|a, b| order(a.1, b.1, a.0.cmp(&b.0)));
                view = keyed.into_iter().map(|(_, e)| e).collect();
            }
            Col::Type => view.sort_by(|&a, &b| order(a, b, a.0.0.cmp(&b.0.0))),
            Col::Extra(i) => {
                let numeric = pick.sig().and_then(|sig| columns(sig).get(i).map(|c| c.numeric)).unwrap_or(false);
                let text = |e: (Sig, usize)| row(s, e).cells.get(i).map_or("", String::as_str);
                if numeric {
                    let n = |e| text(e).trim_end_matches('%').parse::<f64>().unwrap_or(f64::NEG_INFINITY);
                    view.sort_by(|&a, &b| order(a, b, n(a).total_cmp(&n(b))));
                } else {
                    let mut keyed: Vec<(String, (Sig, usize))> = view.into_iter().map(|e| (text(e).to_lowercase(), e)).collect();
                    keyed.sort_by(|a, b| order(a.1, b.1, a.0.cmp(&b.0)));
                    view = keyed.into_iter().map(|(_, e)| e).collect();
                }
            }
            _ => view.sort_by(|&a, &b| order(a, b, std::cmp::Ordering::Equal)),
        }
        self.view = view;
        self.built = Some(key);
    }

    /// The left side: filter, «active only» and the tree.
    fn tree(&mut self, ui: &mut egui::Ui, s: &mut Session, generation: u64) {
        ui.horizontal(|ui| {
            ui.label(tl("Filter"));
            ui.add(egui::TextEdit::singleline(&mut self.filter).desired_width(f32::INFINITY));
        });
        ui.checkbox(&mut self.active_only, tl("Show only active (*) forms"));
        ui.separator();
        let picked_sig = self.pick.as_ref().and_then(Pick::sig);
        let opening = self.reveal;
        let mut pk = Picker { picked: self.pick.clone(), choose: None, reveal: self.reveal };
        let types = &self.types;
        let folders = &mut self.folders;
        let count = |sig: Sig| types.iter().find(|t| t.sig == sig).map_or(0, |t| t.count);
        // Types of the set the CK's tree does not have: our own category at the end.
        let other: Vec<&TypeInfo> = types.iter().filter(|t| place(t.sig).is_none()).collect();
        let open_for = |inside: bool| if opening && inside { Some(true) } else { None };
        let mut node = |ui: &mut egui::Ui, pk: &mut Picker, sig: Sig, name: &str| {
            let hover = Some(format!("{sig}: {}", count(sig)));
            if !has_folders(sig) {
                pk.label(ui, Pick::Type(sig), name, hover);
                return;
            }
            let id = ui.make_persistent_id(("type", sig.0));
            let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
            if pk.reveal && matches!(&pk.picked, Some(Pick::Folder(s, _)) if *s == sig) {
                state.set_open(true);
            }
            state
                .show_header(ui, |ui| pk.label(ui, Pick::Type(sig), name, hover))
                .body(|ui| {
                    if folders.get(&sig).is_none_or(|f| f.generation != generation) {
                        let f = Folders::build(s.rows(sig), generation);
                        folders.insert(sig, f);
                    }
                    pk.folders(ui, sig, &folders[&sig], "");
                });
        };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            for c in TREE {
                let inside = picked_sig.is_some_and(|s| c.types.iter().any(|(t, _)| **t == s.0));
                egui::CollapsingHeader::new(RichText::new(c.name).strong()).id_salt(c.name).open(open_for(inside)).show(ui, |ui| {
                    for (sig, name) in c.types {
                        node(ui, &mut pk, Sig(**sig), name);
                    }
                });
            }
            if !other.is_empty() {
                let inside = picked_sig.is_some_and(|s| other.iter().any(|t| t.sig == s));
                egui::CollapsingHeader::new(RichText::new(tl("Other (not in the CK tree)")).strong())
                    .id_salt("other")
                    .open(open_for(inside))
                    .show(ui, |ui| {
                        for t in &other {
                            let name = if t.name.is_empty() { t.sig.to_string() } else { format!("{} {}", t.sig, t.name) };
                            node(ui, &mut pk, t.sig, &name);
                        }
                    });
            }
            pk.label(ui, Pick::All, RichText::new("*All").strong(), None);
        });
        self.reveal = pk.reveal;
        if let Some(p) = pk.choose {
            self.pick = Some(p);
            self.selected = None;
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &mut Session, icons: &mut Icons, generation: u64) -> Option<Action> {
        let mut action = None;
        self.hovered = None;
        egui::SidePanel::left("object_types")
            .resizable(true)
            .default_width(220.0)
            .show_inside(ui, |ui| self.tree(ui, s, generation));
        let Some(pick) = self.pick.clone() else {
            ui.centered_and_justified(|ui| ui.label(RichText::new(format!("{} {}", self.types.len(), tl("types"))).weak()));
            return None;
        };
        self.rebuild(s, pick.clone(), generation);
        let s = &*s;
        let total: usize = match pick.sig() {
            Some(sig) => s.rows_cached(sig).map_or(0, <[Row]>::len),
            None => self.types.iter().map(|t| t.count).sum(),
        };
        let all = pick == Pick::All;
        // The type's own columns, as the CK shows them; *All has only the common ones and Name.
        let extras: Vec<TypeColumn> = pick.sig().map(columns).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} / {total} {}", self.view.len(), tl("forms"))).weak());
            if let Some(sig) = pick.sig()
                && ui.button(tl("New…")).clicked()
            {
                action = Some(Action::New(sig));
            }
        });
        let mut header = |ui: &mut egui::Ui, col: Col, title: &str| {
            let arrow = match self.sort {
                (c, true) if c == col => " ▲",
                (c, false) if c == col => " ▼",
                _ => "",
            };
            let r = ui.add(egui::Label::new(RichText::new(format!("{title}{arrow}")).strong()).sense(egui::Sense::click()));
            if r.clicked() {
                self.sort = if self.sort.0 == col { (col, !self.sort.1) } else { (col, true) };
            }
        };
        let mut picked = self.selected;
        let forms = icons.texture(ui.ctx(), Strip::Forms);
        // The type's columns are wider than the window: the table scrolls sideways, as in the CK.
        look::list(ui, 20.0);
        egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            let mut table = TableBuilder::new(ui)
                .id_salt(pick.sig().map(|s| s.0))
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click_and_drag())
                .column(Column::exact(14.0))
                .column(Column::initial(220.0).at_least(80.0).clip(true))
                .column(Column::initial(80.0).at_least(70.0));
            if all {
                table = table.column(Column::initial(48.0).at_least(40.0));
            }
            table = table.column(Column::initial(52.0).at_least(40.0)).column(Column::initial(52.0).at_least(40.0));
            if all {
                table = table.column(Column::initial(220.0).at_least(80.0).clip(true));
            }
            for c in &extras {
                let width = match c.id {
                    4 | 6 | 11 | 47 | 94 | 113 | 118 => 200.0,
                    _ if c.numeric => 60.0,
                    _ => 100.0,
                };
                table = table.column(Column::initial(width).at_least(30.0).clip(true));
            }
            table = table.column(Column::remainder().at_least(80.0).clip(true));
            table
                .header(20.0, |mut h| {
                    h.col(|_| {});
                    h.col(|ui| header(ui, Col::Edid, tl("Editor ID")));
                    h.col(|ui| header(ui, Col::Form, tl("Form ID")));
                    if all {
                        h.col(|ui| header(ui, Col::Type, tl("Type")));
                    }
                    h.col(|ui| header(ui, Col::Count, tl("Count")));
                    h.col(|ui| header(ui, Col::Users, tl("Users")));
                    if all {
                        h.col(|ui| header(ui, Col::Name, tl("Name")));
                    }
                    for (i, c) in extras.iter().enumerate() {
                        // Name sorts by the row's name, which its cell repeats.
                        let col = if c.id == 6 { Col::Name } else { Col::Extra(i) };
                        h.col(|ui| header(ui, col, tl(c.title)));
                    }
                    h.col(|ui| header(ui, Col::Plugin, tl("Plugin")));
                })
                .body(|body| {
                    body.rows(18.0, self.view.len(), |mut tr| {
                        let at = self.view[tr.index()];
                        let r = row(s, at);
                        tr.set_selected(picked == Some(r.form));
                        let colour = match r.state {
                            RowState::Untouched => None,
                            RowState::Override => Some(Color32::from_rgb(40, 110, 200)),
                            RowState::New => Some(Color32::from_rgb(30, 150, 60)),
                        };
                        let cell = |ui: &mut egui::Ui, t: &str| {
                            let mut t = RichText::new(t);
                            if let Some(c) = colour {
                                t = t.color(c);
                            }
                            if r.deleted {
                                t = t.strikethrough();
                            }
                            ui.add(egui::Label::new(t).selectable(false).truncate());
                        };
                        let uses = s.use_count(r.form);
                        let num = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                        tr.col(|ui| cell(ui, if r.state == RowState::Untouched { "" } else { "*" }));
                        tr.col(|ui| with_form_icon(ui, &forms, at.0, |ui| cell(ui, &r.edid)));
                        tr.col(|ui| cell(ui, &format!("{:08X}", r.form.0)));
                        if all {
                            tr.col(|ui| cell(ui, &at.0.to_string()));
                        }
                        tr.col(|ui| cell(ui, &num(uses.map(|u| u.count))));
                        tr.col(|ui| cell(ui, &num(uses.map(|u| u.users))));
                        if all {
                            tr.col(|ui| cell(ui, &r.name));
                        }
                        for i in 0..extras.len() {
                            tr.col(|ui| cell(ui, r.cells.get(i).map_or("", String::as_str)));
                        }
                        tr.col(|ui| cell(ui, plugin_name(s, r.plugin)));
                        let resp = tr.response();
                        // Dropped into the Render Window, it becomes a reference.
                        if Session::can_place(at.0) {
                            resp.dnd_set_drag_payload(r.form);
                        }
                        if resp.hovered() {
                            self.hovered = Some(r.form);
                        }
                        if resp.clicked() {
                            picked = Some(r.form);
                        }
                        if resp.double_clicked() {
                            action = Some(Action::Open(r.form));
                        }
                        resp.context_menu(|ui| {
                            picked = Some(r.form);
                            if ui.button(tl("Edit…")).clicked() {
                                action = Some(Action::Open(r.form));
                                ui.close_menu();
                            }
                            if ui.button(tl("New…")).clicked() {
                                action = Some(Action::New(at.0));
                                ui.close_menu();
                            }
                            if ui.add_enabled(s.uses_ready(), egui::Button::new(tl("Use Info…"))).clicked() {
                                action = Some(Action::UseInfo(r.form));
                                ui.close_menu();
                            }
                            let model = s.model_of(r.form).is_some();
                            if ui.add_enabled(model, egui::Button::new(tl("Preview"))).clicked() {
                                action = Some(Action::Preview(r.form));
                                ui.close_menu();
                            }
                            let own = r.state != RowState::Untouched;
                            if ui.add_enabled(own, egui::Button::new(tl("Delete"))).clicked() {
                                action = Some(Action::Delete(r.form));
                                ui.close_menu();
                            }
                        });
                    });
                });
        });
        self.selected = picked;
        action
    }
}
