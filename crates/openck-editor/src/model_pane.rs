//! The model right in the window of a form and next to the pointer in the Object Window
//! (docs/ck/form-windows.md#модель-прямо-в-форме). The CK has neither.

use eframe::egui::{self, Align, Color32, RichText, Ui};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, ModelRef, Session};

use crate::forms::{self, FormView};
use crate::i18n::tl;
use crate::layout;
use crate::portrait::{Figure, Key};
use crate::preview::{Picture, Screen, image};
use crate::render::{ModelState, Renderer};

/// The width of the pane in a window of a form.
pub const WIDTH: f32 = 270.0;
/// The side of the picture at the pointer, and how long the pointer rests on a row before it.
const SIDE: f32 = 220.0;
const REST: f64 = 0.35;
const RED: Color32 = Color32::from_rgb(200, 60, 40);

type S4 = &'static [u8; 4];

/// Something the pane can show.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A path of the form and its alternate textures, with what is not applied yet.
    Own(S4, [u8; 4]),
    /// The addons of an armor on a body; `true`: of a woman.
    Worn(bool),
    /// The model of another form.
    Of(GlobalId),
    /// An actor as a whole.
    Actor(GlobalId),
    /// An outfit on somebody it is for; `true`: on a woman.
    Dressed(GlobalId, bool),
    /// A texture.
    Texture(S4),
    /// The texture set as the skin of an addon; `true`: of a woman.
    Skin(GlobalId, bool),
}

/// The addons with the texture set for their skin, among the lists of a window: the name is `f` for a woman's.
const SKINS: &str = "Addons of the skin";

/// The lists [`sources`] needs: they are read once.
pub fn prepare(s: &mut Session, form: &Form, view: &mut FormView) {
    if form.sig.0 == *b"TXST" && !view.lists.contains_key(SKINS) {
        let all = [false, true].into_iter().filter_map(|f| Some((s.addon_with_skin(form.form, f)?, if f { "f" } else { "m" }.to_string())));
        let all = all.collect();
        view.lists.insert(SKINS, all);
    }
}

/// The models of a magic effect.
fn visuals(s: &Session, effect: &Form) -> Vec<(&'static str, Source)> {
    let all = ["Casting Art", "Hit Effect Art", "Enchant Art", "Projectile", "Explosion"];
    let of = |name| layout::linked(effect, b"DATA", name).filter(|g| s.model_of(*g).is_some());
    all.into_iter().filter_map(|n| Some((n, Source::Of(of(n)?)))).collect()
}

/// Whether the forms of the type can have a pane. Actors, races and furniture have a picture at a place of the CK's.
pub fn has(sig: Sig) -> bool {
    match &sig.0 {
        b"NPC_" | b"RACE" | b"FURN" => false,
        b"COBJ" | b"LVLI" | b"LVLN" | b"LSCR" | b"MGEF" | b"TXST" | b"EYES" | b"OTFT" | b"ENCH" | b"SPEL" => true,
        _ => !forms::models(sig).is_empty(),
    }
}

/// What there is to show, with the names: only paths and links that are filled.
pub fn sources(s: &Session, form: &Form, view: &FormView) -> Vec<(&'static str, Source)> {
    let mut out: Vec<(&'static str, Source)> = Vec::new();
    for (path, info, label) in forms::models(form.sig) {
        if form.path(path).is_some_and(|p| form.value.get_path(&p).is_some() && !s.form_text(form, &p).is_empty()) {
            out.push((label, Source::Own(path, [info[0], info[1], info[2], b'S'])));
        }
    }
    let of = |g: Option<GlobalId>| g.filter(|g| s.model_of(*g).is_some()).map(Source::Of);
    match &form.sig.0 {
        b"ARMO" => {
            // On a body first: that is what an armor is made for.
            let worn = [("Worn: male", false), ("Worn: female", true)];
            let worn = worn.into_iter().filter(|(_, f)| !s.worn(form, *f).is_empty()).map(|(n, f)| (n, Source::Worn(f)));
            out.splice(0..0, worn);
        }
        b"OTFT" => out.extend([("Dressed: male", false), ("Dressed: female", true)].map(|(n, f)| (n, Source::Dressed(form.form, f)))),
        b"COBJ" => out.extend(of(form.link(b"CNAM")).map(|x| ("Created Object", x))),
        b"LSCR" => out.extend(of(form.link(b"NNAM")).map(|x| ("Static", x))),
        b"LVLI" | b"LVLN" => {
            let g = form.list("Leveled List Entries").and_then(|at| {
                // The pane is ours: until a row is chosen it shows the first one.
                let row = Some(view.row_of("Leveled List Entries")).filter(|i| *i != crate::forms::NONE).unwrap_or(0);
                let name = if form.sig.0 == *b"LVLI" { "Item" } else { "NPC" };
                (row < form.value.element_count(&at)).then(|| layout::number(form, &at, row, (0, name, "")))?
            });
            let g = g.filter(|g| *g != 0).map(|g| GlobalId(g as u32));
            let actor = g.filter(|g| s.sig_of(*g) == Some(Sig(*b"NPC_"))).map(Source::Actor);
            out.extend(actor.or_else(|| of(g)).map(|x| ("Chosen entry", x)));
        }
        b"MGEF" => out.extend(visuals(s, form)),
        // Of the chosen effect; until a row is chosen, of the first one.
        b"ENCH" | b"SPEL" | b"SCRL" => {
            let row = Some(view.row_of("Effects")).filter(|i| *i != crate::forms::NONE).unwrap_or(0);
            let g = form.list("Effects").filter(|at| row < form.value.element_count(at)).and_then(|at| layout::number(form, &at, row, (0, "", "")));
            let effect = g.filter(|g| *g != 0).and_then(|g| s.open_form(GlobalId(g as u32)).ok()).filter(|f| f.sig.0 == *b"MGEF");
            out.extend(effect.map(|f| visuals(s, &f)).unwrap_or_default());
        }
        b"TXST" => {
            for (g, who) in view.lists.get(SKINS).into_iter().flatten() {
                let female = who == "f";
                out.push((if female { "On a body: female" } else { "On a body: male" }, Source::Skin(*g, female)));
            }
            let all: [(&str, S4); 8] = [
                ("Diffuse", b"TX00"), ("Normal/Gloss", b"TX01"), ("Environment Mask/Subsurface Tint", b"TX02"), ("Glow/Detail Map", b"TX03"),
                ("Height", b"TX04"), ("Environment", b"TX05"), ("Multilayer", b"TX06"), ("Backlight Mask/Specular", b"TX07"),
            ];
            out.extend(all.into_iter().filter(|(_, k)| form.path(k).is_some_and(|p| form.value.get_path(&p).is_some())).map(|(n, k)| (n, Source::Texture(k))));
        }
        b"EYES" => out.push(("Texture", Source::Texture(b"ICON"))),
        _ => {}
    }
    out
}

/// A picture of models that lives with a window.
#[derive(Default)]
pub struct ModelPane {
    /// The name of the chosen source: rows and paths come and go, it stays.
    chosen: Option<&'static str>,
    source: Option<Source>,
    models: Vec<ModelRef>,
    figure: Figure,
    picture: Option<Picture>,
    pub screen: Option<Screen>,
    want: Option<[u32; 2]>,
    errors: Vec<String>,
}

impl ModelPane {
    /// The pane in the space of `ui`. The picture is drawn by [`ModelPane::draw`] later in the frame.
    pub fn show(&mut self, ui: &mut Ui, s: &Session, form: &Form, view: &mut FormView) {
        let all = sources(s, form, view);
        let at = all.iter().position(|x| Some(x.0) == self.chosen).unwrap_or(0);
        let Some((name, source)) = all.get(at).cloned() else {
            self.source = None;
            self.models.clear();
            ui.centered_and_justified(|ui| ui.label(RichText::new(tl("The form has no model")).weak()));
            return;
        };
        if all.len() > 1 {
            egui::ComboBox::from_id_salt("model").selected_text(tl(name)).width(ui.available_width() - 8.0).show_ui(ui, |ui| {
                for (n, _) in &all {
                    if ui.selectable_label(*n == name, tl(n)).clicked() {
                        self.chosen = Some(*n);
                    }
                }
            });
        } else {
            ui.label(tl(name));
        }
        let size = egui::vec2(ui.available_width(), (ui.available_height() - 34.0).max(60.0));
        if let Source::Texture(sig) = source {
            self.source = Some(source);
            self.models.clear();
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            if let Some(p) = form.path(sig) {
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                layout::picture(&mut ui, s, form, view, sig, &p);
            }
            return;
        }
        if self.source.as_ref() != Some(&source) {
            self.picture.get_or_insert_with(Picture::aside).refocus = true;
        }
        match &source {
            Source::Own(path, alternates) => self.models = s.form_model(form, path, alternates).into_iter().collect(),
            Source::Worn(female) => self.models = s.worn(form, *female),
            Source::Of(g) => self.models = s.model_of(*g).into_iter().collect(),
            Source::Skin(g, female) => self.models = s.skin_on(form, *g, *female).into_iter().collect(),
            // It is put together when it is drawn.
            Source::Actor(_) | Source::Dressed(..) | Source::Texture(_) => {}
        }
        self.source = Some(source);
        self.place(ui, size);
        let text = self.errors.first().cloned().unwrap_or_else(|| self.models.first().map(|m| m.path.clone()).unwrap_or_default());
        let ink = if self.errors.is_empty() { ui.visuals().weak_text_color() } else { RED };
        ui.add(egui::Label::new(RichText::new(&text).color(ink).size(10.0)).truncate()).on_hover_text(self.errors.join("\n"));
    }

    fn place(&mut self, ui: &mut Ui, size: egui::Vec2) {
        let rect = self.picture.get_or_insert_with(Picture::aside).input(ui, size);
        let px = (rect.size() * ui.ctx().pixels_per_point()).round();
        self.want = Some([px.x as u32, px.y as u32]);
        if let Some((_, id)) = &self.screen {
            image(ui, *id, rect);
        }
    }

    pub fn wanted(&self) -> bool {
        self.want.is_some()
    }

    /// `form` is the form of the window: its edits are seen before they are applied.
    pub fn draw(&mut self, s: &mut Session, r: &mut Renderer, form: Option<&Form>, generation: u64) {
        let (Some(size), Some(mut screen)) = (self.want.take(), self.screen.take()) else { return };
        self.errors.clear();
        let mut tall = 1.0;
        if let Some((g, female)) = match self.source {
            Some(Source::Actor(g)) => Some((g, None)),
            Some(Source::Dressed(g, female)) => Some((g, Some(female))),
            _ => None,
        } {
            let form = form.filter(|f| f.form == g);
            let key = Key { form: g, female: female == Some(true), generation, seen: form.map(Form::seen).unwrap_or_default() };
            self.figure.make(r, key, 0, |tag| {
                let look = |s: &mut Session| match female {
                    Some(f) => s.outfit_look(g, f, tag),
                    None => s.actor_look(g, tag),
                };
                match form {
                    Some(f) => s.with_draft(f, look),
                    None => look(s),
                }
            });
            self.models = self.figure.body().to_vec();
            self.errors.extend(self.figure.trouble().map(String::from));
            tall = self.figure.tall();
        }
        for m in &self.models {
            let id = r.model(m);
            if let ModelState::Failed(e) = r.state(id) {
                self.errors.push(format!("{}: {e}", m.path));
            }
            self.errors.extend(r.failed_textures(id).iter().map(|(p, e)| format!("{p}: {e}")));
        }
        let picture = self.picture.get_or_insert_with(Picture::aside);
        picture.tall = tall;
        if let Err(e) = picture.draw(r, &mut screen, size, &self.models) {
            self.errors.push(e);
        }
        self.screen = Some(screen);
    }
}

/// The model next to the pointer that rests on a row of the Object Window.
#[derive(Default)]
pub struct Hover {
    row: Option<(GlobalId, f64)>,
    pub pane: ModelPane,
    /// `--tool hover:FORMID`: shown without a pointer.
    pub fixed: Option<GlobalId>,
}

impl Hover {
    /// `row` is the row under the pointer in this frame.
    pub fn show(&mut self, ctx: &egui::Context, s: &Session, row: Option<GlobalId>) {
        let now = ctx.input(|i| i.time);
        let still = !ctx.input(|i| i.pointer.any_down()) && !ctx.is_context_menu_open();
        let row = row.filter(|_| still);
        if self.row.map(|x| x.0) != row {
            self.row = row.map(|g| (g, now));
        }
        let rested = self.row.filter(|x| now - x.1 >= REST).map(|x| x.0);
        if let (Some((_, from)), None) = (self.row, rested) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((REST - (now - from)).max(0.01)));
        }
        let Some(g) = self.fixed.or(rested) else { return };
        let source = match s.sig_of(g).map(|s| s.0) {
            Some(s) if s == *b"NPC_" => Source::Actor(g),
            Some(s) if s == *b"OTFT" => Source::Dressed(g, false),
            _ => Source::Of(g),
        };
        if let Source::Of(g) = source {
            let Some(m) = s.model_of(g) else { return };
            self.pane.models = vec![m];
        }
        if self.pane.source.as_ref() != Some(&source) {
            self.pane.picture = Some(Picture::aside());
            self.pane.source = Some(source);
        }
        let screen = ctx.screen_rect();
        let at = ctx.pointer_latest_pos().unwrap_or(screen.center()) + egui::vec2(18.0, 12.0);
        // To the left of the pointer and higher where there is no room.
        let (w, h) = (SIDE + 10.0, SIDE + 10.0);
        let x = if at.x + w > screen.right() { (at.x - w - 30.0).max(0.0) } else { at.x };
        let y = at.y.min(screen.bottom() - h).max(0.0);
        egui::Area::new(egui::Id::new("model at the pointer")).order(egui::Order::Tooltip).fixed_pos(egui::pos2(x, y)).interactable(false).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(2).show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down(Align::Min), |ui| self.pane.place(ui, egui::vec2(SIDE, SIDE)));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use openck_session::{Active, OpenOptions};

    use super::*;

    /// A texture set on the body it is a skin of, and what an enchantment and a spell look like.
    #[test]
    fn skins_and_effects() {
        use crate::made_game::{folder, game, rec};
        let id = |x: u32| x.to_le_bytes().to_vec();
        let model = |sig: &'static [u8; 4], name: &str| (sig, [name.as_bytes(), &[0]].concat());
        // DATA of an effect with the hit art.
        let mut data = vec![0u8; 152];
        data[0x60..0x64].copy_from_slice(&id(0x805));
        let effect = |g: u32| vec![(b"EFID", id(g)), (b"EFIT", vec![0; 12])];
        let records = vec![
            rec(b"TXST", 0x801, "Skin", vec![model(b"TX00", "new.dds")]),
            rec(b"TXST", 0x802, "Wall", vec![model(b"TX00", "wall.dds")]),
            rec(b"ARMA", 0x803, "Torso", vec![model(b"MOD2", "man.nif"), model(b"MOD3", "woman.nif"), (b"NAM1", id(0x801))]),
            rec(b"MGEF", 0x804, "Fire", vec![(b"DATA", data)]),
            rec(b"ARTO", 0x805, "Flame", vec![model(b"MODL", "flame.nif")]),
            rec(b"ENCH", 0x806, "Burns", effect(0x804)),
            rec(b"SPEL", 0x807, "Nothing", effect(0)),
        ];
        let mut s = game("skins", records);
        let mut found = |g: u32| {
            let f = s.open_form(GlobalId(g)).unwrap();
            let mut view = FormView::default();
            prepare(&mut s, &f, &mut view);
            sources(&s, &f, &view)
        };
        assert_eq!(found(0x801)[0], ("On a body: female", Source::Skin(GlobalId(0x803), true)));
        assert_eq!((found(0x801).len(), found(0x802)), (2, vec![("Diffuse", Source::Texture(b"TX00"))]));
        assert_eq!((found(0x806), found(0x807)), (vec![("Hit Effect Art", Source::Of(GlobalId(0x805)))], vec![]));
        // What is not applied yet is on the body at once.
        let mut f = s.open_form(GlobalId(0x801)).unwrap();
        let p = f.path(b"TX00").unwrap();
        f.set_text(&p, b"edited.dds".to_vec()).unwrap();
        let m = s.skin_on(&f, GlobalId(0x803), true).unwrap();
        assert_eq!((&m.path[..], &m.body.unwrap().skin[0][..]), ("meshes/woman.nif", "textures/edited.dds"));
        std::fs::remove_dir_all(folder("skins")).ok();
    }

    /// On the game's data: what the pane finds for a form of each kind, and that an edited path is seen at once.
    #[test]
    fn sources_of_forms() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-editor-test.esp".into()),
        })
        .unwrap();
        let mut view = FormView::default();
        for (sig, least) in [(b"WEAP", 2000), (b"ARMO", 1500), (b"STAT", 5000), (b"COBJ", 300), (b"LVLI", 500), (b"LVLN", 100), (b"LSCR", 100), (b"MGEF", 200), (b"TXST", 300), (b"EYES", 8), (b"ENCH", 100), (b"SPEL", 300)] {
            assert!(has(Sig(*sig)));
            let all = s.forms_of(Sig(*sig));
            view.lists.clear();
            let mut n = 0;
            for g in &all {
                let f = s.open_form(*g).unwrap();
                let found = sources(&s, &f, &view);
                for (i, (name, _)) in found.iter().enumerate() {
                    // The choice is kept by the name.
                    assert!(found[..i].iter().all(|x| x.0 != *name), "{}: {name}", s.describe(*g));
                }
                n += usize::from(!found.is_empty());
            }
            eprintln!("{}: {n} из {}", Sig(*sig), all.len());
            assert!(n >= least, "{}: {n}", Sig(*sig));
        }
        let iron = s.form_typed(&[Sig(*b"ARMO")], "ArmorIronCuirass").unwrap();
        let f = s.open_form(iron).unwrap();
        let (man, woman) = (s.worn(&f, false), s.worn(&f, true));
        assert!(man.len() == 1 && woman.len() == 1 && man[0].path != woman[0].path, "{man:?} {woman:?}");
        let sword = s.form_typed(&[Sig(*b"WEAP")], "IronSword").unwrap();
        let mut f = s.open_form(sword).unwrap();
        let p = f.path(b"MODL").unwrap();
        f.set_text(&p, b"a\\b.nif".to_vec()).unwrap();
        assert!(s.form_model(&f, b"MODL", b"MODS").unwrap().path.ends_with("a/b.nif"));
        assert!(!has(Sig(*b"GLOB")) && !has(Sig(*b"NPC_")));
    }
}
