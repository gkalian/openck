//! Choosing a reference as in the CK: a cell, then a reference of it, or a double click in the Render Window. It is the
//! dialog Choose Reference (3224) behind a button, or the same lists inside another dialog
//! (docs/ck/form-windows.md#выбор-ссылки).

use std::rc::Rc;

use eframe::egui::{self, Align, Id, Ui, vec2};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Session, is_placed};
use openck_world::{CellInfo, CellKind};

use crate::batch::{Choices, combo_late};
use crate::cells::DEFAULT_CELL_NAME;
use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{Board, UNIT, button_like, tick};

/// The player is not in the files; the CK puts it into the list of every cell.
pub const PLAYER: GlobalId = GlobalId(0x14);
/// `(any)` in the list of cells: every persistent reference with an editor ID. The number is the CK's.
const ANY: GlobalId = GlobalId(u32::MAX);
/// PrisonMarker, the base of the markers a jail is given by.
const PRISON_MARKER: GlobalId = GlobalId(4);

/// What the CK lets be chosen in one place or another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Any,
    /// A parameter of a condition: no trees and plants, a static only if it is persistent or has an editor ID.
    Parameter,
    /// A PrisonMarker.
    Prison,
    Container,
    /// A door this one can lead to.
    Door(GlobalId),
    /// A multibound or a room other than this one.
    Bound(GlobalId),
    /// What the state of this one can depend on: a parameter that does not depend on it itself.
    Parent(GlobalId),
    /// Water, in whatever cell.
    Water,
    /// What this water can reflect: anything but water, in its own cell.
    Dry(GlobalId),
    /// A light in the cell of this water.
    Light(GlobalId),
}

/// The references that suit a field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Want {
    pub kind: Kind,
    /// Types of the references themselves; none is any.
    pub sigs: Vec<Sig>,
}

impl Want {
    pub fn new(kind: Kind, sigs: &[Sig]) -> Want {
        Want { kind, sigs: sigs.to_vec() }
    }

    /// Whether the reference can be chosen; the world must be built.
    pub fn fits(&self, s: &Session, g: GlobalId) -> bool {
        if g == PLAYER {
            let typed = self.sigs.is_empty() || self.sigs.iter().any(|t| matches!(&t.0, b"REFR" | b"ACHR" | b"PLYR"));
            return typed && matches!(self.kind, Kind::Any | Kind::Parameter);
        }
        let Some(r) = s.world().and_then(|w| w.refs.get(&g)) else { return false };
        if r.deleted || !self.sigs.is_empty() && !self.sigs.contains(&r.sig) {
            return false;
        }
        let base = || r.base.and_then(|b| s.sig_of(b)).map(|t| t.0);
        match self.kind {
            Kind::Any => true,
            Kind::Prison => r.base == Some(PRISON_MARKER),
            Kind::Container => base() == Some(*b"CONT"),
            Kind::Door(of) => base() == Some(*b"DOOR") && s.no_teleport(of, g).is_none(),
            Kind::Bound(of) => g != of && base() == Some(*b"STAT") && s.open_form(g).is_ok_and(|f| f.bytes(b"XMBO").is_some()),
            Kind::Water => s.is_water(g),
            Kind::Dry(of) => !s.is_water(g) && s.stands_in(g) == s.stands_in(of),
            Kind::Light(of) => base() == Some(*b"LIGH") && s.stands_in(g) == s.stands_in(of),
            Kind::Parent(of) if s.parent_circle(of, g) => false,
            Kind::Parameter | Kind::Parent(_) => match base().as_ref() {
                Some(b"TREE" | b"FLOR") => false,
                Some(b"STAT") => r.persistent || !s.editor_id(g).is_empty(),
                _ => true,
            },
        }
    }
}

/// The lists of one control.
#[derive(Clone, Debug, Default)]
struct Place {
    cell: Option<GlobalId>,
    filter: String,
    /// The reference the cell was found by.
    of: Option<GlobalId>,
}

impl Place {
    /// The cell follows the reference; a cell chosen while there is none stays.
    fn follow(&mut self, s: &mut Session, cur: Option<GlobalId>) {
        if self.of != cur {
            if let Some(g) = cur {
                self.cell = cell_of(s, g);
            }
            self.of = cur;
        }
    }
}

/// Choose Reference while it is open.
struct Open {
    key: Id,
    place: Place,
    chosen: Option<GlobalId>,
}

/// What a form window remembers of choosing references.
#[derive(Default)]
pub struct RefPick {
    open: Option<Open>,
    places: std::collections::HashMap<Id, Place>,
    cells: Option<Rc<Choices>>,
    refs: Option<(GlobalId, Want, Rc<Choices>)>,
    /// The Render Window shows a cell and can be pointed at.
    pub render: bool,
    /// The control that waits for a double click there.
    ask: Option<(Id, Want)>,
    told: Option<(Id, Option<GlobalId>)>,
    /// What a field of the schema may point at, where the window knows better than the schema.
    pub kind: Kind,
    /// Show this in the Render Window.
    pub look: Option<GlobalId>,
}

impl RefPick {
    pub fn stale(&mut self) {
        self.cells = None;
        self.refs = None;
        // The world was read again: a reference may have moved.
        self.places.clear();
    }

    /// What the window waits for from the Render Window.
    pub fn asks(&self) -> Option<&Want> {
        self.ask.as_ref().map(|a| &a.1)
    }

    /// The answer: a reference, none (a double click beside everything), or no answer at all.
    pub fn tell(&mut self, answer: Option<Option<GlobalId>>) {
        self.told = self.ask.take().zip(answer).map(|(a, g)| (a.0, g));
    }

    fn told(&mut self, key: Id) -> Option<Option<GlobalId>> {
        self.told.take_if(|t| t.0 == key).map(|t| t.1)
    }

    fn cells(&mut self, s: &mut Session) -> Rc<Choices> {
        self.cells.get_or_insert_with(|| Rc::new(cells(s))).clone()
    }

    fn refs(&mut self, s: &mut Session, cell: GlobalId, want: &Want) -> Rc<Choices> {
        if self.refs.as_ref().is_none_or(|r| r.0 != cell || r.1 != *want) {
            self.refs = Some((cell, want.clone(), Rc::new(refs(s, cell, want))));
        }
        self.refs.as_ref().unwrap().2.clone()
    }
}

fn cell_of(s: &mut Session, g: GlobalId) -> Option<GlobalId> {
    if g == PLAYER {
        return Some(ANY);
    }
    let w = s.build_world().ok()?;
    let r = w.refs.get(&g)?;
    Some(w.shown_cell(r).unwrap_or(r.cell))
}

/// The name of a cell; one out of doors has its place too.
pub fn cell_name(s: &Session, g: GlobalId) -> String {
    if g == ANY {
        return tl("(any)").into();
    }
    match s.world().and_then(|w| w.cells.get(&g)) {
        Some(c) if !matches!(c.kind, CellKind::Exterior { .. }) && !c.edid.is_empty() => c.edid.clone(),
        Some(CellInfo { edid, kind: CellKind::Exterior { x, y, .. }, .. }) => {
            format!("{} ({x:02}, {y:02})", if edid.is_empty() { DEFAULT_CELL_NAME } else { edid })
        }
        _ => s.describe(g),
    }
}

/// The cells with editor IDs. One without is reached by its reference or through the Render Window, as in the CK.
fn cells(s: &mut Session) -> Choices {
    // The index has their editor IDs: reading forty thousand records would take half a minute.
    let Ok(w) = s.build_world() else { return Choices::new() };
    let ids: Vec<GlobalId> = w.cells.values().filter(|c| !c.edid.is_empty() && !c.deleted).map(|c| c.id).collect();
    let mut v: Choices = ids.into_iter().map(|g| (g, cell_name(s, g))).collect();
    v.sort_by_cached_key(|x| x.1.to_lowercase());
    v.insert(0, (ANY, tl("(any)").into()));
    v
}

/// A reference in words of the CK: `EditorID ('Base')` or `'Base' 0001ABCD`.
pub fn ref_name(s: &Session, g: GlobalId) -> String {
    if g == PLAYER {
        return "PlayerRef ('Player')".into();
    }
    let edid = s.editor_id(g);
    let base = s.world().and_then(|w| w.refs.get(&g)?.base).map(|b| s.editor_id(b)).unwrap_or_default();
    if edid.is_empty() { format!("'{base}' {:08X}", g.0) } else { format!("{edid} ('{base}')") }
}

fn refs(s: &mut Session, cell: GlobalId, want: &Want) -> Choices {
    let Ok(w) = s.build_world() else { return Choices::new() };
    let ids: Vec<GlobalId> = if cell == ANY {
        w.refs.values().filter(|r| r.persistent && !r.deleted).map(|r| r.id).collect()
    } else {
        w.refs_in(cell)
    };
    let suits = |g: &GlobalId| want.fits(s, *g) && (cell != ANY || !s.editor_id(*g).is_empty());
    let mut v: Choices = ids.into_iter().filter(suits).map(|g| (g, ref_name(s, g))).collect();
    v.sort_by_cached_key(|x| x.1.to_lowercase());
    if want.fits(s, PLAYER) {
        v.insert(0, (PLAYER, ref_name(s, PLAYER)));
    }
    v
}

/// The Filter of the dialogs: a part of the name, `*` is anything between two parts.
pub fn passes(name: &str, filter: &str) -> bool {
    let name = name.to_lowercase();
    let mut at = 0;
    filter.trim().to_lowercase().split('*').all(|part| match name[at..].find(part) {
        Some(i) => {
            at += i + part.len();
            true
        }
        None => false,
    })
}

type Seat = (i16, i16, i16, i16);

/// Where the controls stand in their dialog.
#[derive(Clone, Copy)]
pub struct Seats {
    pub tick: Seat,
    pub label: &'static str,
    pub filter: Option<Seat>,
    pub cell: Seat,
    pub reference: Seat,
}

/// The controls themselves: `Some` is another reference or none.
#[allow(clippy::too_many_arguments)]
fn lists(ui: &mut Ui, b: Board, at: Seats, on: bool, s: &mut Session, view: &mut FormView, key: Id, place: &mut Place, want: &Want, cur: Option<GlobalId>) -> Option<Option<GlobalId>> {
    let mut pick = view.refs.told(key);
    let ready = view.refs.render;
    b.at(ui, at.tick, on && ready, |ui| {
        let mut x = false;
        if tick(ui, &mut x, at.label) {
            view.refs.ask = Some((key, want.clone()));
        }
        if !ready {
            let r = ui.interact(ui.max_rect(), key.with("why"), egui::Sense::hover());
            r.on_disabled_hover_text(tl("Open the Render Window to point at a reference"));
        }
    });
    if !on {
        b.at(ui, at.cell, false, |ui| button_like(ui, ""));
        b.at(ui, at.reference, false, |ui| button_like(ui, ""));
        if let Some(f) = at.filter {
            b.at(ui, f, false, |ui| button_like(ui, ""));
        }
        return None;
    }
    place.follow(s, cur);
    let shown = place.cell.map_or_else(|| tl("NONE").to_string(), |c| cell_name(s, c));
    let cell = b.at(ui, at.cell, true, |ui| {
        let w = ui.available_width();
        combo_late(ui, "cell", &shown, w, || view.refs.cells(s))
    });
    if let Some(c) = cell.filter(|c| *c != place.cell) {
        place.cell = c;
        // As in the CK, the first line of the new list is NONE.
        pick = Some(None);
    }
    if let Some(f) = at.filter {
        let r = b.at(ui, f, true, |ui| ui.add_sized(ui.available_size(), egui::TextEdit::singleline(&mut place.filter)));
        // Not in the CK: a whole FormID or editor ID and Enter.
        if r.lost_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && let Some(g) = s.form_typed(&want.sigs, &place.filter)
            && s.build_world().is_ok()
            && want.fits(s, g)
        {
            pick = Some(Some(g));
            place.filter.clear();
        }
    }
    let shown = cur.map_or_else(|| tl("NONE").to_string(), |g| ref_name(s, g));
    let hit = b.at(ui, at.reference, place.cell.is_some(), |ui| {
        let w = ui.available_width();
        combo_late(ui, "reference", &shown, w, || {
            let all = place.cell.map_or_else(Default::default, |c| view.refs.refs(s, c, want));
            if place.filter.trim().is_empty() {
                return all;
            }
            Rc::new(all.iter().filter(|x| passes(&x.1, &place.filter)).cloned().collect())
        })
    });
    hit.or(pick).filter(|g| *g != cur)
}

/// The lists inside a dialog; `on`: what they choose counts now.
#[allow(clippy::too_many_arguments)]
pub fn inside(ui: &mut Ui, b: Board, at: Seats, on: bool, s: &mut Session, view: &mut FormView, id: &str, want: &Want, cur: Option<GlobalId>) -> Option<Option<GlobalId>> {
    let key = ui.id().with(id);
    let mut place = view.refs.places.remove(&key).unwrap_or_default();
    let out = lists(ui, b, at, on, s, view, key, &mut place, want, cur);
    view.refs.places.insert(key, place);
    out
}

pub const TITLE: &str = "Choose Reference";

const DIALOG: Seats = Seats {
    tick: (28, 14, 135, 14),
    label: "Select Reference in Render Window",
    filter: Some((51, 62, 110, 12)),
    cell: (28, 39, 135, 12),
    reference: (28, 79, 135, 12),
};

/// A button that opens Choose Reference. `text`: what is written on it, else the reference or `Select Reference`.
pub fn button(ui: &mut Ui, s: &mut Session, view: &mut FormView, id: &str, want: &Want, cur: Option<GlobalId>, text: Option<&'static str>) -> Option<Option<GlobalId>> {
    let key = ui.next_auto_id().with(id);
    let shown = match (text, cur) {
        (Some(t), _) => tl(t).to_string(),
        (None, Some(g)) => ref_name(s, g),
        (None, None) => tl(view.blank.unwrap_or("Select Reference")).to_string(),
    };
    let mut r = crate::layout::button(ui, &shown);
    if let Some(g) = cur {
        r = r.on_hover_text(if g == PLAYER { ref_name(s, g) } else { s.describe(g) });
        // The CK has no way to the form from here.
        r.context_menu(|ui| {
            if ui.button(tl("Open")).clicked() {
                view.open = Some(g);
                ui.close_menu();
            }
        });
    }
    // The dialog may be asked for by its name, like the others.
    if r.clicked() || view.rows.remove(TITLE).is_some() {
        view.refs.open = Some(Open { key, place: Place::default(), chosen: cur });
    }
    match dialog(ui.ctx(), s, view, key, want)? {
        Some(g) if g != cur => Some(g),
        _ => None,
    }
}

/// The dialog without a button, open until the answer: `None` inside is Cancel, else the reference or NONE.
pub fn choose(ctx: &egui::Context, s: &mut Session, view: &mut FormView, want: &Want, started: &mut bool) -> Option<Option<Option<GlobalId>>> {
    let key = Id::new("choose reference alone");
    if !std::mem::replace(started, true) {
        // Where there is only one cell to choose from it is chosen already.
        let cell = if let Kind::Dry(of) | Kind::Light(of) = want.kind { s.stands_in(of) } else { None };
        view.refs.open = Some(Open { key, place: Place { cell, ..Place::default() }, chosen: None });
    }
    dialog(ctx, s, view, key, want)
}

/// `None`: it is not open or there is no answer yet.
fn dialog(ctx: &egui::Context, s: &mut Session, view: &mut FormView, key: Id, want: &Want) -> Option<Option<Option<GlobalId>>> {
    let mut open = view.refs.open.take_if(|o| o.key == key)?;
    let mut end = None;
    let shut = crate::look::dialog_of(ctx, "choose reference", tl(TITLE), Some(vec2(176.0, 144.0) * UNIT), |ui| {
        let b = Board { origin: ui.max_rect().min };
        b.text(ui, (0, 41, 27, 9), tl("Cell"), Align::Max);
        b.text(ui, (4, 64, 44, 10), tl("Filter"), Align::Max);
        b.text(ui, (0, 81, 27, 10), tl("Ref"), Align::Max);
        if let Some(g) = lists(ui, b, DIALOG, true, s, view, key, &mut open.place, want, open.chosen) {
            open.chosen = g;
        }
        // The player stands nowhere.
        let seen = open.chosen.filter(|g| *g != PLAYER);
        if b.at(ui, (28, 101, 135, 14), seen.is_some(), |ui| crate::layout::button(ui, tl("View Reference")).clicked()) {
            view.refs.look = seen;
        }
        for (x, name, ok) in [(38, "OK", true), (96, "Cancel", false)] {
            if b.at(ui, (x, 123, 50, 14), true, |ui| crate::layout::button(ui, tl(name)).clicked()) {
                end = Some(ok);
            }
        }
    });
    match end.or(shut.then_some(false)) {
        Some(true) => Some(Some(open.chosen)),
        Some(false) => Some(None),
        None => {
            view.refs.open = Some(open);
            None
        }
    }
}

/// A field that takes nothing but references.
pub fn only_refs(types: &[Sig]) -> bool {
    !types.is_empty() && types.iter().all(|t| is_placed(*t) || matches!(&t.0, b"PLYR" | b"NULL"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    fn open() -> Option<Session> {
        let game = openck_testdata::data_dir()?.parent().unwrap().to_path_buf();
        Some(Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-refs-test.esp".into()) }).unwrap())
    }

    #[test]
    fn the_filter() {
        for (name, filter, ok) in [
            ("WhiterunJailMarker ('XMarkerHeading')", "jail", true),
            ("WhiterunJailMarker ('XMarkerHeading')", " JAIL*heading ", true),
            ("WhiterunJailMarker ('XMarkerHeading')", "heading*jail", false),
            ("Железо", "лез*о", true),
            ("abc", "", true),
        ] {
            assert_eq!(passes(name, filter), ok, "{name} {filter}");
        }
    }

    #[test]
    fn fields_of_references() {
        let sigs = |t: &[&[u8; 4]]| t.iter().map(|x| Sig(**x)).collect::<Vec<_>>();
        assert!(only_refs(&sigs(&[b"REFR", b"ACHR", b"PLYR"])));
        assert!(!only_refs(&sigs(&[b"REFR", b"NPC_"])) && !only_refs(&[]));
    }

    /// What the factions of the game have is among what can be chosen for them.
    #[test]
    fn markers_and_containers_of_the_game() {
        let Some(mut s) = open() else { return };
        s.build_world().unwrap();
        let mut n = [0; 5];
        for g in s.forms_of(Sig(*b"FACT")) {
            let form = s.open_form(g).unwrap();
            let fields = [(b"JAIL", Kind::Prison), (b"WAIT", Kind::Any), (b"STOL", Kind::Container), (b"PLCN", Kind::Container), (b"VENC", Kind::Container)];
            for (k, (sig, kind)) in fields.into_iter().enumerate() {
                let Some(r) = form.link(sig) else { continue };
                assert!(Want::new(kind, &[]).fits(&s, r), "{} {} {}", s.describe(g), sig.escape_ascii(), s.describe(r));
                n[k] += 1;
            }
        }
        println!("{n:?}");
        assert!(n[0] > 5 && n[4] > 30, "{n:?}");
    }

    /// A reference is in the list of its cell, one with an editor ID in that of (any), the player in both.
    #[test]
    fn a_reference_is_in_its_list() {
        let Some(mut s) = open() else { return };
        let want = Want::default();
        let start = std::time::Instant::now();
        let all = cells(&mut s);
        println!("cells {} {:?}", all.len(), start.elapsed());
        assert!(all.len() > 1000 && all[0].0 == ANY);
        let start = std::time::Instant::now();
        let any = refs(&mut s, ANY, &want);
        println!("(any) {} {:?}", any.len(), start.elapsed());
        assert!(any.len() > 1000 && any[0] == (PLAYER, "PlayerRef ('Player')".into()));
        for (g, name) in any.iter().skip(1).step_by(any.len() / 40) {
            let c = cell_of(&mut s, *g).unwrap();
            let list = refs(&mut s, c, &want);
            assert_eq!(list[0].0, PLAYER);
            assert!(list.contains(&(*g, name.clone())), "{name} {}", cell_name(&s, c));
        }
        assert_eq!(cell_of(&mut s, PLAYER), Some(ANY));
    }

    /// The button opens the dialog, the Render Window answers it, OK gives the reference; Cancel gives nothing.
    #[test]
    fn a_reference_is_chosen() {
        let Some(mut s) = open() else { return };
        let g = refs(&mut s, ANY, &Want::default())[5].0;
        let ctx = egui::Context::default();
        let mut view = FormView::default();
        view.refs.render = true;
        let frame = |view: &mut FormView, s: &mut Session, events: Vec<egui::Event>| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0));
            let mut out = None;
            let _ = ctx.run(egui::RawInput { events, screen_rect: Some(screen), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(120.0, 20.0))));
                    out = button(&mut inner, s, view, "test", &Want::default(), None, None);
                });
            });
            out
        };
        let click = |p: egui::Pos2, pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        // The dialog is in the middle of the screen, its title is 24 points high.
        let corner = egui::pos2(500.0 - 88.0 * UNIT.x, 350.0 - (144.0 * UNIT.y + 24.0) / 2.0 + 24.0);
        for (x, chosen) in [(63.0, Some(Some(g))), (121.0, None)] {
            let press = |view: &mut FormView, s: &mut Session, p: egui::Pos2| {
                frame(view, s, vec![egui::Event::PointerMoved(p)]);
                frame(view, s, vec![click(p, true)]);
                let out = frame(view, s, vec![click(p, false)]);
                (out, frame(view, s, vec![]), frame(view, s, vec![]))
            };
            press(&mut view, &mut s, egui::pos2(20.0, 10.0));
            assert!(view.refs.open.is_some());
            press(&mut view, &mut s, corner + vec2(35.0, 21.0) * UNIT);
            assert!(view.refs.asks().is_some());
            view.refs.tell(Some(Some(g)));
            press(&mut view, &mut s, corner + vec2(5.0, 5.0) * UNIT);
            assert_eq!(view.refs.open.as_ref().unwrap().chosen, Some(g));
            assert_eq!(view.refs.open.as_ref().unwrap().place.cell, cell_of(&mut s, g));
            let out = press(&mut view, &mut s, corner + vec2(x, 130.0) * UNIT);
            assert_eq!(out.0, chosen);
            assert!(view.refs.open.is_none());
        }
    }
}
