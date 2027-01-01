//! The window of a reference (the CK's dialog 141 and its tabs, docs/ck/form-windows.md#ссылка): what its controls do
//! besides showing a field, and which tabs a reference has by its base.

use std::collections::HashMap;

use eframe::egui::{self, Align, Ui};
use openck_defs::MemberDef;
use openck_esp::Sig;
use openck_model::member_at;
use openck_plugins::GlobalId;
use openck_session::{Form, Hold, Session};
use openck_world::CellKind;

use crate::batch::combo_at;
use crate::forms::{FormView, choose};
use crate::i18n::{short, tl};
use crate::layout::{Board, List, Page, button, button_like, float, tick};
use crate::list_box::{self, Can, Col};
use crate::ref_pick::{self, Kind, Seats, Want};

pub const HIDDEN: u32 = 0x200;
pub const HIDDEN_DOOR: u32 = 0x40;
pub const INACCESSIBLE: u32 = 0x100;
pub const NO_FIRE: u32 = 0x80;
pub const DISABLED: u32 = 0x800;
pub const SKY_MARKER: u32 = 0x2000;
pub const FULL_LOD: u32 = 0x1_0000;
pub const NO_LAND_LIGHT: u32 = 0x2_0000;
pub const NO_ACQUIRE: u32 = 0x200_0000;
pub const AUTO_WATER: u32 = 0x1000_0000;
pub const NO_SETTLE: u32 = 0x2000_0000;
pub const NO_RESPAWN: u32 = 0x4000_0000;
const PERSISTENT: u32 = 0x400;
/// The import option of a reference: none of the bits is that of the base, both Filter and Bound Box are the geometry.
pub const GEOMETRY: u32 = 1 << 26 | 1 << 27;

/// Markers with tabs of their own.
const MAP_MARKER: u32 = 0x10;
const ROOM: u32 = 0x1F;
const COLLISION_MARKER: u32 = 0x21;
const CURRENT_ZONE: u32 = 0xC4;
/// PatrolIdleMarker, XMarkerHeading, XMarker.
const PATROL: [u32; 3] = [0x2F, 0x34, 0x3B];

/// Has Currents of a static or a movable static.
const CURRENTS: u32 = 0x8_0000;

/// The base object, as far as the window depends on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Base {
    pub id: GlobalId,
    pub sig: Sig,
    currents: bool,
    /// An actor made from a leveled list.
    leveled: bool,
    water: bool,
    interior: bool,
    /// A door to a random one of several places.
    random: bool,
    /// Its model has flames, or other add-on nodes, to put out.
    fire: bool,
    lamp: Option<Lamp>,
    /// What the enchantment of the thing holds.
    charge: f32,
}

impl Base {
    /// Not a dynamic light: the CK lets it have no water of its own.
    fn lights_water(&self) -> bool {
        &self.sig.0 == b"LIGH" && self.lamp.is_none_or(|l| !l.dynamic)
    }
}

/// What a light says itself: the reference has only the differences.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lamp {
    radius: f32,
    /// How long it burns; none is a lamp nobody can carry.
    time: Option<f32>,
    dynamic: bool,
    fov: f32,
    fade: f32,
    /// Only a shadow spotlight has an end of its own.
    cap: bool,
}

/// What the window remembers.
#[derive(Default)]
pub struct State {
    base: Option<Base>,
    /// Who is linked to the reference: the keyword and the reference.
    from: Option<Vec<(Option<GlobalId>, GlobalId)>>,
    /// Collision layers by their index.
    layers: Option<Vec<Layer>>,
    /// Those whose references say something about this one.
    held: Option<(Hold, Vec<GlobalId>)>,
    /// Choose Reference is open for one more of them; whether it has been drawn.
    adding: Option<(Hold, bool)>,
    /// One of them is to be added or taken away: this reference, the list, the other one.
    pub hold: Option<(GlobalId, Hold, GlobalId, bool)>,
    /// The leveled lists that suit the base and the filter over them.
    lists: Option<Vec<(GlobalId, String)>>,
    filter: String,
    /// Show where the teleport of this door leads in the Render Window.
    pub arrival: Option<GlobalId>,
}

/// A collision layer: its index, name and whether it is for triggers.
struct Layer {
    index: u32,
    name: String,
    trigger: bool,
}

impl State {
    pub fn stale(&mut self) {
        *self = State { arrival: self.arrival.take(), hold: self.hold.take(), filter: std::mem::take(&mut self.filter), ..State::default() };
    }
}

fn lamp(s: &Session, g: GlobalId) -> Option<Lamp> {
    const DYNAMIC: u32 = 1;
    const CARRIED: u32 = 2;
    const SPOT: u32 = 0x400;
    let f = s.open_form(g).ok()?;
    let d = f.bytes(b"DATA")?;
    let whole = |at: usize| d.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
    let fade = f.bytes(b"FNAM").map_or(0.0, |d| number_at(&d, 0));
    let time = (whole(12) & CARRIED != 0).then_some(whole(0) as i32 as f32);
    Some(Lamp { radius: whole(4) as f32, time, dynamic: whole(12) & DYNAMIC != 0, fov: number_at(&d, 20), fade, cap: whole(12) & SPOT != 0 })
}

fn leveled(s: &Session, mut g: GlobalId) -> bool {
    // A circle of templates is broken data, but not an endless one.
    for _ in 0..16 {
        let Some(t) = s.open_form(g).ok().and_then(|f| f.link(b"TPLT")) else { return false };
        if s.sig_of(t).is_some_and(|x| &x.0 == b"LVLN") {
            return true;
        }
        g = t;
    }
    false
}

/// Read what the controls and the tabs ask about.
pub fn ready(s: &mut Session, form: &Form, view: &mut FormView) {
    if view.reference.base.is_some() {
        return;
    }
    let Some(id) = form.link(b"NAME") else { return };
    let Some(sig) = s.sig_of(id) else { return };
    let interior = s.build_world().is_ok_and(|w| {
        w.refs.get(&form.form).and_then(|r| w.cells.get(&r.cell)).is_some_and(|c| matches!(c.kind, CellKind::Interior))
    });
    let flags = s.open_form(id).map_or(0, |f| f.flags);
    view.reference.base = Some(Base {
        id,
        sig,
        currents: matches!(&sig.0, b"STAT" | b"MSTT") && flags & CURRENTS != 0,
        leveled: &sig.0 == b"NPC_" && leveled(s, id),
        water: s.is_water(form.form),
        interior,
        random: s.leads_anywhere(id),
        fire: s.has_addons(id),
        lamp: if &sig.0 == b"LIGH" { lamp(s, id) } else { None },
        charge: s.open_form(id).ok().and_then(|f| f.bytes(b"EAMT")).and_then(|d| d.first_chunk().map(|x| f32::from(u16::from_le_bytes(*x)))).unwrap_or(0.0),
    });
}

/// The types of things that can be picked up, as the CK counts them; a light is one of them.
fn item(sig: &[u8; 4]) -> bool {
    matches!(sig, b"SCRL" | b"ARMO" | b"BOOK" | b"INGR" | b"LIGH" | b"MISC" | b"APPA" | b"WEAP" | b"AMMO" | b"KEYM" | b"ALCH" | b"SLGM" | b"LVLI")
}

fn is(view: &FormView, sigs: &[&[u8; 4]]) -> bool {
    view.reference.base.is_some_and(|b| sigs.contains(&&b.sig.0))
}

pub fn door(_: &Form, view: &FormView) -> bool {
    is(view, &[b"DOOR"])
}

pub fn actor(_: &Form, view: &FormView) -> bool {
    is(view, &[b"NPC_"])
}

pub fn movable(_: &Form, view: &FormView) -> bool {
    is(view, &[b"MSTT"])
}

/// A container and an actor say themselves whether they respawn.
pub fn respawns(_: &Form, view: &FormView) -> bool {
    !is(view, &[b"CONT", b"NPC_"])
}

pub fn thing(_: &Form, view: &FormView) -> bool {
    view.reference.base.is_some_and(|b| item(&b.sig.0))
}

/// Everything but an actor and a light, whose bit means something else.
pub fn lod(_: &Form, view: &FormView) -> bool {
    !is(view, &[b"NPC_", b"LIGH"])
}

pub fn outside(_: &Form, view: &FormView) -> bool {
    view.reference.base.is_some_and(|b| !b.interior)
}

pub fn locked(form: &Form, _: &FormView) -> bool {
    form.bytes(b"XLOC").is_some()
}

pub fn marked(form: &Form, _: &FormView) -> bool {
    form.bytes(b"XMRK").is_some()
}

pub fn overloads(form: &Form, _: &FormView) -> bool {
    form.flags & crate::dialogs::NAV != 0
}

/// Whether the reference has a tab, by the rules of the CK.
fn has(form: &Form, b: &Base, tab: &str) -> bool {
    let sig = &b.sig.0;
    let there = |x: &[u8; 4]| form.bytes(x).is_some();
    let patrol = || PATROL.contains(&b.id.0) || form.list_len("Patrol") > 0;
    match tab {
        "Teleport" => sig == b"DOOR" && !b.random,
        "Teleport Ref" => b.random,
        "Primitive" => there(b"XPRM"),
        "Bound Half Extents" => b.id == openck_session::MULTIBOUND,
        "Bound Data" => b.id.0 == ROOM,
        "Leveled Actor" => b.leveled || there(b"XLCM"),
        "Persist Location" => sig == b"NPC_",
        "Marker Data" => b.id.0 == MAP_MARKER,
        "Patrol Data" => matches!(sig, b"FURN" | b"IDLM") || sig == b"STAT" && patrol(),
        "Ownership" => !matches!(sig, b"STAT" | b"TREE"),
        "Lock" => matches!(sig, b"CONT" | b"DOOR"),
        "Spawn Container" | "Leveled Item" => item(sig),
        "Light Data" => sig == b"LIGH",
        "Lit Water" => b.lights_water(),
        "Bound Contents" => there(b"XMBO"),
        "Reflects" | "Water Lights" => b.water,
        "Reflected by" => !item(sig) && sig != b"NPC_" && !b.water,
        "Water Current" => b.currents || b.water || b.id.0 == CURRENT_ZONE,
        "NavMesh Import Option" => matches!(sig, b"SCOL" | b"STAT" | b"CONT" | b"ACTI" | b"MSTT"),
        "Attach Ref" => matches!(sig, b"ACTI" | b"CONT" | b"DOOR" | b"STAT" | b"MSTT" | b"TREE" | b"FLOR"),
        _ => true,
    }
}

/// The tabs of this reference.
pub fn shown(form: &Form, view: &FormView, pages: &'static [Page]) -> Vec<&'static Page> {
    let Some(b) = view.reference.base else { return pages.iter().filter(|p| matches!(p.name, "3D Data" | "Scripts")).collect() };
    pages.iter().filter(|p| has(form, &b, p.name)).collect()
}

type Seat = (i16, i16, i16, i16);

pub fn form_id(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let p = s.world().and_then(|w| w.refs.get(&form.form)).map_or(form.flags & PERSISTENT != 0, |r| r.persistent);
    ui.label(format!("({:08X}){}", form.form.0, if p { "P" } else { "" })).on_hover_text(tl(if p { "Persistent" } else { "Temporary" }));
}

pub fn base(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    if let Some(g) = form.link(b"NAME") {
        let t = format!("'{}' ({:08X})", s.editor_id(g), g.0);
        ui.add(egui::Label::new(&t).truncate()).on_hover_text(t);
    }
}

pub fn edit_base(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if button(ui, tl("Edit Base")).clicked() {
        view.open = form.link(b"NAME");
    }
}

/// A checkbox for a subrecord without data.
fn mark(ui: &mut Ui, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], label: &'static str) {
    let mut on = form.bytes(sig).is_some();
    if tick(ui, &mut on, label) {
        view.note(form.set_bytes(sig, on.then_some(&[][..])));
    }
}

pub fn sandbox(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    mark(ui, form, view, b"XIS2", "Ignored By Sandbox");
}

/// Doors, containers and activators; besides `ONAM` the game has the action flags "default, open, open by default".
pub fn open_by_default(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    const ACTION: u32 = 0x0D;
    if !is(view, &[b"DOOR", b"CONT", b"ACTI"]) {
        ui.disable();
    }
    let mut on = form.bytes(b"ONAM").is_some();
    if tick(ui, &mut on, "Open By Default") {
        view.note(form.set_bytes(b"ONAM", on.then_some(&[][..])));
        view.note(form.set_bytes(b"XACT", on.then_some(&ACTION.to_le_bytes()[..])));
    }
}

/// The bit of a door is another one, and most types have none.
pub fn local_map(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let bit = if door(form, view) { HIDDEN_DOOR } else { HIDDEN };
    let can = is(view, &[b"DOOR", b"STAT", b"ACTI", b"TREE"]);
    if !can {
        ui.disable();
    }
    let mut on = can && form.flags & bit != 0;
    if tick(ui, &mut on, "Hidden From Local Map") {
        form.flags ^= bit;
    }
}

fn number_at(d: &[u8], at: usize) -> f32 {
    d.get(at..at + 4).map_or(0.0, |b| f32::from_le_bytes(b.try_into().unwrap()))
}

/// The arrows beside a number: up or down.
fn arrows(ui: &mut Ui) -> f32 {
    let all = ui.max_rect();
    let mut way = 0.0;
    for (up, r) in [(true, all.with_max_y(all.center().y)), (false, all.with_min_y(all.center().y))] {
        if ui.put(r, egui::Button::new("").min_size(r.size())).clicked() {
            way = if up { 1.0 } else { -1.0 };
        }
        let (c, d) = (r.center(), if up { -1.0 } else { 1.0 });
        let tip = vec![c + egui::vec2(0.0, 2.0 * d), c + egui::vec2(-3.0, -1.5 * d), c + egui::vec2(3.0, -1.5 * d)];
        ui.painter().add(egui::Shape::convex_polygon(tip, ui.visuals().text_color(), egui::Stroke::NONE));
    }
    way
}

/// A number, its arrows and the step they make. `Some` is the new number.
fn stepped(ui: &mut Ui, b: Board, on: bool, seats: [Seat; 3], key: &str, x: f32) -> Option<f32> {
    let id = ui.id().with(("step", key));
    let mut step = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(if key == "scale" { 0.1 } else { 1.0 });
    let mut t = x;
    let mut out = b.at(ui, seats[0], on, |ui| ui.add(float(ui, &mut t)).changed()).then_some(t);
    let way = b.at(ui, seats[1], on, arrows);
    if way != 0.0 {
        out = Some(x + way * step);
    }
    if b.at(ui, seats[2], on, |ui| ui.add(float(ui, &mut step)).on_hover_text(tl("The step of the arrows")).changed()) {
        ui.data_mut(|d| d.insert_temp(id, step));
    }
    out.filter(|t| t.is_finite() && t.to_bits() != x.to_bits())
}

/// The tab 3D Data: angles are in degrees, a scale of 1 is no subrecord.
/// The spheres that Test Radius of the tab 3D Data puts round references in the Render Window. They are not of the plugin:
/// the CK does not write them either, and 0 takes one away.
pub fn test_radii(ctx: &egui::Context) -> HashMap<GlobalId, f32> {
    ctx.data(|d| d.get_temp(egui::Id::new("Test Radius"))).unwrap_or_default()
}

fn set_test_radius(ctx: &egui::Context, g: GlobalId, x: f32) {
    let mut all = test_radii(ctx);
    if x > 0.0 && x.is_finite() {
        all.insert(g, x);
    } else {
        all.remove(&g);
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("Test Radius"), all));
}

pub fn three_d(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let (b, on) = (Board::new(ui), ui.is_enabled());
    b.frame(ui, (8, 7, 107, 73), "Position");
    b.frame(ui, (125, 7, 107, 73), "Rotation");
    let mut data = form.bytes(b"DATA").unwrap_or_default();
    data.resize(data.len().max(24), 0);
    let was = data.clone();
    const KEYS: [&str; 6] = ["x", "y", "z", "rx", "ry", "rz"];
    for (k, key) in KEYS.into_iter().enumerate() {
        let (left, y, turn) = (if k < 3 { 0 } else { 117 }, 18 + 21 * (k % 3) as i16, k >= 3);
        b.text(ui, (11 + left, y + 4, 8, 10), ["X", "Y", "Z"][k % 3], Align::Min);
        let x = number_at(&data, k * 4);
        let seats = [(23 + left, y, 36, 15), (59 + left, y, 11, 15), (82 + left, y, 25, 15)];
        if let Some(x) = stepped(ui, b, on, seats, key, if turn { x.to_degrees() } else { x }) {
            let x = if turn { x.to_radians() } else { x };
            data[k * 4..k * 4 + 4].copy_from_slice(&x.to_le_bytes());
        }
    }
    if b.at(ui, (199, 2, 42, 12), on, |ui| button(ui, tl("Reset")).clicked()) {
        data[12..24].fill(0);
    }
    if data != was {
        view.note(form.set_bytes(b"DATA", Some(&data)));
    }
    b.text(ui, (2, 87, 31, 10), short("Scale:"), Align::Min);
    let scale = form.bytes(b"XSCL").map_or(1.0, |d| number_at(&d, 0));
    if let Some(x) = stepped(ui, b, on, [(34, 84, 38, 15), (72, 84, 11, 15), (94, 84, 25, 15)], "scale", scale).filter(|x| *x > 0.0) {
        view.note(form.set_bytes(b"XSCL", (x != 1.0).then_some(&x.to_le_bytes()[..])));
    }
    b.text(ui, (123, 83, 27, 16), short("Test Radius"), Align::Min);
    let mut x = test_radii(ui.ctx()).get(&form.form).copied().unwrap_or(0.0);
    if b.at(ui, (151, 84, 55, 15), true, |ui| ui.add(float(ui, &mut x).range(0.0..=f32::MAX)).changed()) {
        set_test_radius(ui.ctx(), form.form, x);
    }
}

/// The layer of a trigger that answers to the player alone.
const PLAYER_ONLY: u32 = 15;
/// Those the CK shows where there is none: of a trigger, of a collision marker, of water.
const TRIGGER: u32 = 22;
const PLAIN: u32 = 3;
const WATER: u32 = 11;

pub fn trigger(_: &Form, view: &FormView) -> bool {
    is(view, &[b"ACTI"])
}

fn layer_of(form: &Form) -> Option<u32> {
    form.bytes(b"XTRI").and_then(|d| Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?)))
}

/// The collision layer of a primitive is an index, not a form. A trigger may have only those for triggers.
pub fn layer(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(b) = view.reference.base else { return };
    let all = view.reference.layers.get_or_insert_with(|| {
        let whole = |f: &Form, sig| f.bytes(sig).and_then(|d| Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?)));
        let ids = s.forms_of(Sig(*b"COLL"));
        let one = |g: GlobalId| {
            let f = s.open_form(g).ok()?;
            Some(Layer { index: whole(&f, b"BNAM")?, name: s.editor_id(g), trigger: whole(&f, b"FNAM").unwrap_or(0) & 1 != 0 })
        };
        let mut v: Vec<Layer> = ids.into_iter().filter_map(one).collect();
        v.sort_by_cached_key(|x| x.name.to_lowercase());
        v
    });
    let name = |x: u32| all.iter().find(|l| l.index == x).map_or_else(|| x.to_string(), |l| l.name.clone());
    let (acti, cur) = (&b.sig.0 == b"ACTI", layer_of(form));
    let plain = if b.water { Some(WATER) } else if acti { Some(TRIGGER) } else if b.id.0 == COLLISION_MARKER { Some(PLAIN) } else { None };
    let shown = cur.or(plain).map_or_else(|| tl("NONE").to_string(), name);
    if plain.is_none() || b.water || acti && cur == Some(PLAYER_ONLY) {
        ui.disable();
        return button_like(ui, &shown);
    }
    let list: Vec<&Layer> = all.iter().filter(|l| !acti || l.trigger).collect();
    let w = ui.available_width();
    if let Some(p) = combo_at(ui, "layer", &shown, list.len(), |i| list[i].name.clone(), w).0 {
        let to = p.map(|i| list[i].index.to_le_bytes());
        view.note(form.set_bytes(b"XTRI", to.as_ref().map(|b| &b[..])));
    }
}

pub fn player_only(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if !view.reference.base.is_some_and(|b| &b.sig.0 == b"ACTI" && !b.water) {
        ui.disable();
    }
    let mut on = layer_of(form) == Some(PLAYER_ONLY);
    if tick(ui, &mut on, "Player Activation") {
        view.note(form.set_bytes(b"XTRI", on.then_some(&PLAYER_ONLY.to_le_bytes()[..])));
    }
}

/// What the primitive is, in the words of the CK.
pub fn role(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(b) = view.reference.base else { return };
    let master = form.bytes(b"XRMR").is_some_and(|d| d.get(1).is_some_and(|x| x & 0xC0 != 0));
    let t = match (b.id.0, &b.sig.0) {
        (ROOM, _) if master => "Room (master)",
        (ROOM, _) => "Room",
        (COLLISION_MARKER, _) => "Collision object",
        (0x20, _) => "Portal",
        (0x17, _) => "Occlusion plane",
        (0x15, _) => "Multibound",
        (_, b"ASPC") => "Acoustic space",
        (_, b"SOUN") => "Sound emitter",
        _ => return,
    };
    ui.add(egui::Label::new(tl(t)).truncate());
}

/// The numbers of the tab Primitive: the place, and the whole size where the record has halves of it.
pub fn box_numbers(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let (b, on) = (Board::new(ui), ui.is_enabled());
    b.frame(ui, (5, 37, 54, 64), "Origin");
    b.frame(ui, (62, 37, 54, 64), "Bounds");
    for (left, sig, times) in [(0, b"DATA", 1.0), (56, b"XPRM", 2.0)] {
        let Some(mut d) = form.bytes(sig).filter(|d| d.len() >= 12) else { continue };
        let mut changed = false;
        for (k, y) in [50, 65, 82].into_iter().enumerate() {
            b.text(ui, (9 + left, y + 2, 8, 9), ["X", "Y", "Z"][k], Align::Min);
            let mut x = number_at(&d, k * 4) * times;
            let number = |ui: &mut Ui| {
                let r = float(ui, &mut x);
                ui.add(if times == 2.0 { r.range(0.0..=f32::MAX) } else { r }).changed()
            };
            if b.at(ui, (18 + left, y, 38, 12), on, number) && x.is_finite() {
                d[k * 4..k * 4 + 4].copy_from_slice(&(x / times).to_le_bytes());
                changed = true;
            }
        }
        if changed {
            view.note(form.set_bytes(sig, Some(&d)));
        }
    }
}

/// The Shadow Depth Bias the CK counts for a light that shines so far.
fn depth_bias(radius: f32) -> f32 {
    (8.063_175 * (11.597_82 * radius - 2_770.844_2).max(1.0).ln() - 42.728_44).max(2.0)
}

/// The numbers of the tab Light Data. The record keeps the differences from the light, the window shows the sums.
pub fn light(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(l) = view.reference.base.and_then(|b| b.lamp) else { return };
    let (b, on) = (Board::new(ui), ui.is_enabled());
    let mut d = form.bytes(b"XLIG").unwrap_or_default();
    for x in &[0.0, 0.0, 0.0, 1.0_f32][(d.len() / 4).min(4)..] {
        d.extend(x.to_le_bytes());
    }
    let was = d.clone();
    let mut put = |k: usize, x: f32| {
        if x.is_finite() {
            d[k * 4..k * 4 + 4].copy_from_slice(&x.to_le_bytes());
        }
    };
    let radius = l.radius + form.bytes(b"XRDS").map_or(0.0, |d| number_at(&d, 0));
    for (k, y, label, own) in [(0, 7, "FOV", l.fov), (1, 22, "Fade", l.fade)] {
        b.text(ui, (20, y + 2, 70, 9), tl(label), Align::Max);
        let mut x = own + number_at(&was, k * 4);
        if b.at(ui, (94, y, 36, 12), on, |ui| ui.add(float(ui, &mut x).range(0.0..=f32::MAX)).changed()) {
            put(k, x - own);
        }
        if b.at(ui, (133, y, 41, 13), on && number_at(&was, k * 4) != 0.0, |ui| button(ui, tl("Default")).clicked()) {
            put(k, 0.0);
        }
    }
    let cap = number_at(&was, 8);
    let end = if cap == 0.0 { radius } else { cap };
    b.text(ui, (10, 40, 80, 9), tl("End distance cap"), Align::Max);
    let mut x = end;
    if b.at(ui, (94, 38, 36, 12), on && l.cap && cap != 0.0, |ui| ui.add(float(ui, &mut x).range(0.01..=f32::MAX)).changed()) {
        put(2, x);
    }
    let mut same = l.cap && cap == 0.0;
    if b.at(ui, (134, 40, 100, 10), on && l.cap, |ui| tick(ui, &mut same, "Same as radius")) {
        put(2, if same { 0.0 } else { radius });
    }
    b.text(ui, (2, 61, 72, 9), short("Shadow Depth Bias"), Align::Max);
    let mut x = number_at(&was, 12);
    let mut changed = b.at(ui, (77, 60, 77, 10), on, |ui| {
        ui.spacing_mut().slider_width = ui.available_width();
        ui.add(egui::Slider::new(&mut x, 0.01..=50.0).show_value(false).clamping(egui::SliderClamping::Never)).changed()
    });
    changed |= b.at(ui, (159, 59, 36, 12), on, |ui| ui.add(float(ui, &mut x).range(0.0..=50.0)).changed());
    if b.at(ui, (201, 59, 38, 13), on, |ui| button(ui, tl("Default")).clicked()) {
        x = depth_bias(radius.min(end));
        changed = true;
    }
    if changed {
        put(3, x);
    }
    if d != was {
        view.note(form.set_bytes(b"XLIG", Some(&d)));
    }
}

/// Where in `XWCU` the current is that the window edits. The data are currents one after another: the linear velocity, the
/// angular one, the place and the kind, and two of the kinds have four numbers more. The CK edits the first that is
/// everywhere (kind 0) and leaves the others alone. Where there is none, the end, for a new one; nothing if the data
/// are broken.
pub fn everywhere(d: &[u8]) -> Option<usize> {
    const SIZES: [usize; 4] = [48, 48, 64, 64];
    let mut at = 0;
    while at < d.len() {
        let kind = d.get(at + 44..at + 48)?;
        match u32::from_le_bytes(kind.try_into().unwrap()) {
            0 => return Some(at),
            k => at += SIZES.get(k as usize)?,
        }
    }
    (at == d.len()).then_some(at)
}

/// The currents of the water of a reference or of a cell. The CK reads them only after their number, `XWCN`: twenty cells
/// of Skyrim.esm have the old `XWCS` instead, with nothing but zeros.
pub fn flow(form: &Form) -> Vec<u8> {
    form.bytes(b"XWCN").and_then(|_| form.bytes(b"XWCU")).unwrap_or_default()
}

/// Velocity `k`, linear or angular, of the current that is everywhere.
pub fn velocity(form: &Form, k: usize) -> [f32; 3] {
    let d = flow(form);
    everywhere(&d).map_or([0.0; 3], |at| std::array::from_fn(|i| number_at(&d, at + k * 16 + i * 4)))
}

/// Set velocity `k`, linear or angular, of water. Water that does not move has no data, as the CK writes it.
pub fn set_velocity(form: &mut Form, k: usize, v: [f32; 3]) -> openck_session::Result<()> {
    let mut d = flow(form);
    let Some(at) = everywhere(&d) else { return Ok(()) };
    d.resize(d.len().max(at + 48), 0);
    for (i, x) in v.into_iter().enumerate() {
        d[at + k * 16 + i * 4..][..4].copy_from_slice(&x.to_le_bytes());
    }
    let still = d.as_chunks::<4>().0.iter().all(|x| f32::from_le_bytes(*x) == 0.0);
    let count = (d.len() as u32 / 16).to_le_bytes();
    if form.bytes(b"XWCS").is_some() {
        form.set_bytes(b"XWCS", None)?;
    }
    form.set_bytes(b"XWCN", (!still).then_some(&count))?;
    form.set_bytes(b"XWCU", (!still).then_some(&d))
}

/// The tab Water Current: a reference of water keeps both velocities in a current of `XWCU`, any other apart.
pub fn currents(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let b = Board::new(ui);
    let water = view.reference.base.is_some_and(|b| b.water);
    for (k, (left, name, sig)) in [(0, "Linear Velocity", b"XCVL"), (117, "Rotational Velocity", b"XCVR")].into_iter().enumerate() {
        b.frame(ui, (8 + left, 7, 107, 73), name);
        let d = if water { flow(form) } else { form.bytes(sig).unwrap_or_default() };
        let at = if water { everywhere(&d) } else { Some(0) };
        let on = ui.is_enabled() && at.is_some();
        let was: [f32; 3] = std::array::from_fn(|i| at.map_or(0.0, |at| number_at(&d, at + k * 16 * usize::from(water) + i * 4)));
        let mut v = was;
        for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            let y = 18 + 21 * i as i16;
            b.text(ui, (11 + left, y + 4, 8, 10), axis, Align::Min);
            b.at(ui, (23 + left, y, 55, 15), on, |ui| ui.add(float(ui, &mut v[i])));
        }
        if b.at(ui, (80 + left, 61, 33, 12), on && was != [0.0; 3], |ui| button(ui, short("Reset")).clicked()) {
            v = [0.0; 3];
        }
        if v == was || v.iter().any(|x| !x.is_finite()) {
            continue;
        }
        let r = if water {
            set_velocity(form, k, v)
        } else {
            let bytes: Vec<u8> = v.into_iter().flat_map(f32::to_le_bytes).collect();
            form.set_bytes(sig, (v != [0.0; 3]).then_some(&bytes))
        };
        view.note(r);
    }
}

/// A list whose references are those of water.
fn of_water(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List) {
    let Some(at) = form.list(l.name) else { return };
    view.refs.kind = Kind::Water;
    crate::layout::grid_at(ui, s, form, view, l, &at);
    view.refs.kind = Kind::Any;
}

pub fn reflected(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    of_water(ui, s, form, view, &REFLECTED);
}

pub fn lit(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    of_water(ui, s, form, view, &LIT);
}

/// The references that say something about this one. The records are theirs, so that a change is made at once and undone
/// like any other.
fn held(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, how: Hold, title: &'static str, kind: Kind) {
    let list = view.reference.held.take().filter(|h| h.0 == how).map_or_else(|| s.held_by(form.form, how), |h| h.1);
    let row = view.row_of(title);
    let id = ui.id().with(title);
    let can = Can { new: &["Add"], delete: true, open: true, ..Can::default() };
    let out = list_box::show(ui, id, ui.available_size(), &[col("Reference", 0.7), col("FormID", 0.3)], list.len(), row, can, &mut |i, c| {
        if c == 0 { ref_pick::ref_name(s, list[i]).into() } else { format!("{:08X}", list[i].0).into() }
    });
    view.rows.insert(title, out.row);
    if let Some(i) = out.open {
        view.open = Some(list[i]);
    }
    if let Some(i) = out.delete {
        view.reference.hold = Some((form.form, how, list[i], false));
    }
    if out.new.is_some() {
        view.reference.adding = Some((how, false));
    }
    if let Some((_, mut started)) = view.reference.adding.take_if(|a| a.0 == how) {
        match ref_pick::choose(ui.ctx(), s, view, &Want::new(kind, &[]), &mut started) {
            None => view.reference.adding = Some((how, started)),
            Some(Some(Some(g))) if !list.contains(&g) => view.reference.hold = Some((form.form, how, g, true)),
            Some(_) => {}
        }
    }
    view.reference.held = Some((how, list));
}

pub fn reflects(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    held(ui, s, form, view, Hold::Reflection, "Reflects", Kind::Dry(form.form));
}

pub fn water_lights(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    held(ui, s, form, view, Hold::Light, "Water Lights", Kind::Light(form.form));
}

pub fn bound_contents(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    held(ui, s, form, view, Hold::Bound, "Bound Contents", Kind::Any);
}

/// The leveled lists of nothing but things of the same type as the base.
pub fn leveled_item(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let (b, on) = (Board::new(ui), ui.is_enabled());
    b.text(ui, (70, 22, 36, 10), tl("Filter"), Align::Max);
    b.at(ui, (109, 20, 125, 12), on, |ui| ui.add_sized(ui.available_size(), egui::TextEdit::singleline(&mut view.reference.filter)));
    b.text(ui, (5, 38, 100, 10), tl("Leveled Item Base Object"), Align::Max);
    let Some(base) = view.reference.base else { return };
    let all = view.reference.lists.get_or_insert_with(|| {
        let mut v: Vec<_> = s.leveled_of(base.sig).into_iter().map(|g| (g, s.editor_id(g))).collect();
        v.sort_by_cached_key(|x| x.1.to_lowercase());
        v
    });
    let list: Vec<&(GlobalId, String)> = all.iter().filter(|x| ref_pick::passes(&x.1, &view.reference.filter)).collect();
    let cur = form.link(b"XLIB");
    let shown = cur.map_or_else(|| tl("NONE").to_string(), |g| s.editor_id(g));
    let pick = b.at(ui, (109, 36, 125, 12), on, |ui| {
        let w = ui.available_width();
        combo_at(ui, "XLIB", &shown, list.len(), |i| list[i].1.clone(), w).0.map(|p| p.map(|i| list[i].0))
    });
    if let Some(g) = pick {
        view.note(form.set_link(b"XLIB", g));
    }
}

/// Only what burns can be put out; a mark that is there can always be taken away.
pub fn no_fire(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = form.flags & NO_FIRE != 0;
    if !on && !view.reference.base.is_some_and(|b| b.fire) {
        ui.disable();
    }
    if tick(ui, &mut on, "Turn Off Fire") {
        form.flags ^= NO_FIRE;
    }
}

fn owner(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], id: &'static str) {
    let cur = form.link(b"XOWN").filter(|g| s.sig_of(*g) == Some(Sig(*sig)));
    if let Some(g) = choose(ui, s, view, id, &[Sig(*sig)], cur) {
        view.note(form.set_link(b"XOWN", g));
        // The rank was one of the other faction.
        view.note(form.set_bytes(b"XRNK", None));
    }
}

pub fn owner_actor(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owner(ui, s, form, view, b"NPC_", "owner actor");
}

pub fn owner_faction(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owner(ui, s, form, view, b"FACT", "owner faction");
}

pub fn owner_rank(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(f) = form.link(b"XOWN").filter(|g| s.sig_of(*g) == Some(Sig(*b"FACT"))) else {
        ui.disable();
        return button_like(ui, "");
    };
    let ranks = s.ranks_of(f);
    let cur = form.bytes(b"XRNK").and_then(|d| Some(i32::from_le_bytes(d.get(..4)?.try_into().ok()?)));
    let name = |r: &(i32, String)| if r.1.is_empty() { r.0.to_string() } else { format!("{} {}", r.0, r.1) };
    let shown = cur.map_or_else(|| tl("NONE").to_string(), |x| ranks.iter().find(|r| r.0 == x).map_or_else(|| x.to_string(), name));
    let w = ui.available_width();
    if let Some(p) = combo_at(ui, "rank", &shown, ranks.len(), |i| name(&ranks[i]), w).0 {
        let to = p.map(|i| ranks[i].0.to_le_bytes());
        view.note(form.set_bytes(b"XRNK", to.as_ref().map(|b| &b[..])));
    }
}

/// Without a lock there is no subrecord.
pub fn lock(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = locked(form, view);
    if tick(ui, &mut on, "Locked") {
        view.note(form.set_bytes(b"XLOC", on.then_some(&[0; 20][..])));
    }
}

/// The tab Teleport. The other door gets its teleport when the window is saved (`Session::apply`).
pub fn teleport(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    const AT: Seats = Seats { tick: (61, 15, 125, 14), label: "Select Reference in Render Window", filter: None, cell: (51, 32, 178, 12), reference: (51, 47, 178, 12) };
    let (b, on) = (Board::new(ui), ui.is_enabled());
    b.frame(ui, (4, 7, 235, 95), "");
    let now = form.teleport();
    let mut there = now.is_some();
    if b.at(ui, (13, 3, 42, 9), on, |ui| tick(ui, &mut there, "Teleport")) {
        let r = if there { s.lead_to(form, None) } else { form.set_teleport(None) };
        view.note(r);
    }
    let on = on && now.is_some();
    let door = now.and_then(|t| t.door);
    b.text(ui, (12, 17, 47, 10), short("Linked Door:"), Align::Min);
    b.text(ui, (12, 34, 34, 10), tl("Cell"), Align::Max);
    b.text(ui, (6, 48, 42, 10), tl("Reference"), Align::Max);
    if let Some(g) = ref_pick::inside(ui, b, AT, on, s, view, "XTEL", &Want::new(Kind::Door(form.form), &[]), door) {
        let r = s.lead_to(form, g);
        let ok = r.is_ok();
        view.note(r);
        let both = s.door_conflicts(form);
        if ok && !both.is_empty() {
            let what: Vec<&str> = both.into_iter().map(tl).collect();
            view.fail(format!("{} {}", tl("Both doors have this data; saving removes it from the linked door:"), what.join(", ")));
        }
    }
    let mut quiet = now.is_some_and(|t| t.flags & 1 != 0);
    if b.at(ui, (186, 17, 53, 9), on, |ui| tick(ui, &mut quiet, "No alarm"))
        && let Some(mut t) = form.teleport()
    {
        t.flags ^= 1;
        view.note(form.set_teleport(Some(t)));
    }
    if b.at(ui, (14, 62, 100, 14), door.is_some(), |ui| button(ui, tl("View Linked Door")).clicked()) {
        view.refs.look = door;
    }
    if b.at(ui, (130, 62, 100, 14), door.is_some(), |ui| button(ui, tl("View Teleport Marker")).clicked()) {
        view.reference.arrival = Some(form.form);
    }
    b.text(ui, (14, 85, 88, 9), tl("Teleport Loc Name"), Align::Max);
    let message = b.at(ui, (106, 83, 123, 12), on, |ui| choose(ui, s, view, "XTNM", &[Sig(*b"MESG")], form.link(b"XTNM")));
    if let Some(g) = message {
        view.note(form.set_link(b"XTNM", g));
    }
}

/// How a number of the tab Extra lies in its subrecord.
#[derive(Clone, Copy, PartialEq)]
enum As {
    Whole,
    Float,
    Byte,
}

/// A number the reference may have instead of that of its base: the subrecord, the places of the label, the number and
/// the button that takes it away.
struct Own {
    sig: &'static [u8; 4],
    label: &'static str,
    kind: As,
    text: Seat,
    at: Seat,
    default: Seat,
    /// The types of base it is for; none is any.
    of: &'static [&'static [u8; 4]],
}

#[rustfmt::skip]
static EXTRA: [Own; 7] = [
    Own { sig: b"XCNT", label: "Count", kind: As::Whole, text: (3, 7, 33, 9), at: (38, 5, 34, 12), default: (77, 5, 41, 13), of: &[] },
    Own { sig: b"XCHG", label: "Charge", kind: As::Float, text: (3, 38, 33, 9), at: (38, 35, 34, 12), default: (77, 35, 41, 13), of: &[b"WEAP", b"ARMO"] },
    Own { sig: b"XTIM", label: "Time left", kind: As::Float, text: (3, 53, 33, 9), at: (38, 50, 33, 12), default: (77, 50, 41, 13), of: &[b"LIGH"] },
    Own { sig: b"XRDS", label: "Radius", kind: As::Float, text: (122, 28, 35, 9), at: (159, 26, 34, 12), default: (197, 26, 41, 13), of: &[] },
    Own { sig: b"XHTW", label: "Head-tracking weight", kind: As::Float, text: (122, 45, 52, 19), at: (176, 47, 34, 12), default: (212, 47, 29, 13), of: &[] },
    Own { sig: b"XFVC", label: "Favor Cost", kind: As::Float, text: (122, 64, 52, 9), at: (176, 62, 34, 12), default: (212, 62, 29, 13), of: &[] },
    Own { sig: b"XALP", label: "Alpha cutoff", kind: As::Byte, text: (0, 67, 36, 9), at: (38, 65, 34, 12), default: (77, 65, 41, 13), of: &[] },
];

/// The number of the base that stands for the reference's own one, which is not written when it is the same.
fn of_base(sig: &[u8; 4], b: &Base) -> Option<f32> {
    match sig {
        b"XCHG" => Some(b.charge),
        b"XTIM" => b.lamp?.time,
        _ => None,
    }
}

/// What has a radius of its own.
fn sized(view: &FormView) -> bool {
    !is(view, &[b"ACTI", b"TACT", b"CONT", b"DOOR", b"FURN", b"IDLM", b"NPC_"])
}

pub fn extra(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let (b, on) = (Board::new(ui), ui.is_enabled());
    for x in &EXTRA {
        let on = on && form.path(x.sig).is_some() && (x.of.is_empty() || is(view, x.of)) && (x.sig != b"XCNT" || thing(form, view)) && (x.sig != b"XRDS" || sized(view));
        let base = view.reference.base.as_ref().and_then(|b| of_base(x.sig, b));
        let on = on && (x.sig != b"XTIM" || base.is_some());
        let whole = if x.sig == b"XRDS" { view.reference.base.and_then(|b| b.lamp).map_or(0.0, |l| l.radius) } else { 0.0 };
        b.text(ui, x.text, tl(x.label), Align::Min);
        let data = form.bytes(x.sig);
        let there = data.is_some();
        let mut d = data.unwrap_or_else(|| match x.kind {
            As::Byte => vec![0; 2],
            As::Whole => 1u32.to_le_bytes().to_vec(),
            As::Float => base.unwrap_or(0.0).to_le_bytes().to_vec(),
        });
        let changed = b.at(ui, x.at, on, |ui| {
            if !there {
                ui.visuals_mut().override_text_color = Some(ui.visuals().weak_text_color());
            }
            match x.kind {
                As::Float => {
                    let mut t = whole + number_at(&d, 0);
                    let c = ui.add(float(ui, &mut t)).changed() && t.is_finite();
                    if c {
                        d[..4].copy_from_slice(&(t - whole).to_le_bytes());
                    }
                    c
                }
                As::Whole => {
                    let mut t = i32::from_le_bytes(d[..4].try_into().unwrap());
                    let c = ui.add(egui::DragValue::new(&mut t).range(0..=i32::MAX)).changed();
                    d[..4].copy_from_slice(&t.to_le_bytes());
                    c
                }
                As::Byte => ui.add(egui::DragValue::new(&mut d[0])).changed(),
            }
        });
        if changed {
            let own = base.is_none_or(|b| b != number_at(&d, 0));
            view.note(form.set_bytes(x.sig, own.then_some(&d[..])));
        }
        if b.at(ui, x.default, on && there, |ui| button(ui, tl("Default")).clicked()) {
            view.note(form.set_bytes(x.sig, None));
        }
    }
    b.text(ui, (122, 78, 30, 9), tl("Horse"), Align::Min);
    let horse = actor(form, view) && form.path(b"XHOR").is_some();
    if b.at(ui, (153, 76, 85, 13), on && horse, |ui| {
        let r = ref_pick::button(ui, s, view, "XHOR", &Want::new(Kind::Any, &[Sig(*b"ACHR")]), form.link(b"XHOR"), None);
        r.map(|g| view.note(form.set_link(b"XHOR", g))).is_some()
    }) {
        ui.ctx().request_repaint();
    }
    let mut sky = form.flags & SKY_MARKER != 0;
    if b.at(ui, (175, 93, 60, 9), on && is(view, &[b"STAT"]) && outside(form, view), |ui| tick(ui, &mut sky, "Sky Marker")) {
        form.flags ^= SKY_MARKER;
    }
}

/// The dialog 3248: one reference in the first four bytes of a subrecord; what follows them stays.
#[allow(clippy::too_many_arguments)]
fn single(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], size: usize, kind: Kind, id: &'static str, title: &'static str) {
    const AT: Seats = Seats { tick: (67, 11, 162, 14), label: "Select Reference in Render Window", filter: None, cell: (68, 31, 161, 12), reference: (68, 48, 161, 12) };
    let (b, on) = (Board::new(ui), ui.is_enabled());
    b.text(ui, (4, 13, 61, 10), short(title), Align::Min);
    b.text(ui, (30, 33, 34, 9), tl("Cell"), Align::Max);
    b.text(ui, (20, 49, 44, 10), tl("Reference"), Align::Max);
    let data = form.bytes(sig);
    let cur = data.as_ref().and_then(|d| Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?))).filter(|x| *x != 0).map(GlobalId);
    if let Some(g) = ref_pick::inside(ui, b, AT, on, s, view, id, &Want::new(kind, &[]), cur).filter(|g| *g != Some(form.form)) {
        let to = g.map(|g| {
            let mut d = data.unwrap_or_default();
            d.resize(d.len().max(size), 0);
            d[..4].copy_from_slice(&g.0.to_le_bytes());
            d
        });
        view.note(form.set_bytes(sig, to.as_deref()));
    }
    let seen = cur.filter(|g| *g != ref_pick::PLAYER);
    if b.at(ui, (14, 68, 215, 14), seen.is_some(), |ui| button(ui, tl("View Selected Reference")).clicked()) {
        view.refs.look = seen;
    }
}

pub fn enable_parent(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    single(ui, s, form, view, b"XESP", 8, Kind::Parent(form.form), "XESP", "Copy Enable State From:");
    let (b, on) = (Board::new(ui), ui.is_enabled());
    let Some(mut d) = form.bytes(b"XESP").filter(|d| d.len() >= 5) else {
        for (at, name) in OPTIONS {
            b.at(ui, at, false, |ui| tick(ui, &mut false, name));
        }
        return;
    };
    const OPTIONS: [(Seat, &str); 3] =
        [((4, 88, 180, 10), "Set Enable State to Opposite of Parent"), ((195, 84, 44, 9), "Pop In"), ((195, 95, 44, 9), "Pop Out")];
    for (bit, (at, name)) in OPTIONS.into_iter().enumerate() {
        let mut x = d[4] >> bit & 1 == 1;
        if b.at(ui, at, on, |ui| tick(ui, &mut x, name)) {
            d[4] ^= 1 << bit;
            view.note(form.set_bytes(b"XESP", Some(&d)));
        }
    }
}

pub fn multibound(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    single(ui, s, form, view, b"XMBR", 4, Kind::Bound(form.form), "XMBR", "MultiBound Reference:");
}

pub fn attach(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    single(ui, s, form, view, b"XATR", 4, Kind::Any, "XATR", "Attach 3D to Ref Node:");
}

pub fn spawn_container(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    single(ui, s, form, view, b"XSPC", 4, Kind::Container, "XSPC", "Placed-In Container:");
}

/// Where one comes out of a door that leads to a random place.
pub fn teleport_ref(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    single(ui, s, form, view, b"XRTM", 4, Kind::Parameter, "XRTM", "Use Ref As Teleport Loc:");
}

const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: false }
}

pub static LINKED: List = List::new("Linked References", "Linked References", &[(0, "Keyword/Ref", "Keyword"), (0, "Ref", "Reference")]);
pub static REFLECTED: List = List::new("Reflected/Refracted By", "Reflected/Refracted By", &[(0, "Reference", "Water"), (0, "Type", "Type")]);
pub static LIT: List = List::new("Lit Water", "Lit Water", &[(0, "", "Water")]);
pub static PARENTS: List =
    List { sync: Some(parents), ..List::new("Activate Parent Refs", "Activate Parents", &[(0, "Reference", "Reference"), (0, "Delay", "Delay")]) };

pub fn parents_at(form: &Form, _: &FormView) -> Option<(openck_model::Path, &'static str)> {
    Some((crate::layout::under(form, &["Activate Parents", PARENTS.name])?, ""))
}

/// The game has the flag wherever there are parents, and only there.
fn parents(form: &mut Form, _: &Form, view: &mut FormView) {
    let n = parents_at(form, view).map_or(0, |(p, _)| form.value.element_count(&p));
    let (some, flag) = (n > 0, form.bytes(b"XAPD").is_some());
    if some != flag {
        view.note(form.set_bytes(b"XAPD", some.then_some(&[0][..])));
    }
}

pub fn parent_only(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(d) = form.bytes(b"XAPD") else {
        ui.disable();
        tick(ui, &mut false, "Parent Activate Only");
        return;
    };
    let mut on = d.first().is_some_and(|x| *x != 0);
    if tick(ui, &mut on, "Parent Activate Only") {
        view.note(form.set_bytes(b"XAPD", Some(&[u8::from(on)])));
    }
}

/// The references linked to this one; a double click opens one.
pub fn linked_from(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let list = view.reference.from.take().unwrap_or_else(|| {
        let Ok(w) = s.build_world() else { return Vec::new() };
        let mut v: Vec<_> =
            w.refs.values().filter(|r| !r.deleted).flat_map(|r| r.linked.iter().filter(|l| l.target == form.form).map(|l| (l.keyword, r.id))).collect();
        v.sort_by_key(|x| (x.1.0, x.0.map(|k| k.0)));
        v
    });
    let row = view.row_of("Linked From");
    let id = ui.id().with("linked from");
    let out = list_box::show(ui, id, ui.available_size(), &[col("Keyword", 0.4), col("Reference", 0.6)], list.len(), row, Can { open: true, ..Can::default() }, &mut |i, c| {
        if c == 0 { list[i].0.map(|k| s.editor_id(k)).unwrap_or_default().into() } else { ref_pick::ref_name(s, list[i].1).into() }
    });
    view.rows.insert("Linked From", out.row);
    if let Some(i) = out.open {
        view.open = Some(list[i].1);
    }
    view.reference.from = Some(list);
}

/// Either a light or a region gives the light: while one is chosen, the other list is grey.
fn emittance(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], id: &'static str) {
    let cur = form.link(b"XEMI");
    let own = cur.filter(|g| s.sig_of(*g) == Some(Sig(*sig)));
    if own != cur {
        ui.disable();
    }
    if let Some(g) = choose(ui, s, view, id, &[Sig(*sig)], own) {
        view.note(form.set_link(b"XEMI", g));
    }
}

pub fn light_inside(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    emittance(ui, s, form, view, b"LIGH", "XEMI LIGH");
}

pub fn light_outside(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    emittance(ui, s, form, view, b"REGN", "XEMI REGN");
}

/// One type, though the subrecord could hold several.
pub fn ref_type(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut ids = form.ids(b"XLRT");
    if let Some(g) = choose(ui, s, view, "XLRT", &[Sig(*b"LCRT")], ids.first().copied()) {
        match g {
            Some(g) if ids.is_empty() => ids.push(g),
            Some(g) => ids[0] = g,
            None => ids.clear(),
        }
        let r = if ids.is_empty() { form.set_bytes(b"XLRT", None) } else { form.set_ids(b"XLRT", &ids) };
        view.note(r);
    }
}

pub fn marker(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = marked(form, view);
    if tick(ui, &mut on, "Marker Data") {
        view.note(form.set_bytes(b"XMRK", on.then_some(&[][..])));
        view.note(form.set_bytes(b"FNAM", on.then_some(&[0][..])));
        view.note(form.set_bytes(b"TNAM", on.then_some(&[0, 0][..])));
        if !on {
            view.note(form.set_bytes(b"FULL", None));
        }
    }
}

/// A form of a room and the bit of its header that says there is one.
fn room(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], of: &'static [u8; 4], bit: u8) {
    if let Some(g) = choose(ui, s, view, if bit == 0x40 { "room image" } else { "room light" }, &[Sig(*of)], form.link(sig)) {
        let mut head = form.bytes(b"XRMR").unwrap_or_default();
        head.resize(head.len().max(4), 0);
        head[1] = if g.is_some() { head[1] | bit } else { head[1] & !bit };
        view.note(form.set_bytes(b"XRMR", Some(&head)));
        view.note(form.set_link(sig, g));
    }
}

pub fn room_image(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    room(ui, s, form, view, b"INAM", b"IMGS", 0x40);
}

pub fn room_light(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    room(ui, s, form, view, b"LNAM", b"LGTM", 0x80);
}

/// The base decides until an option of the reference's own is asked for.
pub fn inherit(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut on = !overloads(form, view);
    if tick(ui, &mut on, "Inherit From Base Object") {
        form.flags &= !crate::dialogs::NAV;
        if !on {
            form.flags |= GEOMETRY;
        }
    }
}

/// The path of a subrecord inside a member; the first element of a list.
fn within(form: &Form, at: &[u16], sig: &[u8; 4]) -> Option<Vec<u16>> {
    let next = |k: u16| [at, &[k]].concat();
    match member_at(form.value.def, at)? {
        MemberDef::Sub(d) => (d.sig == *sig).then(|| at.to_vec()),
        MemberDef::Struct(d) => (0..d.members.len() as u16).find_map(|k| within(form, &next(k), sig)),
        MemberDef::Array(_) => within(form, &next(0), sig),
        _ => None,
    }
}

/// The tab Patrol Data. ⚠ The script of old plugins is not shown: Skyrim does not run it.
pub fn patrol(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let (b, on) = (Board::new(ui), ui.is_enabled());
    let mut there = form.list_len("Patrol") > 0;
    if b.at(ui, (6, 6, 70, 10), on, |ui| tick(ui, &mut there, "Patrol Data")) {
        if there {
            match form.list_add("Patrol") {
                Ok(p) => {
                    for (sig, data) in [(b"XPRD", &[0; 4][..]), (b"XPPA", &[]), (b"INAM", &[0; 4]), (b"PDTO", &[0; 8])] {
                        if let Some(p) = within(form, &p, sig) {
                            view.note(form.set_bytes_at(&p, data));
                        }
                    }
                }
                Err(e) => view.fail(e.to_string()),
            }
        } else {
            view.note(form.list_remove("Patrol", 0));
        }
    }
    let el = form.list("Patrol").filter(|_| form.list_len("Patrol") > 0).map(|p| [&p[..], &[0]].concat());
    let part = |form: &Form, sig: &'static [u8; 4]| el.as_ref().and_then(|p| within(form, p, sig));
    b.text(ui, (6, 30, 45, 8), short("Idle Time"), Align::Min);
    let time = part(form, b"XPRD");
    let mut t = time.as_ref().and_then(|p| form.bytes_at(p)).map_or(0.0, |d| number_at(&d, 0));
    if b.at(ui, (52, 28, 60, 12), on && time.is_some(), |ui| ui.add(float(ui, &mut t)).changed())
        && let Some(p) = &time
    {
        view.note(form.set_bytes_at(p, &t.max(0.0).to_le_bytes()));
    }
    let mut row = |ui: &mut Ui, form: &mut Form, view: &mut FormView, y: i16, label, sig: &'static [u8; 4], of: &'static [u8; 4], at: usize| {
        b.text(ui, (6, y + 2, 42, 8), tl(label), Align::Min);
        let path = part(form, sig);
        let data = path.as_ref().and_then(|p| form.bytes_at(p)).filter(|d| d.len() >= at + 4);
        // A topic given by its subtype is not a form.
        let can = data.as_ref().is_some_and(|d| at == 0 || d[..4] == [0; 4]);
        let cur = data.as_ref().filter(|_| can).map(|d| u32::from_le_bytes(d[at..at + 4].try_into().unwrap())).filter(|x| *x != 0).map(GlobalId);
        let pick = b.at(ui, (52, y, 182, 12), on && can, |ui| choose(ui, s, view, label, &[Sig(*of)], cur));
        if let (Some(g), Some(p), Some(mut d)) = (pick, path, data) {
            d[at..at + 4].copy_from_slice(&g.map_or(0, |g| g.0).to_le_bytes());
            view.note(form.set_bytes_at(&p, &d));
        }
    };
    row(ui, form, view, 46, "Topic", b"PDTO", b"DIAL", 4);
    row(ui, form, view, 64, "Idle", b"INAM", b"IDLE", 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CK writes neither the charge nor the time that the base has itself; the bounds are of one marker only.
    #[test]
    fn what_the_base_says() {
        let base = |id, sig: &[u8; 4], time| Base {
            id: GlobalId(id),
            sig: Sig(*sig),
            currents: false,
            leveled: false,
            water: false,
            interior: true,
            random: false,
            fire: false,
            lamp: Some(Lamp { time, ..Lamp::default() }),
            charge: 500.0,
        };
        let torch = base(0x801, b"LIGH", Some(240.0));
        assert_eq!((of_base(b"XTIM", &torch), of_base(b"XCHG", &torch), of_base(b"XRDS", &torch)), (Some(240.0), Some(500.0), None));
        assert_eq!(of_base(b"XTIM", &base(0x802, b"LIGH", None)), None);
        let dynamic = Base { lamp: Some(Lamp { dynamic: true, ..Lamp::default() }), ..base(0x802, b"LIGH", None) };
        assert_eq!((torch.lights_water(), dynamic.lights_water(), base(0x803, b"STAT", None).lights_water()), (true, false, false));
    }

    #[test]
    fn the_current_that_is_everywhere() {
        let one = |kind: u32| {
            let mut d = vec![0; if kind > 1 { 64 } else { 48 }];
            d[44..48].copy_from_slice(&kind.to_le_bytes());
            d
        };
        assert_eq!((everywhere(&[]), everywhere(&one(0)), everywhere(&one(3))), (Some(0), Some(0), Some(64)));
        assert_eq!(everywhere(&[one(1), one(3), one(0), one(0)].concat()), Some(112));
        assert_eq!((everywhere(&one(9)), everywhere(&one(3)[..50])), (None, None));
    }

    /// A second current of the water stays as it was, and water that stops has no data.
    #[test]
    fn velocities_of_water() {
        let Some(mut s) = crate::rule_knobs::tests::open("OpenCK-velocity-test.esp") else { return };
        s.build_world().unwrap();
        // The water of 00024C44 flows at 0.696, -0.719.
        let mut f = s.open_form(GlobalId(0x24C44)).unwrap();
        let d = f.bytes(b"XWCU").unwrap();
        assert!((number_at(&d, 0) - 0.696).abs() < 0.001 && everywhere(&d) == Some(0));
        let mut other = vec![0; 64];
        other[..4].copy_from_slice(&7.0_f32.to_le_bytes());
        other[44..48].copy_from_slice(&3_u32.to_le_bytes());
        f.set_bytes(b"XWCN", Some(&7_u32.to_le_bytes())).unwrap();
        f.set_bytes(b"XWCU", Some(&[other.clone(), d].concat())).unwrap();
        set_velocity(&mut f, 1, [0.0, 2.5, 0.0]).unwrap();
        s.apply(&f).unwrap();
        let mut f = s.open_form(GlobalId(0x24C44)).unwrap();
        let d = f.bytes(b"XWCU").unwrap();
        assert_eq!((f.bytes(b"XWCN").unwrap()[0], &d[..64], number_at(&d, 84)), (7, &other[..], 2.5));
        // Nothing but the still current is left: both subrecords go.
        f.set_bytes(b"XWCU", Some(&d[64..])).unwrap();
        set_velocity(&mut f, 0, [0.0; 3]).unwrap();
        assert!(f.bytes(b"XWCU").is_some());
        set_velocity(&mut f, 1, [0.0; 3]).unwrap();
        assert!(f.bytes(b"XWCU").is_none() && f.bytes(b"XWCN").is_none());
        set_velocity(&mut f, 0, [1.0, 0.0, 0.0]).unwrap();
        assert_eq!((f.bytes(b"XWCN").unwrap()[0], f.bytes(b"XWCU").unwrap().len()), (3, 48));
    }

    /// The radius and the bias of lights of Skyrim.esm; 964 of 1550 numbers there are those of the button Default.
    #[test]
    fn the_depth_bias_of_the_ck() {
        for (radius, bias) in [(261.636, 2.2181), (368.49, 16.2546), (440.672, 19.8249), (525.282, 22.6487), (655.194, 25.6649), (918.866, 29.6212)] {
            assert!((depth_bias(radius) - bias).abs() < 0.01, "{radius}: {}", depth_bias(radius));
        }
    }
}
