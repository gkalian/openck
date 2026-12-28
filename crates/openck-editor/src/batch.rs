//! Reference Batch Action: one action on the selected references (docs/ck/batch-action.md). The work itself is
//! [`Session::batch`]; here are the CK's list of actions and the fields of each.

use std::collections::HashMap;

use eframe::egui::{self, PopupCloseBehavior, RichText};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{BatchAction, BatchTarget, ObjectKind, Session};

use crate::dock;
use crate::i18n::tl;

/// What the window asks the application for.
pub enum BatchAsk {
    /// Start or stop pointing at the target in the Render Window.
    Pick(bool),
    Do(Option<GlobalId>, BatchAction),
}

/// The actions, in the CK's order.
const ACTIONS: [&str; 21] = [
    "Set reflected by water",
    "Set auto water",
    "Set enable parent",
    "Set linked reference",
    "Set activate reference",
    "Set owner",
    "Set multibound reference",
    "Set external emittance",
    "Set persist location",
    "Set location ref type",
    "Attach script",
    "Set leveled item base object",
    "Set initially disabled",
    "Align to reference",
    "Bypass Havok settle",
    "Set respawns",
    "Set lighting template",
    "Set attach reference",
    "Set encounter zone",
    "Hide from local map",
    "Replace editor IDs",
];

/// The form an action needs: the label and the types of the list.
fn form_field(action: usize) -> Option<(&'static str, &'static [Sig])> {
    const fn sig(s: &[u8; 4]) -> Sig {
        Sig(*s)
    }
    const KEYWORD: &[Sig] = &[sig(b"KYWD")];
    const OWNER: &[Sig] = &[sig(b"FACT"), sig(b"NPC_")];
    const EMITTANCE: &[Sig] = &[sig(b"LIGH"), sig(b"REGN")];
    const LOCATION: &[Sig] = &[sig(b"LCTN")];
    const REF_TYPE: &[Sig] = &[sig(b"LCRT")];
    const LEVELED: &[Sig] = &[sig(b"LVLI")];
    const LIGHTING: &[Sig] = &[sig(b"LGTM")];
    const ZONE: &[Sig] = &[sig(b"ECZN")];
    Some(match action {
        3 => ("Keyword", KEYWORD),
        5 => ("Owner", OWNER),
        7 => ("Light or region", EMITTANCE),
        8 => ("Location", LOCATION),
        9 => ("Location ref type", REF_TYPE),
        11 => ("Leveled list", LEVELED),
        16 => ("Lighting template", LIGHTING),
        18 => ("Encounter zone", ZONE),
        _ => return None,
    })
}

/// Of the lists and the text fields.
pub const WIDTH: f32 = 300.0;

const CELLS: &[Sig] = &[Sig(*b"CELL")];

pub type Choices = Vec<(GlobalId, String)>;

pub struct BatchWin {
    pub open: bool,
    action: usize,
    target: Option<GlobalId>,
    /// The cell whose references are offered as the target.
    cell: Option<GlobalId>,
    /// The chosen form of each action.
    forms: HashMap<usize, GlobalId>,
    /// Yes or no, for the actions that switch something.
    on: bool,
    opposite: bool,
    parent_only: bool,
    min: f32,
    max: f32,
    /// The rank for a faction.
    rank: Option<i32>,
    script: String,
    position: bool,
    rotation: bool,
    find: String,
    replace: String,
    /// Lists by types, read in this generation.
    lists: HashMap<&'static [Sig], Choices>,
    refs: Option<(GlobalId, Choices)>,
    read: u64,
    scripts: Option<Vec<String>>,
}

impl Default for BatchWin {
    fn default() -> Self {
        BatchWin {
            open: true,
            action: 0,
            target: None,
            cell: None,
            forms: HashMap::new(),
            on: true,
            opposite: false,
            parent_only: false,
            min: 0.0,
            max: 0.0,
            rank: None,
            script: String::new(),
            position: true,
            rotation: true,
            find: String::new(),
            replace: String::new(),
            lists: HashMap::new(),
            refs: None,
            read: 0,
            scripts: None,
        }
    }
}

/// Forms of the types that have an editor ID, by it.
pub fn forms(s: &mut Session, sigs: &[Sig]) -> Choices {
    let mut v = Choices::new();
    for sig in sigs {
        // Tens of thousands of cells: the index of the world knows their editor IDs.
        if sig.0 == *b"CELL"
            && let Ok(w) = s.build_world()
        {
            let named = w.cells.values().filter(|c| !c.edid.is_empty());
            v.extend(named.map(|c| (c.id, if sigs.len() > 1 { format!("{} ({sig})", c.edid) } else { c.edid.clone() })));
            continue;
        }
        for g in s.forms_of(*sig) {
            let edid = s.editor_id(g);
            if !edid.is_empty() {
                v.push((g, if sigs.len() > 1 { format!("{edid} ({sig})") } else { edid }));
            }
        }
    }
    v.sort_by_cached_key(|(_, t)| t.to_lowercase());
    v
}

/// The references of a cell, by the name Cell View shows.
fn refs_of(s: &Session, cell: GlobalId) -> Choices {
    let rows = s.object_rows(cell).into_iter().filter(|o| o.kind == ObjectKind::Reference);
    let mut v: Choices = rows.map(|o| (o.form, format!("{} [{:08X}]", o.edid, o.form.0))).collect();
    v.sort_by_cached_key(|(_, t)| t.to_lowercase());
    v
}

/// A drop-down list with a filter: thousands of forms are not to be scrolled through. `Some` if something is chosen.
pub fn combo(ui: &mut egui::Ui, id: &str, shown: &str, n: usize, name: impl Fn(usize) -> String) -> Option<Option<usize>> {
    // Next to it may stand the button that opens the form.
    let width = (ui.available_width() - 30.0).clamp(120.0, WIDTH);
    combo_at(ui, id, shown, n, name, width).0
}

/// The list opened by the button `at`: the same as in [`combo`].
pub fn picker(ui: &mut egui::Ui, id: &str, at: &egui::Response, n: usize, name: impl Fn(usize) -> String, none: bool) -> Option<Option<usize>> {
    let popup = ui.id().with((id, "picker"));
    if at.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    egui::popup_below_widget(ui, popup, at, PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_min_width(WIDTH);
        choices(ui, popup, n, name, none)
    })
    .flatten()
}

/// The filter and the names under it.
pub fn choices(ui: &mut egui::Ui, key: egui::Id, n: usize, name: impl Fn(usize) -> String, none: bool) -> Option<Option<usize>> {
    // What is typed lives as long as the list is open.
    let frame = ui.ctx().cumulative_pass_nr();
    let (seen, mut filter) = ui.data(|d| d.get_temp::<(u64, String)>(key)).unwrap_or_default();
    if seen + 2 < frame {
        filter.clear();
    }
    let mut pick = None;
    let edit = ui.add(egui::TextEdit::singleline(&mut filter).hint_text(tl("Filter")).desired_width(f32::INFINITY));
    edit.request_focus();
    let want = filter.trim().to_lowercase();
    let found: Vec<usize> = (0..n).filter(|&i| want.is_empty() || name(i).to_lowercase().contains(&want)).collect();
    if none && ui.selectable_label(false, tl("NONE")).clicked() {
        pick = Some(None);
    }
    if found.is_empty() {
        ui.label(RichText::new(tl("Nothing found")).weak());
    }
    egui::ScrollArea::vertical().max_height(260.0).show_rows(ui, 18.0, found.len(), |ui, range| {
        for i in &found[range] {
            if ui.selectable_label(false, name(*i)).clicked() {
                pick = Some(Some(*i));
            }
        }
    });
    if pick.is_some() {
        ui.memory_mut(|m| m.close_popup());
    }
    ui.data_mut(|d| d.insert_temp(key, (frame, filter)));
    pick
}

/// A drop-down list as wide as it is told, and its response.
pub fn combo_at(ui: &mut egui::Ui, id: &str, shown: &str, n: usize, name: impl Fn(usize) -> String, width: f32) -> (Option<Option<usize>>, egui::Response) {
    let key = ui.id().with((id, "filter"));
    let combo = egui::ComboBox::from_id_salt(id).selected_text(shown).width(width).truncate();
    ui.set_max_width(width);
    let shown = combo.close_behavior(PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
        ui.set_min_width(240.0);
        choices(ui, key, n, name, true)
    });
    (shown.inner.flatten(), shown.response)
}

/// The same with a list that is read only when it is opened.
pub fn combo_late(ui: &mut egui::Ui, id: &str, shown: &str, width: f32, list: impl FnOnce() -> std::rc::Rc<Choices>) -> Option<Option<GlobalId>> {
    let key = ui.id().with((id, "filter"));
    ui.set_max_width(width);
    let combo = egui::ComboBox::from_id_salt(id).selected_text(shown).width(width).truncate();
    let shown = combo.close_behavior(PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
        ui.set_min_width(240.0);
        let list = list();
        choices(ui, key, list.len(), |i| list[i].1.clone(), true).map(|p| p.map(|i| list[i].0))
    });
    shown.inner.flatten()
}

pub fn form_combo(ui: &mut egui::Ui, id: &str, s: &Session, cur: Option<GlobalId>, list: &Choices) -> Option<Option<GlobalId>> {
    let shown = match cur {
        // The list says more: a reference has the name of its base there.
        Some(g) => list.iter().find(|(x, _)| *x == g).map_or_else(|| s.describe(g), |(_, t)| t.clone()),
        None => tl("NONE").to_string(),
    };
    ui.scope(|ui| combo(ui, id, &shown, list.len(), |i| list[i].1.clone())).inner.map(|p| p.map(|i| list[i].0))
}

impl BatchWin {
    /// Choose an action by its number in the CK's list, from 1.
    pub fn choose(&mut self, n: usize) {
        if (1..=ACTIONS.len()).contains(&n) {
            self.action = n - 1;
        }
    }

    /// The target was pointed at: come back in front of the Render Window, which the click has raised.
    pub fn aim(&mut self, ctx: &egui::Context, s: &Session, g: Option<GlobalId>) {
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, egui::Id::new("batch")));
        self.target = g;
        if let Some(g) = g {
            self.cell = s.world().and_then(|w| w.refs.get(&g)).map(|r| r.cell);
        }
    }

    /// The action as the fields describe it.
    fn describe(&self) -> BatchAction {
        let form = self.forms.get(&self.action).copied();
        match self.action {
            0 => BatchAction::ReflectedBy,
            1 => BatchAction::AutoWater(self.on),
            2 => BatchAction::EnableParent { opposite: self.opposite },
            3 => BatchAction::LinkedRef { keyword: form },
            4 => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                let seed = now.map_or(1, |d| d.as_nanos() as u64);
                BatchAction::ActivateRef { min: self.min, max: self.max, parent_only: self.parent_only, seed }
            }
            5 => BatchAction::Owner { owner: form, rank: self.rank },
            6 => BatchAction::MultiBound,
            7 => BatchAction::Emittance(form),
            8 => BatchAction::PersistLocation(form),
            9 => BatchAction::LocRefType(form),
            10 => BatchAction::AttachScript(self.script.clone()),
            11 => BatchAction::LeveledItemBase(form),
            12 => BatchAction::InitiallyDisabled(self.on),
            13 => BatchAction::Align { position: self.position, rotation: self.rotation },
            14 => BatchAction::BypassHavokSettle(self.on),
            15 => BatchAction::Respawns(self.on),
            16 => BatchAction::LightingTemplate(form),
            17 => BatchAction::AttachRef,
            18 => BatchAction::EncounterZone(form),
            19 => BatchAction::HideFromLocalMap(self.on),
            _ => BatchAction::ReplaceEditorIds { find: self.find.clone(), replace: self.replace.clone() },
        }
    }

    /// Whether the fields are enough to do the action.
    fn ready(&self, action: &BatchAction) -> bool {
        (action.target() != BatchTarget::Required || self.target.is_some())
            && match action {
                BatchAction::AttachScript(name) => !name.is_empty(),
                BatchAction::Align { position, rotation } => *position || *rotation,
                BatchAction::ReplaceEditorIds { find, .. } => !find.is_empty(),
                _ => true,
            }
    }

    /// Draw the window for the selected `refs`. `picking`: whether the target is being pointed at now, `None` if the
    /// Render Window is closed.
    pub fn show(&mut self, ctx: &egui::Context, s: &mut Session, refs: &[GlobalId], picking: Option<bool>, generation: u64) -> Option<BatchAsk> {
        if self.read != generation {
            self.read = generation;
            self.lists.clear();
            self.refs = None;
        }
        let mut ask = None;
        let mut open = true;
        dock::window(ctx, tl("Reference Batch Action"))
            .id(egui::Id::new("batch"))
            .open(&mut open)
            .default_width(460.0)
            .resizable(false)
            .show(ctx, |ui| {
                egui::Grid::new("batch_fields").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label(tl("Action"));
                    egui::ComboBox::from_id_salt("batch_action")
                        .selected_text(tl(ACTIONS[self.action]))
                        .width(WIDTH)
                        .height(480.0)
                        .show_ui(ui, |ui| {
                            for (i, a) in ACTIONS.iter().enumerate() {
                                ui.selectable_value(&mut self.action, i, tl(a));
                            }
                        });
                    ui.end_row();
                    let kind = self.describe().target();
                    if kind != BatchTarget::Unused {
                        self.target_rows(ui, s, picking, &mut ask);
                    }
                    self.fields(ui, s);
                });
                let action = self.describe();
                if action.target() == BatchTarget::Unused {
                    if picking == Some(true) {
                        ask = Some(BatchAsk::Pick(false));
                    }
                } else if action.target() == BatchTarget::Optional && self.target.is_none() {
                    ui.label(RichText::new(tl("Without a target the field is cleared")).weak());
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let ready = !refs.is_empty() && self.ready(&action);
                    if ui.add_enabled(ready, egui::Button::new(tl("Do"))).clicked() {
                        ask = Some(BatchAsk::Do(self.target, action));
                    }
                    match refs.len() {
                        0 => ui.label(RichText::new(tl("No references selected")).weak()),
                        n => ui.label(format!("{}: {n}", tl("Selected"))),
                    };
                });
            });
        self.open = open;
        ask
    }

    fn target_rows(&mut self, ui: &mut egui::Ui, s: &mut Session, picking: Option<bool>, ask: &mut Option<BatchAsk>) {
        ui.label(tl("Target reference"));
        let on = picking == Some(true);
        let button = egui::Button::new(tl("Select in the Render Window")).selected(on);
        let button = ui.add_enabled(picking.is_some(), button);
        if button.on_disabled_hover_text(tl("Open the Render Window to point at a reference")).clicked() {
            *ask = Some(BatchAsk::Pick(!on));
        }
        ui.end_row();

        ui.label(tl("Cell"));
        let cells = self.lists.entry(CELLS).or_insert_with(|| forms(s, CELLS));
        if let Some(cell) = form_combo(ui, "batch_cell", s, self.cell, cells) {
            self.cell = cell;
            self.target = None;
        }
        ui.end_row();

        ui.label(tl("Reference"));
        ui.add_enabled_ui(self.cell.is_some(), |ui| {
            if let Some(cell) = self.cell
                && self.refs.as_ref().is_none_or(|(c, _)| *c != cell)
            {
                // Without the world the list is empty; the error itself comes with the action.
                let _ = s.build_world();
                self.refs = Some((cell, refs_of(s, cell)));
            }
            let none = Choices::new();
            let list = self.refs.as_ref().filter(|(c, _)| Some(*c) == self.cell).map_or(&none, |(_, l)| l);
            if let Some(g) = form_combo(ui, "batch_ref", s, self.target, list) {
                self.target = g;
            }
        });
        ui.end_row();
    }

    /// The fields of the chosen action.
    fn fields(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        if let Some((label, sigs)) = form_field(self.action) {
            ui.label(tl(label));
            let list = self.lists.entry(sigs).or_insert_with(|| forms(s, sigs));
            let cur = self.forms.get(&self.action).copied();
            match form_combo(ui, label, s, cur, list) {
                Some(Some(g)) => _ = self.forms.insert(self.action, g),
                Some(None) => _ = self.forms.remove(&self.action),
                None => {}
            }
            ui.end_row();
        }
        match self.action {
            1 | 12 | 14 | 15 | 19 => {
                ui.label("");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.on, true, tl("Yes"));
                    ui.radio_value(&mut self.on, false, tl("No"));
                });
                ui.end_row();
            }
            2 => {
                ui.label("");
                ui.checkbox(&mut self.opposite, tl("Opposite to the parent"));
                ui.end_row();
            }
            4 => {
                for (label, v) in [("Min delay", &mut self.min), ("Max delay", &mut self.max)] {
                    ui.label(tl(label));
                    ui.add(egui::DragValue::new(v).range(0.0..=100_000.0).speed(0.1));
                    ui.end_row();
                }
                ui.label("");
                ui.label(RichText::new(tl("Leave zero to match the minimum")).weak());
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut self.parent_only, tl("Parent only"));
                ui.end_row();
            }
            5 => {
                let owner = self.forms.get(&5).and_then(|g| s.set.winner(*g)).map(|(_, r)| r.sig());
                if owner != Some(Sig(*b"FACT")) {
                    // An actor has no rank.
                    self.rank = None;
                    return;
                }
                let mut on = self.rank.is_some();
                if ui.checkbox(&mut on, tl("Required rank")).changed() {
                    self.rank = on.then_some(0);
                }
                match &mut self.rank {
                    Some(r) => _ = ui.add(egui::DragValue::new(r).range(0..=127)),
                    None => _ = ui.label(""),
                }
                ui.end_row();
            }
            10 => {
                ui.label(tl("Script"));
                let names = self.scripts.get_or_insert_with(|| s.script_names());
                let shown = if self.script.is_empty() { format!("({})", tl("none")) } else { self.script.clone() };
                if let Some(p) = ui.scope(|ui| combo(ui, "batch_script", &shown, names.len(), |i| names[i].clone())).inner {
                    self.script = p.map(|i| names[i].clone()).unwrap_or_default();
                }
                ui.end_row();
            }
            13 => {
                ui.label("");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.position, tl("Position"));
                    ui.checkbox(&mut self.rotation, tl("Rotation"));
                });
                ui.end_row();
            }
            20 => {
                for (label, v) in [("Search for", &mut self.find), ("Replace with", &mut self.replace)] {
                    ui.label(tl(label));
                    ui.add(egui::TextEdit::singleline(v).desired_width(WIDTH));
                    ui.end_row();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_is_its_own() {
        let mut w = BatchWin::default();
        let mut seen = Vec::new();
        for n in 1..=ACTIONS.len() {
            w.choose(n);
            let kind = std::mem::discriminant(&w.describe());
            assert!(!seen.contains(&kind), "{}", ACTIONS[n - 1]);
            seen.push(kind);
        }
        w.choose(22);
        assert_eq!(w.action, 20);
    }

    #[test]
    fn readiness() {
        let mut w = BatchWin::default();
        let ready = |w: &BatchWin| w.ready(&w.describe());
        // Reflections need a target, an enable parent can be cleared.
        assert!(!ready(&w));
        w.target = Some(GlobalId(1));
        assert!(ready(&w));
        w.target = None;
        w.choose(3);
        assert!(ready(&w));
        for n in [11, 14, 21] {
            w.choose(n);
            assert!(!ready(&w), "{n}");
        }
        w.find = "a".into();
        assert!(ready(&w));
    }
}
