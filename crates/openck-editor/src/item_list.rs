//! The items of a container, an actor and a leveled list: the table of the CK, the fields of the chosen row, the owner
//! and Preview Calculated Result (docs/ck/form-windows.md#предметы).

use eframe::egui::{self, Align, DragValue, Ui, vec2};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, Found, Leveled, Session, Spreads, put_found, roll};

use crate::forms::{FormView, choose};
use crate::i18n::tl;
use crate::layout::{self, List, Path, Show, Table, element, label_in, list_table};
use crate::list_box::{self, Can, Cell, Col};

const fn col(title: &'static str, share: f32) -> Col {
    Col { title, share, center: true }
}

/// The columns, their order and shares are the CK's.
const ITEM_TABLE: Table = &[
    (col("Count", 0.2), Show::Field(1)),
    (col("Object ID", 0.5), Show::Form(0)),
    (col("Owner", 0.1), Show::With(owner_text)),
    (col("Health", 0.1), Show::With(health_text)),
    (col("Value", 0.1), Show::With(value_text)),
];

pub const LEVELED_TABLE: Table = &[
    (col("Level", 0.15), Show::Field(0)),
    (col("Count", 0.15), Show::Field(2)),
    (col("Form Editor ID", 0.4), Show::Form(1)),
    (col("Owner", 0.15), Show::With(owner_text)),
    (col("Health %", 0.15), Show::With(health_text)),
];

pub static ITEMS: List =
    List { table: ITEM_TABLE, like: true, sort: Some(1), ..List::new("Items", "Item List", &[(0, "Item", "Object"), (0, "Count", "Count")]) };

pub static LEVELED: List = List {
    table: LEVELED_TABLE,
    like: true,
    ..List::new("Leveled List Entries", "Entries", &[(0, "Level", "Level"), (0, "Item", "Object"), (0, "Count", "Count")])
};

pub static LEVELED_NPCS: List = List {
    table: LEVELED_TABLE,
    like: true,
    ..List::new("Leveled List Entries", "Entries", &[(0, "Level", "Level"), (0, "NPC", "Object"), (0, "Count", "Count")])
};

pub static LEVELED_SPELLS: List = List {
    table: LEVELED_TABLE,
    like: true,
    ..List::new("Leveled List Entries", "Entries", &[(0, "Level", "Level"), (0, "Spell", "Object"), (0, "Count", "Count")])
};

fn is_leveled(form: &Form) -> bool {
    matches!(&form.sig.0, b"LVLI" | b"LVLN" | b"LVSP")
}

/// The list a form keeps its items in, and which of its columns are the form and the count.
fn list_of(form: &Form, view: &FormView) -> Option<(&'static List, Path, usize)> {
    let l: &'static List = match &form.sig.0 {
        b"LVLI" => &LEVELED,
        b"LVLN" => &LEVELED_NPCS,
        b"LVSP" => &LEVELED_SPELLS,
        _ => &ITEMS,
    };
    // The items of an alias, not of the quest.
    let at = if form.sig.0 == *b"QUST" { crate::quest::of_alias(form, view, l.name)?.0 } else { form.list(l.name)? };
    Some((l, at, usize::from(is_leveled(form))))
}

/// The number in a column of element `i`.
fn number(form: &Form, list: &[u16], i: usize, l: &List, k: usize) -> i64 {
    layout::number(form, list, i, l.cols[k]).unwrap_or(0)
}

/// `COED`: the owner, the global variable or the rank, the condition. It is there only when it says something.
#[derive(Clone, Copy, PartialEq)]
struct Extra {
    owner: u32,
    data: u32,
    condition: f32,
}

fn extra_path(form: &Form, list: &[u16], i: usize) -> Path {
    [&element(form, list, i)[..], &[1]].concat()
}

fn extra(form: &Form, list: &[u16], i: usize) -> Extra {
    let b = form.bytes_at(&extra_path(form, list, i)).filter(|b| b.len() >= 12);
    let at = |i: usize| b.as_ref().map_or(0, |b| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]));
    Extra { owner: at(0), data: at(4), condition: if b.is_some() { f32::from_bits(at(8)) } else { 1.0 } }
}

fn set_extra(s: &Session, form: &mut Form, view: &mut FormView, list: &[u16], i: usize, x: Extra) {
    let p = extra_path(form, list, i);
    if x.owner == 0 && x.condition == 1.0 {
        form.value.remove_path(&p);
        return;
    }
    view.note(s.set_owner(form, &p, GlobalId(x.owner), x.data, x.condition));
}

/// Armour and weapons wear out; the CK leaves the cell of the rest empty ⚠.
fn wears(s: &Session, g: GlobalId) -> bool {
    s.sig_of(g).is_some_and(|x| matches!(&x.0, b"ARMO" | b"WEAP"))
}

fn form_in(form: &Form, list: &[u16], i: usize) -> GlobalId {
    let name = match &form.sig.0 {
        b"LVLN" => "NPC",
        b"LVSP" => "Spell",
        _ => "Item",
    };
    GlobalId(layout::number(form, list, i, (0, name, "")).unwrap_or(0) as u32)
}

pub fn owner_text(s: &Session, form: &Form, list: &[u16], i: usize) -> String {
    let x = extra(form, list, i);
    let name = |id: u32| s.editor_id(GlobalId(id));
    match s.sig_of(GlobalId(x.owner)).filter(|_| x.owner != 0).map(|t| t.0).as_ref() {
        Some(b"FACT") => {
            let title = s.ranks_of(GlobalId(x.owner)).into_iter().find(|r| r.0 == x.data as i32).map(|r| r.1).filter(|t| !t.is_empty());
            format!("Faction: {}, Rank: {}", name(x.owner), title.unwrap_or_else(|| (x.data as i32).to_string()))
        }
        Some(_) if x.data != 0 => format!("NPC: {}, Global: {}", name(x.owner), name(x.data)),
        Some(_) => format!("NPC: {}", name(x.owner)),
        None => String::new(),
    }
}

pub fn health_text(s: &Session, form: &Form, list: &[u16], i: usize) -> String {
    if wears(s, form_in(form, list, i)) { format!("{:.2} %", extra(form, list, i).condition * 100.0) } else { String::new() }
}

fn value_text(s: &Session, form: &Form, list: &[u16], i: usize) -> String {
    let n = layout::number(form, list, i, (0, "Count", "")).unwrap_or(0) as i32;
    s.item_value(form_in(form, list, i)).wrapping_mul(n).to_string()
}

/// The table itself.
pub fn table(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if let Some((l, at, _)) = list_of(form, view) {
        let size = ui.available_size();
        list_table(ui, s, form, view, l, &at, size);
    }
}

/// The chosen row.
fn chosen(form: &Form, view: &FormView) -> Option<(Path, usize)> {
    let (l, at, _) = list_of(form, view)?;
    let n = form.value.element_count(&at);
    let row = view.row_of(l.name);
    (row < n).then_some((at, row))
}

/// Draw a field of the owner; nothing is chosen — an empty grey one.
fn owned(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, draw: impl FnOnce(&mut Ui, &mut Session, &mut FormView, &mut Extra)) {
    let at = chosen(form, view);
    let was = at.as_ref().map_or(Extra { owner: 0, data: 0, condition: 1.0 }, |(p, i)| extra(form, p, *i));
    let mut x = was;
    if at.is_none() {
        ui.disable();
    }
    draw(ui, s, view, &mut x);
    if let Some((p, i)) = at.filter(|_| x != was) {
        set_extra(s, form, view, &p, i, x);
    }
}

pub fn health(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owned(ui, s, form, view, |ui, _, _, x| {
        let mut p = x.condition * 100.0;
        if ui.add(DragValue::new(&mut p).range(0.0..=f32::MAX).speed(0.5).fixed_decimals(2)).changed() {
            x.condition = p / 100.0;
        }
    });
}

fn is(s: &Session, id: u32, sig: &[u8; 4]) -> bool {
    id != 0 && s.sig_of(GlobalId(id)) == Some(Sig(*sig))
}

/// An NPC and a faction exclude each other, as in the CK.
fn owner(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, sig: &'static [u8; 4], other: &'static [u8; 4]) {
    owned(ui, s, form, view, |ui, s, view, x| {
        if is(s, x.owner, other) {
            ui.disable();
        }
        let cur = is(s, x.owner, sig).then_some(GlobalId(x.owner));
        let id = std::str::from_utf8(sig).unwrap_or("?");
        if let Some(g) = choose(ui, s, view, id, &[Sig(*sig)], cur) {
            // No global variable, the lowest rank.
            (x.owner, x.data) = (g.map_or(0, |g| g.0), 0);
        }
    });
}

pub fn npc(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owner(ui, s, form, view, b"NPC_", b"FACT");
}

pub fn faction(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owner(ui, s, form, view, b"FACT", b"NPC_");
}

pub fn global(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owned(ui, s, form, view, |ui, s, view, x| {
        let on = is(s, x.owner, b"NPC_");
        if !on {
            ui.disable();
        }
        let cur = Some(GlobalId(x.data)).filter(|g| on && g.0 != 0);
        if let Some(g) = choose(ui, s, view, "GLOB", &[Sig(*b"GLOB")], cur) {
            x.data = g.map_or(0, |g| g.0);
        }
    });
}

pub fn rank(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    owned(ui, s, form, view, |ui, s, _, x| {
        let ranks = if is(s, x.owner, b"FACT") { s.ranks_of(GlobalId(x.owner)) } else { Vec::new() };
        if ranks.is_empty() {
            ui.disable();
        }
        let name = |r: &(i32, String)| if r.1.is_empty() { r.0.to_string() } else { format!("{} {}", r.0, r.1) };
        let shown = ranks.iter().find(|r| r.0 == x.data as i32).map_or(String::new(), name);
        egui::ComboBox::from_id_salt("rank").width(ui.available_width()).selected_text(shown).truncate().show_ui(ui, |ui| {
            for r in &ranks {
                let mut cur = x.data as i32;
                if ui.selectable_value(&mut cur, r.0, name(r)).clicked() {
                    x.data = cur as u32;
                }
            }
        });
    });
}

/// Chance None: with a global variable it is the variable's, and is only shown.
pub fn chance(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let mut x = form.bytes(b"LVLD").and_then(|b| b.first().copied()).unwrap_or(0);
    if let Some(v) = form.link(b"LVLG").and_then(|g| s.global_value(g)) {
        ui.disable();
        x = v.clamp(0.0, 255.0) as u8;
    }
    if ui.add(DragValue::new(&mut x).range(0..=100)).changed() {
        view.note(form.set_bytes(b"LVLD", Some(&[x])));
    }
}

/// The CK's sum: every count without its sign times the weight; a leveled list weighs −1.
pub fn encumbrance(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some((l, at, item)) = list_of(form, view) else { return };
    let sum: f32 = (0..form.value.element_count(&at))
        .map(|i| {
            let g = GlobalId(number(form, &at, i, l, item) as u32);
            if g.0 == 0 { 0.0 } else { number(form, &at, i, l, item + 1).unsigned_abs() as f32 * s.item_weight(g) }
        })
        .sum();
    let rect = ui.max_rect();
    if form.sig.0 == *b"CONT" {
        let max = form.bytes(b"DATA").filter(|b| b.len() >= 5).map_or(0.0, |b| f32::from_le_bytes([b[1], b[2], b[3], b[4]]));
        let (top, bottom) = rect.split_top_bottom_at_fraction(0.5);
        label_in(ui, top, &format!("{}:", tl("Encumbrance")), Align::Center);
        label_in(ui, bottom, &format!("{sum:.2} / {max:.2}"), Align::Center);
    } else {
        let max = form.link(b"RNAM").and_then(|r| s.carry_weight(r)).unwrap_or(0.0);
        label_in(ui, rect, &format!("{} {} / {}", tl("Encumbrance"), sum as i32, max as i32), Align::Max);
    }
}

fn asked(ui: &mut Ui, x: &mut Option<u16>) {
    let mut n = x.unwrap_or(1);
    if ui.add(DragValue::new(&mut n).range(1..=u16::MAX)).changed() {
        *x = Some(n);
    }
}

/// Preview Level and Preview Count: they are not of the form.
pub fn level(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    asked(ui, &mut view.preview_level);
}

pub fn count(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    asked(ui, &mut view.preview_count);
}

/// What the items of the window give now, with what is not applied yet.
fn result(s: &Session, form: &Form, view: &FormView, level: u16, count: u16, by: Spreads, dice: &mut dyn FnMut(u32) -> u32) -> Vec<Found> {
    let Some((l, at, item)) = list_of(form, view) else { return Vec::new() };
    let rows = 0..form.value.element_count(&at);
    let list = |g| s.leveled(g, by);
    let get = |i, k| number(form, &at, i, l, k);
    if is_leveled(form) {
        let byte = |sig| form.bytes(sig).and_then(|b| b.first().copied()).unwrap_or(0);
        let global = form.link(b"LVLG").and_then(|g| s.global_value(g));
        let entries = rows.map(|i| (get(i, 0) as u16, GlobalId(get(i, item) as u32), get(i, item + 1) as u16)).collect();
        let top = Leveled { chance: global.map_or(byte(b"LVLD"), |c| c.clamp(0.0, 100.0) as u8), flags: byte(b"LVLF"), entries, spread: by[usize::from(form.sig.0 == *b"LVLN")] };
        return roll(&top, level, count, &list, dice).into_iter().map(|(g, n)| (g, n, 1.0)).collect();
    }
    let mut out: Vec<Found> = Vec::new();
    for i in rows {
        let health = extra(form, &at, i).condition;
        let (g, n) = (GlobalId(get(i, item) as u32), get(i, item + 1).unsigned_abs());
        let got = match list(g) {
            Some(x) => roll(&x, level, n.min(u64::from(u16::MAX)) as u16, &list, dice),
            None => vec![(g, n as i32)],
        };
        for (g, n) in got.into_iter().filter(|x| x.0.0 != 0 && x.1 != 0) {
            put_found(&mut out, g, n, health);
        }
    }
    out
}

/// Dice for one preview: xorshift from the clock.
pub fn dice() -> impl FnMut(u32) -> u32 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let mut x = now.map_or(1, |d| d.as_nanos() as u64) | 1;
    move |n| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        ((x >> 32) as u32) % n.max(1)
    }
}

/// The button Preview Calculated Result and the window it opens.
pub fn preview(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if layout::button(ui, tl("Preview Calculated Result")).clicked() {
        let by = s.level_spreads();
        view.result = Some(result(s, form, view, view.preview_level.unwrap_or(1), view.preview_count.unwrap_or(1), by, &mut dice()));
    }
    results(ui, s, form, view, None);
}

/// Analyze Loot of an encounter zone and the window with what is found.
pub fn loot(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let level = view.preview_level.unwrap_or(1);
    if layout::button(ui, tl("Analyze Loot")).clicked() {
        match s.zone_loot(form.form, level, &mut dice()) {
            Ok(v) => view.result = Some(v),
            Err(e) => view.fail(e.to_string()),
        }
    }
    results(ui, s, form, view, Some(level));
}

/// The file of the CK's button Export of that window.
fn export(s: &Session, zone: GlobalId, level: u16, got: &[Found]) -> std::io::Result<std::path::PathBuf> {
    let dir = s.game.join("EncounterZoneExport");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("EZLoot{}Level{level:2}.txt", s.editor_id(zone)));
    std::fs::write(&path, loot_text(s, got))?;
    Ok(path)
}

fn loot_text(s: &Session, got: &[Found]) -> String {
    let mut t = String::from("Count,Editor ID,Form ID,Health,Value,Total Value\n");
    for (g, n, x) in got {
        let v = s.item_value(*g);
        let health = if wears(s, *g) { format!("{:.2}", x * 100.0) } else { "--".into() };
        t.push_str(&format!("{n},{},{:08X},{health},{v},{}\n", s.editor_id(*g), g.0, v.wrapping_mul(*n)));
    }
    t
}

/// The window with the items; that of a zone has the level it was counted for, the sum and Export.
fn results(ui: &mut Ui, s: &mut Session, form: &Form, view: &mut FormView, zone: Option<u16>) {
    let Some(got) = &view.result else { return };
    let id = egui::Id::new(("calculated result", form.form));
    let mut wrote = None;
    let title = match zone {
        Some(level) => format!("{} {} ({} {level})", tl("Loot list"), s.editor_id(form.form), tl("Level")),
        None => tl("Calculated Result").to_string(),
    };
    let mut open = !crate::dock::escape(ui.ctx(), id);
    let mut look = None;
    crate::dock::window(ui.ctx(), title)
        .id(id)
        .default_pos(crate::dock::middle(ui.ctx()))
        .default_size([440.0, 260.0])
        .open(&mut open)
        .show(ui.ctx(), |ui| {
            let cols = [col("Count", 0.15), col("Object ID", 0.41), col("Owner", 0.14), col("Health", 0.14), col("Value", 0.14)];
            if let Some(level) = zone {
                ui.horizontal(|ui| {
                    let sum: i64 = got.iter().map(|(g, n, _)| i64::from(s.item_value(*g).wrapping_mul(*n))).sum();
                    ui.label(format!("{}: {sum}", tl("Total Value")));
                    if ui.button(tl("Export")).clicked() {
                        wrote = Some(export(s, form.form, level, got));
                    }
                });
            }
            let size = ui.available_size().max(vec2(300.0, 120.0));
            let out = list_box::show(ui, id.with("rows"), size, &cols, got.len(), usize::MAX, Can { open: true, ..Can::default() }, &mut |i, c| {
                let (g, n, x) = got[i];
                match c {
                    0 => n.to_string().into(),
                    1 => Cell { text: s.editor_id(g), icon: s.sig_of(g), color: None },
                    3 if wears(s, g) => format!("{:.2} %", x * 100.0).into(),
                    4 => s.item_value(g).wrapping_mul(n).to_string().into(),
                    _ => Cell::default(),
                }
            });
            look = out.open.map(|i| got[i].0);
        });
    match wrote {
        Some(Ok(p)) => view.parts.out.status = Some(format!("{}: {}", tl("Written"), p.display())),
        Some(Err(e)) => view.parts.out.error = Some(e.to_string()),
        None => {}
    }
    if look.is_some() {
        view.open = look;
    }
    if !open {
        view.result = None;
    }
}

/// Outfit Objects of an actor: what the Default Outfit is made of.
pub fn outfit(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let v = form.link(b"DOFT").map_or(Vec::new(), |g| s.outfit_items(g));
    let row = view.rows.get("outfit").copied().unwrap_or(usize::MAX);
    let cols = [Col { title: "EditorID", share: 1.0, center: false }];
    let size = ui.available_size();
    let id = ui.id().with("outfit");
    let out = list_box::show(ui, id, size, &cols, v.len(), row, Can { open: true, ..Can::default() }, &mut |i, _| Cell {
        text: s.editor_id(v[i]),
        icon: s.sig_of(v[i]),
        color: None,
    });
    view.rows.insert("outfit", out.row);
    if let Some(i) = out.open {
        view.open = Some(v[i]);
    }
}

#[cfg(test)]
mod tests {
    /// The file of Analyze Loot: only armor and weapons have a health.
    #[test]
    fn file_of_the_loot() {
        use crate::made_game::{game, rec};
        let data = |value: u32| [value.to_le_bytes(), 1f32.to_le_bytes()].concat();
        let s = game("loot-file", vec![rec(b"ARMO", 0x800, "Hat", vec![(b"DATA", data(20))]), rec(b"MISC", 0x801, "Cup", vec![(b"DATA", data(3))])]);
        let text = loot_text(&s, &[(GlobalId(0x800), 2, 1.0), (GlobalId(0x800), 1, 0.5), (GlobalId(0x801), 5, 1.0)]);
        let rows: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(rows, ["2,Hat,00000800,100.00,20,40", "1,Hat,00000800,50.00,20,20", "5,Cup,00000801,--,3,15"]);
    }

    use openck_session::{Active, OpenOptions};

    use super::*;

    /// On the game's data: the owner is written and taken away without a trace, a new item is a copy, the preview draws.
    #[test]
    fn items_of_the_game() {
        let Some(game) = std::env::var_os("OPENCK_SKYRIM_DIR") else { return };
        let o = OpenOptions { game: game.into(), plugins: vec!["Skyrim.esm".into()], active: Active::New("T.esp".into()) };
        let mut s = Session::open(&o).unwrap();
        let mut view = FormView::default();

        // Cupboard01: four times a leveled list.
        let mut form = s.open_form(GlobalId(0x24CA4)).unwrap();
        let before = form.bytes(b"CNTO");
        let (l, at, _) = list_of(&form, &FormView::default()).unwrap();
        assert_eq!((form.value.element_count(&at), number(&form, &at, 0, l, 1)), (1, 4));
        assert_eq!((value_text(&s, &form, &at, 0), health_text(&s, &form, &at, 0)), ("-4".into(), String::new()));

        let none = extra(&form, &at, 0);
        assert_eq!((none.owner, none.condition), (0, 1.0));
        // Adara, and a condition of a half.
        set_extra(&s, &mut form, &mut view, &at, 0, Extra { owner: 0x13385, data: 0, condition: 0.5 });
        assert_eq!(owner_text(&s, &form, &at, 0), "NPC: Adara");
        assert_eq!(extra(&form, &at, 0).condition, 0.5);
        set_extra(&s, &mut form, &mut view, &at, 0, Extra { owner: 0x28713, data: 0, condition: 1.0 });
        assert!(owner_text(&s, &form, &at, 0).starts_with("Faction: CrimeFactionOrcs, Rank: "));
        // Applied and opened again it is the same.
        assert!(s.apply(&form).unwrap());
        let again = s.open_form(form.form).unwrap();
        assert_eq!(extra(&again, &at, 0).owner, 0x28713);
        s.undo().unwrap();
        assert!(form.is_changed());
        set_extra(&s, &mut form, &mut view, &at, 0, none);
        assert!(!form.is_changed());
        assert_eq!(form.bytes(b"CNTO"), before);

        layout::make(&mut s, &mut form, &mut view, l, &at, 0, Some(0));
        assert_eq!(form.value.element_count(&at), 2);
        assert_eq!([0, 1].map(|k| number(&form, &at, 1, l, k)), [0, 1].map(|k| number(&form, &at, 0, l, k)));

        // The Stormcloak set: Use All gives every row, the list of helmets one of its own.
        let form = s.open_form(GlobalId(0xABF47)).unwrap();
        let got = result(&s, &form, &FormView::default(), 1, 1, [0; 2], &mut |_| 0);
        assert_eq!(got.len(), 4, "{got:?}");
        assert!(got.iter().all(|g| g.1 == 1 && s.leveled(g.0, [0; 2]).is_none()));

        // The race of Adara carries 200, as the CK's window says.
        let form = s.open_form(GlobalId(0x13385)).unwrap();
        assert_eq!(form.link(b"RNAM").and_then(|r| s.carry_weight(r)), Some(200.0));
    }
}
