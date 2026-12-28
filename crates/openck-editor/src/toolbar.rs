//! The pictures of the CK: toolbars drawn as its own (flat buttons 16×16 with separators) and the icons of form types.
//!
//! The strips in `assets/ck` are Bethesda's, taken from `CreationKit.exe` 1.7.99 pixel for pixel: they are not under the
//! license of OpenCK (CREDITS.md).

use eframe::egui::{self, Color32, ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use openck_esp::Sig;

use crate::commands::{Bar, Button};
use crate::i18n::tl;

const SIDE: f32 = 16.0;
const GREY: [u8; 3] = [192, 192, 192];
const TEAL: [u8; 3] = [0, 128, 128];

/// Whose pictures.
#[derive(Clone, Copy, Debug)]
pub enum Strip {
    Main,
    Navmesh,
    Heightmap,
    Forms,
}

/// The files in the order of `Strip` and the colour of their background.
const STRIPS: [(&[u8], [u8; 3]); 4] = [
    (include_bytes!("../assets/ck/toolbar.png"), GREY),
    (include_bytes!("../assets/ck/navmesh.png"), GREY),
    (include_bytes!("../assets/ck/heightmap.png"), GREY),
    (include_bytes!("../assets/ck/forms.png"), TEAL),
];

/// The picture of every form type in the strip `Forms`, by its number: the CK keeps it with the type. RFCT and the last
/// ones, from 98 on, are empty in the CK too.
#[rustfmt::skip]
const FORMS: &[(&[u8; 4], usize)] = &[
    (b"ACTI", 0), (b"ARMO", 1), (b"BOOK", 2), (b"CONT", 3), (b"DOOR", 4), (b"INGR", 5), (b"LIGH", 6), (b"MISC", 7),
    (b"STAT", 8), (b"GRAS", 9), (b"TREE", 10), (b"WEAP", 12), (b"NPC_", 13), (b"LVLN", 14), (b"SPEL", 15),
    (b"ENCH", 16), (b"ALCH", 17), (b"LVLI", 18), (b"KEYM", 19), (b"AMMO", 20), (b"FLOR", 21), (b"FURN", 22),
    (b"SOUN", 23), (b"LTEX", 24), (b"CSTY", 25), (b"LSCR", 26), (b"LVSP", 27), (b"ANIO", 28), (b"WATR", 29),
    (b"IDLM", 30), (b"EFSH", 31), (b"PROJ", 32), (b"TACT", 33), (b"EXPL", 34), (b"TXST", 35), (b"DEBR", 36),
    (b"MICN", 37), (b"FLST", 38), (b"PERK", 39), (b"BPTD", 40), (b"ADDN", 41), (b"MSTT", 42), (b"CAMS", 43),
    (b"IPCT", 44), (b"IPDS", 45), (b"QUST", 46), (b"PACK", 47), (b"VTYP", 48), (b"CLAS", 49), (b"RACE", 50),
    (b"EYES", 51), (b"HDPT", 52), (b"FACT", 53), (b"NOTE", 54), (b"WTHR", 55), (b"CLMT", 56), (b"ARMA", 57),
    (b"GLOB", 58), (b"IMGS", 59), (b"IMAD", 60), (b"ECZN", 61), (b"MESG", 62), (b"COBJ", 63), (b"ASPC", 64),
    (b"RGDL", 65), (b"SCPT", 66), (b"MGEF", 67), (b"MUSC", 68), (b"SCOL", 69), (b"KYWD", 70), (b"LCTN", 71),
    (b"LCRT", 72), (b"FSTP", 73), (b"FSTS", 74), (b"MATT", 75), (b"AACT", 76), (b"MUST", 77), (b"WOOP", 78),
    (b"SHOU", 79), (b"RELA", 80), (b"EQUP", 81), (b"ASTP", 82), (b"OTFT", 83), (b"ARTO", 84), (b"MATO", 85),
    (b"LGTM", 87), (b"SPGD", 88), (b"RFCT", 89), (b"APPA", 90), (b"MOVT", 91), (b"HAZD", 92), (b"SMEN", 93),
    (b"SNDR", 94), (b"DUAL", 95), (b"SNCT", 96), (b"SLGM", 97), (b"SOPM", 98), (b"COLL", 99), (b"SCRL", 100),
    (b"CLFM", 101), (b"REVB", 102), (b"LENS", 103), (b"VOLI", 105),
];

/// The number of a type's picture in the strip `Forms`.
fn form(sig: Sig) -> Option<usize> {
    FORMS.iter().find(|f| *f.0 == sig.0).map(|f| f.1)
}

#[derive(Default)]
pub struct Icons {
    /// Of the theme: `true` is dark.
    textures: Option<(bool, [TextureHandle; 4])>,
}

fn picture(strip: Strip) -> image::RgbImage {
    image::load_from_memory(STRIPS[strip as usize].0).expect("a PNG of our own").into_rgb8()
}

/// The background goes; on a dark theme the black lines of a toolbar become light and the dark colours brighter. The icons
/// of forms have backgrounds of their own and stay as they are.
fn shade([r, g, b]: [u8; 3], back: [u8; 3], dark: bool) -> Color32 {
    let dark = dark && back == GREY;
    match () {
        _ if [r, g, b] == back => Color32::TRANSPARENT,
        _ if dark && r == g && g == b && r < 128 => Color32::from_gray(225 - r / 2),
        _ if dark && r.max(g).max(b) <= 128 => Color32::from_rgb(r / 2 * 3 + 40, g / 2 * 3 + 40, b / 2 * 3 + 40),
        _ => Color32::from_rgb(r, g, b),
    }
}

/// The part of a strip with a picture.
fn uv(t: &TextureHandle, icon: usize) -> Rect {
    let (w, i) = (t.size()[0] as f32 / SIDE, icon as f32);
    Rect::from_min_max(pos2(i / w, 0.0), pos2((i + 1.0) / w, 1.0))
}

/// The icon of a form type and, to the right of it, a form's name; a type without an icon keeps the place.
pub fn with_form_icon(ui: &mut Ui, forms: &TextureHandle, sig: Sig, name: impl FnOnce(&mut Ui)) {
    // The cells of a table go from the top down.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (rect, _) = ui.allocate_exact_size(vec2(SIDE, SIDE), Sense::hover());
        if let Some(i) = form(sig) {
            ui.painter().image(forms.id(), rect, uv(forms, i), Color32::WHITE);
        }
        name(ui);
    });
}

/// Where the strip of form icons is kept for the form windows.
fn strip_id() -> egui::Id {
    egui::Id::new("form icons")
}

/// The icon of a form type in `rect`.
pub fn form_icon(ui: &Ui, rect: Rect, sig: Sig) {
    if let (Some(t), Some(i)) = (ui.data(|d| d.get_temp::<TextureHandle>(strip_id())), form(sig)) {
        ui.painter().image(t.id(), rect, uv(&t, i), Color32::WHITE);
    }
}

impl Icons {
    /// Let [`form_icon`] find the pictures.
    pub fn lend(&mut self, ctx: &egui::Context) {
        let t = self.texture(ctx, Strip::Forms);
        ctx.data_mut(|d| d.insert_temp(strip_id(), t));
    }

    pub fn texture(&mut self, ctx: &egui::Context, strip: Strip) -> TextureHandle {
        let dark = ctx.style().visuals.dark_mode;
        if self.textures.as_ref().is_none_or(|t| t.0 != dark) {
            let made = [Strip::Main, Strip::Navmesh, Strip::Heightmap, Strip::Forms].map(|s| {
                let (p, back) = (picture(s), STRIPS[s as usize].1);
                let image = ColorImage { size: [p.width() as usize, p.height() as usize], pixels: p.pixels().map(|c| shade(c.0, back, dark)).collect() };
                ctx.load_texture("ck", image, TextureOptions::NEAREST)
            });
            self.textures = Some((dark, made));
        }
        self.textures.as_ref().unwrap().1[strip as usize].clone()
    }

    /// The buttons of a toolbar one after another; `state` tells whether one can be pressed and whether it is down.
    pub fn bar<C: Copy>(&mut self, ui: &mut Ui, strip: Strip, bar: &Bar<C>, state: impl Fn(C) -> (bool, Option<bool>)) -> Option<C> {
        let picture = self.texture(ui.ctx(), strip);
        let mut hit = None;
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        for b in bar {
            let Some(b) = b else {
                let (r, _) = ui.allocate_exact_size(vec2(8.0, SIDE + 6.0), Sense::hover());
                ui.painter().vline(r.center().x, r.y_range().shrink(2.0), ui.visuals().widgets.noninteractive.bg_stroke);
                continue;
            };
            let (on, down) = b.cmd.map_or((false, None), &state);
            if button(ui, &picture, b, on, down == Some(true)) {
                hit = b.cmd;
            }
        }
        hit
    }
}

fn button<C>(ui: &mut Ui, picture: &TextureHandle, b: &Button<C>, on: bool, down: bool) -> bool {
    let size = vec2(SIDE + 6.0, SIDE + 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, if on { Sense::click() } else { Sense::hover() });
    let v = &ui.visuals().widgets;
    let look = if down { Some(&v.active) } else if on && resp.hovered() { Some(&v.hovered) } else { None };
    if let Some(w) = look {
        ui.painter().rect(rect.shrink(1.0), 2.0, w.weak_bg_fill, w.bg_stroke, egui::StrokeKind::Inside);
    }
    if down {
        ui.painter().rect_filled(rect.shrink(1.0), 2.0, ui.visuals().selection.bg_fill.gamma_multiply(0.45));
    }
    let tint = if on { Color32::WHITE } else { Color32::from_white_alpha(if ui.visuals().dark_mode { 24 } else { 70 }) };
    ui.painter().image(picture.id(), Rect::from_center_size(rect.center(), vec2(SIDE, SIDE)), uv(picture, b.icon), tint);
    let clicked = resp.clicked();
    resp.on_hover_ui(|ui| {
        ui.label(tl(b.tip));
        if b.cmd.is_none() {
            ui.weak(tl("Not made yet"));
        }
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{HEIGHT, MAIN, NAVMESH};

    #[test]
    fn shades() {
        let r = [255, 0, 0];
        assert_eq!((shade(GREY, GREY, true), shade(TEAL, TEAL, false)), (Color32::TRANSPARENT, Color32::TRANSPARENT));
        assert!(shade([0; 3], GREY, true).r() > 200 && shade([0; 3], GREY, false) == Color32::BLACK && shade(r, GREY, true) == Color32::RED);
        assert_eq!(shade([0; 3], TEAL, true), Color32::BLACK);
    }

    /// Not the background only.
    fn inked(p: &image::RgbImage, icon: usize, back: [u8; 3]) -> bool {
        (0..256).filter(|i| p.get_pixel(icon as u32 * 16 + i % 16, i / 16).0 != back).count() > 10
    }

    #[test]
    fn every_button_has_a_picture() {
        let icons = |bar: &Bar| bar.iter().flatten().map(|b| (b.icon, b.tip)).collect::<Vec<_>>();
        let height = HEIGHT.iter().flatten().map(|b| (b.icon, b.tip)).collect();
        for (strip, bar) in [(Strip::Main, icons(MAIN)), (Strip::Navmesh, icons(NAVMESH)), (Strip::Heightmap, height)] {
            let p = picture(strip);
            assert_eq!(p.height(), 16);
            for (i, tip) in bar {
                assert!(inked(&p, i, GREY), "{tip}: an empty picture");
            }
        }
    }

    #[test]
    fn every_type_of_the_tree_has_an_icon() {
        let p = picture(Strip::Forms);
        for (sig, name) in crate::categories::TREE.iter().flat_map(|c| c.types) {
            let i = form(Sig(**sig)).unwrap_or_else(|| panic!("{name}: no icon"));
            assert_eq!(inked(&p, i, TEAL), i < 98 && i != 89, "{name}");
        }
    }

    /// The name stands to the right of the icon, not under it, where the row of a table would cut it off.
    #[test]
    fn a_name_beside_its_icon() {
        let (ctx, mut icons, mut at) = (egui::Context::default(), Icons::default(), None);
        let _ = ctx.run(Default::default(), |ctx| {
            let forms = icons.texture(ctx, Strip::Forms);
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                with_form_icon(ui, &forms, Sig(*b"WEAP"), |ui| at = Some(ui.label("IronSword").rect));
            });
        });
        let r = at.unwrap();
        assert!(r.left() >= SIDE && r.bottom() <= 18.0, "{r}");
    }

    /// Only what can be pressed answers to a click.
    #[test]
    fn clicks() {
        let ctx = egui::Context::default();
        let mut icons = Icons::default();
        let mut press = |at: egui::Pos2, on: bool| {
            let mut hit = None;
            for down in [None, Some(true), Some(false)] {
                let mut input = egui::RawInput::default();
                input.events.push(egui::Event::PointerMoved(at));
                if let Some(pressed) = down {
                    input.events.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
                }
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                        ui.horizontal(|ui| hit = icons.bar(ui, Strip::Navmesh, NAVMESH, |_| (on, None)).or(hit));
                    });
                });
            }
            hit
        };
        assert_eq!(press(pos2(8.0, 10.0), true), NAVMESH[0].as_ref().unwrap().cmd);
        assert_eq!(press(pos2(8.0, 10.0), false), None);
    }
}
