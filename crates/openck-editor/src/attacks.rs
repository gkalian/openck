//! Attack Data of an actor (docs/ck/form-windows.md#вкладки-актёра): the attacks of the race with the actor's own ones in
//! their places. The controls work on a copy of the actor that has them all; what is changed in an own attack goes back
//! into the record.

use eframe::egui::{self, Ui, vec2};
use openck_plugins::GlobalId;
use openck_session::{Form, Session, race_and_sex};

use crate::actor::ATTACKS;
use crate::forms::FormView;
use crate::layout::{self, Show, W};
use crate::list_box::{self, Can, Col};

const RACE: &[u8; 4] = b"ATKR";
/// The flags in ATKD and the one of an attack that is the actor's own.
const FLAGS: std::ops::Range<usize> = 12..16;
const OVERRIDE: u32 = 1 << 31;

/// ATKD and ATKE of an attack.
type Attack = [Vec<u8>; 2];
/// What the copy is made of: the form, the race and the own attacks.
type Key = (GlobalId, Option<GlobalId>, Vec<Attack>);

pub struct Merged {
    key: Key,
    form: Form,
    /// The number of the own attack by the row.
    own: Vec<Option<usize>>,
}

#[cfg(test)]
impl Merged {
    pub fn form(&self) -> &Form {
        &self.form
    }
}

fn attacks_of(form: &Form) -> Vec<Attack> {
    let Some(at) = form.list(ATTACKS.name) else { return Vec::new() };
    let part = |i: usize, k: u16| form.bytes_at(&[&layout::element(form, &at, i)[..], &[k]].concat()).unwrap_or_default();
    (0..form.value.element_count(&at)).map(|i| [part(i, 0), part(i, 1)]).collect()
}

fn add(form: &mut Form, a: &Attack) -> openck_session::Result<()> {
    let p = form.list_add(ATTACKS.name)?;
    form.set_bytes_at(&[&p[..], &[0]].concat(), &a[0])?;
    form.set_bytes_at(&[&p[..], &[1]].concat(), &a[1])
}

/// Events differ in letter case only by mistake: the CK keeps its strings without it.
fn same(a: &Attack, b: &Attack) -> bool {
    a[1].eq_ignore_ascii_case(&b[1])
}

/// The attacks of the race in its order, an own one in the place of the race's; those the race does not have are last.
fn merge(own: &[Attack], race: &[Attack]) -> Vec<(Attack, Option<usize>)> {
    let mut out: Vec<(Attack, Option<usize>)> = race
        .iter()
        .map(|r| match own.iter().position(|o| same(o, r)) {
            Some(i) => (own[i].clone(), Some(i)),
            None => (r.clone(), None),
        })
        .collect();
    out.extend(own.iter().enumerate().filter(|(_, o)| !race.iter().any(|r| same(o, r))).map(|(i, o)| (o.clone(), Some(i))));
    out
}

/// The copy, taken out of the view while it is in use.
fn take(s: &Session, form: &Form, view: &mut FormView) -> Option<Merged> {
    let race = form.link(RACE).filter(|g| g.0 != 0).or_else(|| race_and_sex(form).0);
    let key = (form.form, race, attacks_of(form));
    if let Some(m) = view.attacks.take().filter(|m| m.key == key) {
        return Some(m);
    }
    let theirs = race.and_then(|g| s.open_form(g).ok()).map_or_else(Vec::new, |f| attacks_of(&f));
    let rows = merge(&key.2, &theirs);
    let mut all = form.clone();
    for i in (0..key.2.len()).rev() {
        all.list_remove(ATTACKS.name, i).ok()?;
    }
    for (a, _) in &rows {
        add(&mut all, a).ok()?;
    }
    all.set_link(RACE, race).ok()?;
    Some(Merged { key, form: all, own: rows.into_iter().map(|r| r.1).collect() })
}

/// A control of the chosen attack, or the race the attacks are from.
pub fn field(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, w: &'static W) {
    let Some(mut m) = take(s, form, view) else { return };
    let row = view.row_of(ATTACKS.name);
    let own = m.own.get(row).copied().flatten();
    let of_race = matches!(w, W::V(..));
    if own.is_none() && !of_race {
        ui.disable();
    }
    layout::widget(ui, s, &mut m.form, view, w);
    if of_race {
        let to = m.form.link(RACE);
        if to != m.key.1 {
            view.note(form.set_link(RACE, to));
        }
    } else if let Some(i) = own
        && let Some(now) = attacks_of(&m.form).into_iter().nth(row).filter(|a| *a != m.key.2[i])
        && let Some(at) = form.list(ATTACKS.name)
    {
        let el = layout::element(form, &at, i);
        for (k, b) in (0u16..).zip(&now) {
            view.note(form.set_bytes_at(&[&el[..], &[k]].concat(), b));
        }
    }
    view.attacks = Some(m);
}

pub fn table(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(m) = take(s, form, view) else { return };
    let Some(at) = m.form.list(ATTACKS.name) else { return };
    let whole: f32 = ATTACKS.table.iter().map(|c| c.0.share).sum();
    let cols: Vec<Col> = ATTACKS.table.iter().map(|c| Col { share: c.0.share / whole, ..c.0 }).collect();
    let (id, size) = (ui.id().with("attacks"), ui.available_size());
    let can = Can { sort: ATTACKS.sort, ..Can::default() };
    let row = view.row_in(ATTACKS.name, m.own.len());
    let out = egui::ScrollArea::horizontal().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
        let height = ui.available_height() - ui.spacing().scroll.bar_width - 2.0;
        list_box::show(ui, id, vec2(size.x * whole.max(1.0), height), &cols, m.own.len(), row, can, &mut |i, c| match ATTACKS.table[c].1 {
            Show::Field(k) | Show::Form(k) => layout::text_in(s, &m.form, view, &at, i, ATTACKS.cols[k]).into(),
            Show::With(f) => f(s, &m.form, &at, i).into(),
        })
    });
    view.rows.insert(ATTACKS.name, out.inner.row);
    view.attacks = Some(m);
}

/// Override Data: an attack of the race becomes the actor's own, an own one is the race's again.
pub fn own(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let Some(m) = take(s, form, view) else { return };
    let row = view.row_of(ATTACKS.name);
    let chosen = m.own.get(row).copied();
    let mut on = chosen.flatten().is_some();
    ui.add_enabled_ui(chosen.is_some(), |ui| {
        if layout::tick(ui, &mut on, "Override Data") {
            let done = set_own(form, &m, row, on);
            view.note(done);
        }
    });
    view.attacks = Some(m);
}

fn set_own(form: &mut Form, m: &Merged, row: usize, on: bool) -> openck_session::Result<()> {
    // As the CK does, the race is written down with the first attack.
    if form.link(RACE).is_none_or(|g| g.0 == 0) {
        form.set_link(RACE, m.key.1)?;
    }
    match m.own[row] {
        Some(i) if !on => form.list_remove(ATTACKS.name, i),
        None if on => {
            let Some(mut a) = attacks_of(&m.form).into_iter().nth(row) else { return Ok(()) };
            if let Some(f) = a[0].get_mut(FLAGS) {
                let flags = u32::from_le_bytes([f[0], f[1], f[2], f[3]]) | OVERRIDE;
                f.copy_from_slice(&flags.to_le_bytes());
            }
            add(form, &a)
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_attacks_stand_in_place_of_the_race() {
        let a = |n: &str, x: u8| [vec![x], n.as_bytes().to_vec()];
        let race = [a("one", 1), a("Two", 2)];
        let rows = merge(&[a("two", 9), a("gone", 8)], &race);
        assert_eq!(rows, [(a("one", 1), None), (a("two", 9), Some(0)), (a("gone", 8), Some(1))]);
    }

    /// Override Data at `attackStart` of Athis, then a damage of 3, then back: the bytes of ATKR, ATKD and ATKE are those
    /// the CK has saved (2027-01-01).
    #[test]
    fn as_the_ck_saves_it() {
        let Some(game) = openck_testdata::data_dir().and_then(|d| Some(d.parent()?.to_path_buf())) else { return };
        let active = openck_session::Active::New("T.esp".into());
        let s = Session::open(&openck_session::OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active }).unwrap();
        let mut form = s.open_form(GlobalId(0x1_A6D5)).unwrap();
        let mut view = FormView::default();
        let m = take(&s, &form, &mut view).unwrap();
        assert!(attacks_of(&form).is_empty() && m.own.len() > 20 && m.own.iter().all(Option::is_none));
        let all = attacks_of(&m.form);
        let row = all.iter().position(|a| a[1] == b"attackStart\0").unwrap();
        set_own(&mut form, &m, row, true).unwrap();
        assert_eq!(form.link(RACE), Some(GlobalId(0x1_3742)));
        let m = take(&s, &form, &mut view).unwrap();
        assert_eq!((m.own[row], m.own.len()), (Some(0), all.len()));
        let mut data = attacks_of(&form).remove(0)[0].clone();
        data[..4].copy_from_slice(&3f32.to_le_bytes());
        let ck = [0x40400000u32, 0x3F80_0000, 0, OVERRIDE, 0, 0x420C_0000, 0, 0, 0, 0, 0x3F80_0000];
        assert_eq!(data, ck.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
        set_own(&mut form, &m, row, false).unwrap();
        assert!(attacks_of(&form).is_empty() && form.link(RACE).is_some());
    }

    /// The lists of twelve actors are those the CK shows (2027-01-02), with the same plugins loaded.
    #[test]
    fn lists_as_in_the_ck() {
        const PLUGIN: &str = "OpenCK_ExtE.esp";
        let (Some(data), Some(dir)) = (openck_testdata::data_dir(), std::env::var_os("OPENCK_CK_SAMPLES")) else { return };
        let Ok(ck) = std::fs::read_to_string(std::path::Path::new(&dir).join("2027-01-01-attacks/lists.txt")) else { return };
        if !data.join(PLUGIN).exists() {
            return;
        }
        let game = data.parent().unwrap().to_path_buf();
        let active = openck_session::Active::Existing(PLUGIN.into());
        let mut s = Session::open(&openck_session::OpenOptions { game, plugins: vec![PLUGIN.into()], active }).unwrap();
        let npcs = s.forms_of(openck_esp::Sig(*b"NPC_"));
        let mut ours = std::collections::BTreeSet::new();
        for name in ck.lines().filter_map(|l| l.split('|').next()).collect::<std::collections::BTreeSet<_>>() {
            let g = npcs.iter().copied().find(|g| s.editor_id(*g) == name).unwrap();
            let (form, mut view) = (s.open_form(g).unwrap(), FormView::default());
            let m = take(&s, &form, &mut view).unwrap();
            let at = m.form.list(ATTACKS.name).unwrap();
            for i in 0..m.own.len() {
                let cells = ATTACKS.table.iter().map(|c| match c.1 {
                    Show::Field(k) | Show::Form(k) => layout::text_in(&s, &m.form, &view, &at, i, ATTACKS.cols[k]),
                    Show::With(f) => f(&s, &m.form, &at, i),
                });
                ours.insert(std::iter::once(name.to_string()).chain(cells).collect::<Vec<_>>().join("|"));
            }
        }
        let missing: Vec<_> = ck.lines().filter(|l| !ours.contains(*l)).collect();
        assert!(missing.is_empty(), "{missing:#?}");
        // One row was spoilt in the CK by the script that took the lists.
        assert_eq!(ours.len(), ck.lines().count() + 1);
    }
}
