//! Controls of the windows of the sky that are not one field (docs/ck/form-windows.md#небо): the colour, the layer and
//! the time chosen in a weather, bytes shown as fractions and degrees, the keys of an image space modifier.

use eframe::egui::{self, Color32, DragValue, Ui};
use openck_model::Value;
use openck_plugins::GlobalId;
use openck_session::{Focus, Form, Session, WeatherLook};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{self, List, Show, change, change_at};
use crate::page_knobs::side;
use crate::render_window::{Adapter, Weather};

type S4 = &'static [u8; 4];
type Path = Vec<u16>;
type Place = Option<(Path, &'static str)>;

const TYPE: &str = "Weather color";
const TIME: &str = "Weather time";
const LAYER: &str = "Cloud layer";
const TIMES: [&str; 4] = ["Sunrise", "Day", "Sunset", "Night"];
/// The order of `NAM0`; the colour of the clouds is kept by layers in `PNAM`, its place here is empty.
const TYPES: [&str; 17] = [
    "Sky-Upper", "Fog Near", CLOUDS, "Ambient", "Sunlight", "Sun", "Stars", "Sky-Lower", "Horizon", "Effect Lighting", "Cloud LOD Diffuse",
    "Cloud LOD Ambient", "Fog Far", "Sky Statics", "Water Multiplier", "Sun Glare", "Moon Glare",
];
const CLOUDS: &str = "Cloud Layer";
const LAYERS: [&str; 32] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25",
    "26", "27", "28", "29", "30", "31",
];

/// The textures of the layers: `00TX`, `10TX` and so on through the characters after 9.
static TEXTURES: [[u8; 4]; 32] = {
    let mut v = [*b"00TX"; 32];
    let mut k = 0;
    while k < 32 {
        v[k][0] = b'0' + k as u8;
        k += 1;
    }
    v
};

fn at(view: &FormView, key: &str) -> usize {
    view.rows.get(key).copied().unwrap_or(0)
}

fn time_of(view: &FormView) -> &'static str {
    TIMES[at(view, TIME)]
}

pub fn color_type(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    // The CK's window opens on the near colour of the fog.
    view.rows.entry(TYPE).or_insert(1);
    side(ui, view, TYPE, &TYPES);
}

pub fn time(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    side(ui, view, TIME, &TIMES);
}

pub fn layer(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    side(ui, view, LAYER, &LAYERS);
}

/// The chosen colour of a weather.
fn color(view: &FormView) -> (S4, String) {
    match TYPES[at(view, TYPE)] {
        CLOUDS => (b"PNAM", format!("{}>{}", at(view, LAYER), time_of(view))),
        t => (b"NAM0", format!("{t}>{}", time_of(view))),
    }
}

// ---- In the Render Window ----

pub const IN_RENDER: &str = "Show in render";
/// When the test of an image space modifier began, in milliseconds of the window's clock and 1 more.
const TEST: &str = "Adapter test";

/// `Show Color In Render Window`: only over an exterior.
pub fn in_render(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let mut on = view.rows.contains_key(IN_RENDER) && view.outdoors;
    let hit = ui.add_enabled_ui(view.outdoors, |ui| layout::tick(ui, &mut on, "Show Color In Render Window")).inner;
    if hit && on {
        view.rows.insert(IN_RENDER, 1);
    } else if !on {
        view.rows.remove(IN_RENDER);
    }
}

/// `Display`: the modifier over the picture of the Render Window at the chosen time.
pub fn display(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let mut on = view.rows.contains_key(IN_RENDER);
    if layout::tick(ui, &mut on, "Display") {
        if on { view.rows.insert(IN_RENDER, 1) } else { view.rows.remove(IN_RENDER) };
    }
}

/// `TEST`: the whole modifier from its beginning, by its duration.
pub fn test(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let can = animated(form) && dnam(form, "Duration") > 0.0;
    if ui.add_enabled_ui(can, |ui| layout::button(ui, tl("TEST")).clicked()).inner {
        view.rows.insert(TEST, (ui.input(|i| i.time) * 1000.0) as usize + 1);
    }
}

/// The weather of a window that asks to be shown.
pub fn weather(s: &Session, form: &Form, view: &FormView) -> Option<Weather> {
    view.rows.get(IN_RENDER).filter(|_| form.sig.0 == *b"WTHR")?;
    // The form is in the numbering of the session: what it links to is asked for by its fields.
    let images = std::array::from_fn(|t| {
        let mut to = 0;
        let path = form.path(b"IMSP")?;
        let Some(Value::Struct(v)) = form.value.get_path(&path) else { return None };
        if let Some(Value::Int(x)) = v.get(t) {
            to = *x;
        }
        Some(GlobalId(to as u32)).filter(|g| g.0 != 0).and_then(|g| s.image_space(g))
    });
    Some(Weather { look: WeatherLook { falls: form.link(b"MNAM").and_then(|g| s.precipitation(g)), ..WeatherLook::of(&form.value.fields().ok()?) }, images })
}

/// The modifier of a window that asks to be shown, and whether it goes on by itself. `clock` is the time in seconds.
pub fn effect(form: &Form, view: &mut FormView, clock: f64) -> Option<(Adapter, bool)> {
    if form.sig.0 != *b"IMAD" {
        return None;
    }
    let mut runs = false;
    if let Some(from) = view.rows.get(TEST) {
        let t = (clock - (*from as f64 - 1.0) / 1000.0) as f32 / dnam(form, "Duration");
        runs = animated(form) && t.is_finite() && t < 1.0;
        set_now(view, if t.is_finite() { t } else { 0.0 });
        if !runs {
            view.rows.remove(TEST);
        }
    }
    if !runs && !view.rows.contains_key(IN_RENDER) {
        return None;
    }
    let t = if animated(form) { now(view) } else { 0.0 };
    let get = |c: &Curve| c.at(&c.keys(form), t);
    let one = |c: &Curve| get(c)[0];
    let both = |c: &[Curve; 2]| [one(&c[0]), one(&c[1])];
    let flags = form.path(b"DNAM").and_then(|p| layout::int_at(form, &p, "DoF Flags")).unwrap_or(0) as u32;
    let set = |field| form.path(b"DNAM").and_then(|p| layout::int_at(form, &p, field)).unwrap_or(0) != 0;
    let adapter = Adapter {
        aims: [set("Radial Blur - Use Target"), set("DoF - Use Target")],
        hdr: [&EYE, &BLOOM_BLUR, &BLOOM_THRESHOLD, &BLOOM_SCALE, &LUM_MIN, &LUM_MAX, &SUNLIGHT, &SKY].map(both),
        cinematic: [&SATURATION, &BRIGHTNESS, &CONTRAST].map(both),
        tint: get(&TINT),
        fade: get(&FADE),
        blur: [one(&BLUR), one(&DOUBLE), one(&RADIAL)],
        // From the top in the record, from the bottom in OpenGL.
        center: [dnam(form, "Radial Blur Center X"), 1.0 - dnam(form, "Radial Blur Center Y")],
        ramp: [one(&START), one(&RAMP_UP), one(&DOWN_START), one(&RAMP_DOWN)],
        focus: Focus::new(one(&DOF), one(&DOF_DISTANCE), one(&DOF_RANGE), flags),
    };
    Some((adapter, runs))
}

/// A field that may be missing from an old record: then an empty one that takes nothing.
fn known(ui: &mut Ui, form: &mut Form, view: &mut FormView, path: Option<Path>, field: &str, f: impl FnOnce(&mut Ui, &mut Value) -> bool) {
    let mut there = false;
    if let Some(p) = path {
        change_at(form, view, &p, field, |v| {
            there = true;
            f(ui, v)
        });
    }
    if !there {
        ui.disable();
        layout::button_like(ui, "");
    }
}

fn whole(ui: &mut Ui, v: &mut Value) -> bool {
    let Value::Int(x) = v else { return false };
    ui.add(DragValue::new(x).range(0..=255)).changed()
}

/// What a control of a colour is: a part of it, its picture or the button that chooses it.
#[derive(Clone, Copy)]
pub enum Of {
    Part(usize),
    Swatch,
    Pick,
}

fn of_color(ui: &mut Ui, form: &mut Form, view: &mut FormView, path: Option<Path>, field: &str, of: Of) {
    known(ui, form, view, path, field, |ui, v| {
        let Value::Struct(c) = v else { return false };
        match of {
            Of::Part(k) => c.get_mut(k).is_some_and(|v| whole(ui, v)),
            Of::Swatch => layout::colour(ui, c, ""),
            Of::Pick => layout::pick_in(ui, v),
        }
    });
}

pub fn weather_color(ui: &mut Ui, form: &mut Form, view: &mut FormView, of: Of) {
    let (sig, field) = color(view);
    of_color(ui, form, view, form.path(sig), &field, of);
}

fn copied() -> egui::Id {
    egui::Id::new("copied weather color")
}

/// The copied colour is one for all the windows.
pub fn copy(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let hit = layout::button(ui, tl("Copy")).clicked();
    let (sig, field) = color(view);
    if hit {
        change(form, view, sig, &field, |v| {
            if let Value::Struct(c) = v {
                ui.data_mut(|d| d.insert_temp(copied(), layout::rgb_of(c)));
            }
            false
        });
    }
}

pub fn paste(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let c: Option<[u8; 3]> = ui.data(|d| d.get_temp(copied()));
    let hit = ui.add_enabled_ui(c.is_some(), |ui| layout::button(ui, tl("Paste")).clicked()).inner;
    let (sig, field) = color(view);
    if let Some(c) = c.filter(|_| hit) {
        change(form, view, sig, &field, |v| {
            let Value::Struct(to) = v else { return false };
            let new = layout::rgb_of(to) != c;
            layout::set_rgb(to, c);
            new
        });
    }
}

/// The bit of the chosen layer.
pub fn disabled(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let bit = at(view, LAYER);
    change(form, view, b"NAM1", "", |v| {
        let Value::Int(x) = v else { return false };
        let mut on = *x >> bit & 1 == 1;
        let hit = layout::tick(ui, &mut on, "Disabled");
        if hit {
            *x ^= 1 << bit;
        }
        hit
    });
}

pub fn texture(form: &Form, view: &FormView) -> Place {
    Some((form.path(&TEXTURES[at(view, LAYER)])?, ""))
}

pub fn cloud_picture(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let sig = &TEXTURES[at(view, LAYER)];
    if let Some(p) = form.path(sig) {
        layout::picture(ui, s, form, view, sig, &p);
    }
}

pub fn alpha(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let field = format!("{}>{}", at(view, LAYER), time_of(view));
    known(ui, form, view, form.path(b"JNAM"), &field, |ui, v| {
        let Value::Float(x) = v else { return false };
        ui.add(DragValue::new(x).speed(0.01).range(0.0..=1.0).clamp_existing_to_range(false).fixed_decimals(2)).changed()
    });
}

pub fn image_space(form: &Form, view: &FormView) -> Place {
    Some((form.path(b"IMSP")?, time_of(view)))
}

pub fn volumetric(form: &Form, view: &FormView) -> Place {
    Some((form.path(b"HNAM")?, time_of(view)))
}

/// A byte of a weather and what the window shows for 0 and for the greatest value of its slider.
pub struct Dial {
    sig: S4,
    /// Empty: the chosen layer.
    field: &'static str,
    lo: f64,
    hi: f64,
    max: i64,
    digits: usize,
}

const fn dial(field: &'static str, lo: f64, hi: f64, digits: usize) -> Dial {
    Dial { sig: b"DATA", field, lo, hi, max: 255, digits }
}

// The bounds of the speed of clouds and of the change of the weather are game settings: fWeatherCloudSpeedMax,
// fWeatherTransMin and fWeatherTransMax. These are their values by default.
pub const SPEED_Y: Dial = Dial { sig: b"RNAM", field: "", lo: -0.1, hi: 0.1, max: 254, digits: 3 };
pub const SPEED_X: Dial = Dial { sig: b"QNAM", ..SPEED_Y };
pub const WIND: Dial = dial("Wind Speed", 0.0, 1.0, 2);
pub const WIND_DIRECTION: Dial = dial("Wind Direction", 0.0, 360.0, 1);
pub const WIND_RANGE: Dial = dial("Wind Direction Range", 0.0, 180.0, 1);
pub const TRANS: Dial = dial("Trans Delta", 0.01, 0.25, 3);
pub const GLARE: Dial = dial("Sun Glare", 0.0, 1.0, 2);
pub const DAMAGE: Dial = dial("Sun Damage", 0.0, 1.0, 2);
pub const RAIN_IN: Dial = dial("Precipitation - Begin Fade In", 0.0, 0.999, 2);
pub const RAIN_OUT: Dial = dial("Precipitation - End Fade Out", 0.001, 1.0, 2);
pub const THUNDER_IN: Dial = dial("Thunder/Lightning - Begin Fade In", 0.0, 0.999, 2);
pub const THUNDER_OUT: Dial = dial("Thunder/Lightning - End Fade Out", 0.001, 1.0, 2);
pub const EFFECT_IN: Dial = dial("Visual Effect - Begin", 0.0, 1.0, 2);
pub const EFFECT_OUT: Dial = dial("Visual Effect - End", 0.0, 1.0, 2);

impl Dial {
    fn on(&self, ui: &mut Ui, form: &mut Form, view: &mut FormView, f: impl FnOnce(&mut Ui, &mut i64) -> bool) {
        let layer = LAYERS[at(view, LAYER)];
        let field = if self.field.is_empty() { layer } else { self.field };
        known(ui, form, view, form.path(self.sig), field, |ui, v| if let Value::Int(x) = v { f(ui, x) } else { false });
    }

    /// The slider; one that is taller than it is wide stands upright with the greatest value above.
    pub fn slide(&self, ui: &mut Ui, form: &mut Form, view: &mut FormView) {
        self.on(ui, form, view, |ui, x| {
            let size = ui.available_size();
            let upright = size.y > size.x;
            ui.spacing_mut().slider_width = size.x.max(size.y);
            let mut t = *x;
            let s = egui::Slider::new(&mut t, 0..=self.max).clamping(egui::SliderClamping::Never);
            let moved = layout::slider(ui, if upright { s.vertical() } else { s }).changed();
            if moved {
                *x = t;
            }
            moved
        });
    }

    fn shown(&self, x: i64) -> f64 {
        self.lo + x as f64 / self.max as f64 * (self.hi - self.lo)
    }

    pub fn number(&self, ui: &mut Ui, form: &mut Form, view: &mut FormView) {
        self.on(ui, form, view, |ui, x| {
            let mut t = self.shown(*x);
            let step = (self.hi - self.lo) / self.max as f64;
            let drag = DragValue::new(&mut t).speed(step).range(self.lo..=self.hi).clamp_existing_to_range(false).fixed_decimals(self.digits);
            let changed = ui.add(drag).changed();
            if changed {
                *x = ((t - self.lo) / step).round() as i64;
            }
            changed
        });
    }
}

/// The frequency of lightning: the slider goes from 255 to 15.
pub fn frequency(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    change(form, view, b"DATA", "Thunder/Lightning - Frequency", |v| {
        let Value::Int(x) = v else { return false };
        ui.spacing_mut().slider_width = ui.available_width();
        let mut t = *x;
        let range = std::ops::RangeInclusive::new(255, 15);
        let moved = layout::slider(ui, egui::Slider::new(&mut t, range).clamping(egui::SliderClamping::Never)).changed();
        if moved {
            *x = t;
        }
        moved
    });
}

/// The ambient light from the six sides at the chosen time.
fn sides(form: &Form, view: &FormView) -> Option<Path> {
    layout::under(form, &["Directional Ambient Lighting Colors", time_of(view)])
}

pub fn side_color(ui: &mut Ui, form: &mut Form, view: &mut FormView, field: &str, of: Of) {
    of_color(ui, form, view, sides(form, view), field, of);
}

pub fn fresnel(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    known(ui, form, view, sides(form, view), "Fresnel Power", |ui, v| {
        let Value::Float(x) = v else { return false };
        ui.add(DragValue::new(x).speed(0.01).max_decimals(4)).changed()
    });
}

/// `Set From Ambient`: the ambient colour of the time from all the sides.
pub fn from_ambient(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    if !layout::button(ui, tl("Set From Ambient")).clicked() {
        return;
    }
    let mut rgb = None;
    change(form, view, b"NAM0", &format!("Ambient>{}", time_of(view)), |v| {
        if let Value::Struct(c) = v {
            rgb = Some(layout::rgb_of(c));
        }
        false
    });
    let (Some(rgb), Some(p)) = (rgb, sides(form, view)) else { return };
    for side in ["X+", "X-", "Y+", "Y-", "Z+", "Z-"] {
        change_at(form, view, &p, &format!("Directional>{side}"), |v| {
            let Value::Struct(c) = v else { return false };
            layout::set_rgb(c, rgb);
            true
        });
    }
}

fn form_of(form: &Form, at: &[u16], i: usize, field: &'static str) -> Option<GlobalId> {
    layout::number(form, at, i, (0, field, "")).filter(|x| *x != 0).map(|x| GlobalId(x as u32))
}

fn id_of(form: &Form, at: &[u16], i: usize, field: &'static str) -> String {
    form_of(form, at, i, field).map(|g| format!("{:08X}", g.0)).unwrap_or_default()
}

/// The CK shows the descriptor of a sound marker, not the marker the record names.
fn heard(s: &Session, form: &Form, at: &[u16], i: usize) -> Option<GlobalId> {
    let g = form_of(form, at, i, "Sound")?;
    let of = s.open_form(g).ok().filter(|f| f.sig.0 == *b"SOUN").and_then(|f| f.link(b"SDSC"));
    Some(of.unwrap_or(g))
}

pub const SOUND: Show = Show::With(|s, form, at, i| heard(s, form, at, i).map(|g| s.editor_id(g)).unwrap_or_default());
pub const SOUND_ID: Show = Show::With(|s, form, at, i| heard(s, form, at, i).map(|g| format!("{:08X}", g.0)).unwrap_or_default());
pub const STATIC_ID: Show = Show::With(|_, form, at, i| id_of(form, at, i, ""));
pub const STATIC_MODEL: Show = Show::With(|s, form, at, i| {
    let f = form_of(form, at, i, "").and_then(|g| s.open_form(g).ok());
    f.and_then(|f| Some(s.form_text(&f, &f.path(b"MODL")?))).unwrap_or_default()
});

/// The sounds of a weather: a double click changes the type of one.
pub fn sounds(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView, l: &'static List) {
    let Some(at) = form.list(l.name) else { return };
    if layout::list_opened(ui, s, form, view, l, &at) {
        let row = view.row_of(l.name);
        let kind = (0, "Type", "");
        if let Some(x) = layout::number(form, &at, row, kind) {
            layout::set_number(form, view, &at, row, kind, (x + 1) % 4);
        }
    }
}

/// `No Sky` and the radius of the blur of an image space: the upper half of a float that holds 2, 4 for no sky and the
/// radius from the bit 3 on.
fn blur(form: &mut Form, view: &mut FormView, f: impl FnOnce(&mut bool, &mut u32) -> bool) {
    change(form, view, b"DNAM", "Sky / Blur Radius", |v| {
        let Value::Int(x) = v else { return false };
        let bits = f32::from_bits((*x as u32) << 16) as u32;
        let (mut no_sky, mut radius) = (bits & 4 != 0, bits >> 3 & 7);
        let changed = f(&mut no_sky, &mut radius);
        if changed {
            *x = i64::from(packed(no_sky, radius));
        }
        changed
    });
}

fn packed(no_sky: bool, radius: u32) -> u32 {
    ((2 | u32::from(no_sky) << 2 | radius << 3) as f32).to_bits() >> 16
}

pub fn no_sky(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    blur(form, view, |on, _| layout::tick(ui, on, "No Sky"));
}

pub fn blur_radius(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    blur(form, view, |_, r| ui.add(DragValue::new(r).range(0..=7)).changed());
}

/// A value of an image space modifier that changes with time: its keys, the field with their number in `DNAM`, the value
/// without them and the bounds.
pub struct Curve(pub S4, pub &'static str, pub f32, pub f32, pub f32);

const ANY: f32 = f32::MAX;

/// The two of an `HDR` or a `Cinematic` row; the CK does not bound them.
pub const EYE: [Curve; 2] = [Curve(b"\x00IAD", "HDR>Eye Adapt Speed>Mult Count", 1.0, -ANY, ANY), Curve(b"\x40IAD", "HDR>Eye Adapt Speed>Add Count", 0.0, -ANY, ANY)];
pub const BLOOM_BLUR: [Curve; 2] =
    [Curve(b"\x01IAD", "HDR>Bloom Blur Radius>Mult Count", 1.0, -ANY, ANY), Curve(b"\x41IAD", "HDR>Bloom Blur Radius>Add Count", 0.0, -ANY, ANY)];
pub const BLOOM_THRESHOLD: [Curve; 2] =
    [Curve(b"\x02IAD", "HDR>Bloom Threshold>Mult Count", 1.0, -ANY, ANY), Curve(b"\x42IAD", "HDR>Bloom Threshold>Add Count", 0.0, -ANY, ANY)];
pub const BLOOM_SCALE: [Curve; 2] = [Curve(b"\x03IAD", "HDR>Scale>Mult Count", 1.0, -ANY, ANY), Curve(b"\x43IAD", "HDR>Scale>Add Count", 0.0, -ANY, ANY)];
pub const LUM_MIN: [Curve; 2] =
    [Curve(b"\x04IAD", "HDR>Target Lum Min>Mult Count", 1.0, -ANY, ANY), Curve(b"\x44IAD", "HDR>Target Lum Min>Add Count", 0.0, -ANY, ANY)];
pub const LUM_MAX: [Curve; 2] =
    [Curve(b"\x05IAD", "HDR>Target Lum Max>Mult Count", 1.0, -ANY, ANY), Curve(b"\x45IAD", "HDR>Target Lum Max>Add Count", 0.0, -ANY, ANY)];
pub const SUNLIGHT: [Curve; 2] =
    [Curve(b"\x06IAD", "HDR>Sunlight Scale>Mult Count", 1.0, -ANY, ANY), Curve(b"\x46IAD", "HDR>Sunlight Scale>Add Count", 0.0, -ANY, ANY)];
pub const SKY: [Curve; 2] = [Curve(b"\x07IAD", "HDR>Sky Scale>Mult Count", 1.0, -ANY, ANY), Curve(b"\x47IAD", "HDR>Sky Scale>Add Count", 0.0, -ANY, ANY)];
pub const SATURATION: [Curve; 2] =
    [Curve(b"\x11IAD", "Cinematic>Saturation>Mult Count", 1.0, -ANY, ANY), Curve(b"\x51IAD", "Cinematic>Saturation>Add Count", 0.0, -ANY, ANY)];
pub const BRIGHTNESS: [Curve; 2] =
    [Curve(b"\x12IAD", "Cinematic>Brightness>Mult Count", 1.0, -ANY, ANY), Curve(b"\x52IAD", "Cinematic>Brightness>Add Count", 0.0, -ANY, ANY)];
pub const CONTRAST: [Curve; 2] =
    [Curve(b"\x13IAD", "Cinematic>Contrast>Mult Count", 1.0, -ANY, ANY), Curve(b"\x53IAD", "Cinematic>Contrast>Add Count", 0.0, -ANY, ANY)];
pub const TINT: Curve = Curve(b"TNAM", "Tint Color", 1.0, 0.0, 1.0);
pub const FADE: Curve = Curve(b"NAM3", "Fade Color", 1.0, 0.0, 1.0);
pub const BLUR: Curve = Curve(b"BNAM", "Blur Radius", 0.0, 0.0, 7.0);
pub const DOUBLE: Curve = Curve(b"VNAM", "Double Vision Strength", 0.0, 0.0, 1.0);
pub const MOTION: Curve = Curve(b"NAM4", "Motion Blur Strength", 0.0, -10.0, 10.0);
pub const RADIAL: Curve = Curve(b"RNAM", "Radial Blur Strength", 0.0, -10.0, 10.0);
pub const RAMP_UP: Curve = Curve(b"SNAM", "Radial Blur Ramp Up", 0.0, -10.0, 100.0);
pub const START: Curve = Curve(b"UNAM", "Radial Blur Start", 0.0, -10.0, 10.0);
pub const RAMP_DOWN: Curve = Curve(b"NAM1", "Radial Blur Ramp Down", 0.0, -10.0, 100.0);
pub const DOWN_START: Curve = Curve(b"NAM2", "Radial Blur Down Start", 0.0, -10.0, 10.0);
pub const DOF: Curve = Curve(b"WNAM", "DoF Strength", 0.0, -10.0, 10.0);
pub const DOF_DISTANCE: Curve = Curve(b"XNAM", "DoF Distance", 0.0, -1000.0, 100_000.0);
pub const DOF_RANGE: Curve = Curve(b"YNAM", "DoF Range", 0.0, 0.0, 10_000.0);

static CURVES: [&Curve; 35] = [
    &EYE[0], &EYE[1], &BLOOM_BLUR[0], &BLOOM_BLUR[1], &BLOOM_THRESHOLD[0], &BLOOM_THRESHOLD[1], &BLOOM_SCALE[0], &BLOOM_SCALE[1], &LUM_MIN[0], &LUM_MIN[1],
    &LUM_MAX[0], &LUM_MAX[1], &SUNLIGHT[0], &SUNLIGHT[1], &SKY[0], &SKY[1], &SATURATION[0], &SATURATION[1], &BRIGHTNESS[0], &BRIGHTNESS[1], &CONTRAST[0],
    &CONTRAST[1], &TINT, &FADE, &BLUR, &DOUBLE, &MOTION, &RADIAL, &RAMP_UP, &START, &RAMP_DOWN, &DOWN_START, &DOF, &DOF_DISTANCE, &DOF_RANGE,
];

/// A key: the time from 0 to 1 and the value, for a colour all four parts of it.
type Key = (f32, [f32; 4]);

const NOW: &str = "Adapter time";
/// Times closer than this are one.
const SAME: f32 = 0.0005;

fn now(view: &FormView) -> f32 {
    f32::from_bits(at(view, NOW) as u32)
}

fn set_now(view: &mut FormView, t: f32) {
    view.rows.insert(NOW, t.clamp(0.0, 1.0).to_bits() as usize);
}

impl Curve {
    fn colored(&self) -> bool {
        matches!(self.0, b"TNAM" | b"NAM3")
    }

    fn plain(&self) -> [f32; 4] {
        if self.colored() { [1.0, 1.0, 1.0, 0.0] } else { [self.2; 4] }
    }

    fn keys(&self, form: &Form) -> Vec<Key> {
        let v = form.path(self.0).and_then(|p| form.value.get_path(&p));
        let Some(Value::Array(v)) = v else { return Vec::new() };
        let key = |v: &Value| {
            let Value::Struct(f) = v else { return None };
            match &f[..] {
                [Value::Float(t), Value::Float(x)] => Some((*t, [*x; 4])),
                [Value::Float(t), Value::Struct(c)] => {
                    let mut x = [0.0; 4];
                    for (x, c) in x.iter_mut().zip(c) {
                        *x = if let Value::Float(c) = c { *c } else { 0.0 };
                    }
                    Some((*t, x))
                }
                _ => None,
            }
        };
        v.iter().filter_map(key).collect()
    }

    fn at(&self, keys: &[Key], t: f32) -> [f32; 4] {
        let i = keys.partition_point(|k| k.0 <= t);
        match (i.checked_sub(1).map(|i| keys[i]), keys.get(i)) {
            (Some(a), Some(b)) => {
                let k = (t - a.0) / (b.0 - a.0).max(f32::MIN_POSITIVE);
                std::array::from_fn(|n| a.1[n] + (b.1[n] - a.1[n]) * k)
            }
            (Some(a), None) => a.1,
            (None, Some(b)) => b.1,
            (None, None) => self.plain(),
        }
    }

    fn store(&self, form: &mut Form, view: &mut FormView, keys: &[Key]) {
        let Some(p) = form.path(self.0) else { return };
        let value = |x: &[f32; 4]| if self.colored() { Value::Struct(x.iter().map(|x| Value::Float(*x)).collect()) } else { Value::Float(x[0]) };
        layout::store(form, view, &p, Value::Array(keys.iter().map(|(t, x)| Value::Struct(vec![Value::Float(*t), value(x)])).collect()));
        change(form, view, b"DNAM", self.1, |v| {
            let new = Value::Int(keys.len() as i64);
            let changed = *v != new;
            *v = new;
            changed
        });
    }

    /// The value at this time: the key that is there, or a new one between its neighbours.
    fn set(&self, form: &mut Form, view: &mut FormView, x: [f32; 4]) {
        let (mut keys, t) = (self.keys(form), now(view));
        if keys.is_empty() {
            // The CK keeps the keys of both ends.
            keys = vec![(0.0, self.plain()), (1.0, self.plain())];
        }
        match keys.iter_mut().find(|k| (k.0 - t).abs() < SAME) {
            Some(k) => k.1 = x,
            None => keys.insert(keys.partition_point(|k| k.0 < t), (t, x)),
        }
        self.store(form, view, &keys);
    }

    /// There is a key at this time; one of the ends counts if it is not what is there without it.
    fn marked(&self, keys: &[Key], t: f32) -> bool {
        keys.iter().any(|k| (k.0 - t).abs() < SAME && (inner(k.0) || k.1 != self.plain()))
    }

    /// Part `k` of the value at the chosen time. The CK writes it in red where there is a key.
    pub fn field(&self, ui: &mut Ui, form: &mut Form, view: &mut FormView, k: usize) {
        let (keys, t) = (self.keys(form), now(view));
        let mut x = self.at(&keys, t);
        if self.marked(&keys, t) {
            ui.visuals_mut().override_text_color = Some(if ui.visuals().dark_mode { Color32::from_rgb(255, 96, 96) } else { Color32::RED });
        }
        let changed = if self.colored() {
            let mut b = layout::to_byte(x[k]);
            let changed = ui.add(DragValue::new(&mut b)).changed();
            if changed {
                x[k] = f32::from(b) / 255.0;
            }
            changed
        } else {
            let drag = DragValue::new(&mut x[k]).speed(0.01).range(self.3..=self.4).clamp_existing_to_range(false).max_decimals(4);
            let changed = ui.add(drag).changed();
            x = [x[k]; 4];
            changed
        };
        if changed {
            self.set(form, view, x);
        }
    }

    pub fn swatch(&self, ui: &mut Ui, form: &mut Form, view: &mut FormView, pick: bool) {
        let mut x = self.at(&self.keys(form), now(view));
        let mut c: Vec<Value> = x[..3].iter().map(|x| Value::Float(*x)).collect();
        let mut chosen = Value::Struct(std::mem::take(&mut c));
        let changed = match &mut chosen {
            v if pick => layout::pick_in(ui, v),
            Value::Struct(c) => layout::colour(ui, c, ""),
            _ => false,
        };
        if let Value::Struct(c) = chosen
            && changed
        {
            for (x, c) in x.iter_mut().zip(&c) {
                if let Value::Float(c) = c {
                    *x = *c;
                }
            }
            self.set(form, view, x);
        }
    }

    /// `X`: the key at this time goes away; the keys of the ends stay with the value there is without them.
    pub fn clear(&self, ui: &mut Ui, form: &mut Form, view: &mut FormView) {
        let (mut keys, t) = (self.keys(form), now(view));
        let there = keys.iter().position(|k| (k.0 - t).abs() < SAME);
        let hit = ui.add_enabled_ui(self.marked(&keys, t), |ui| layout::button(ui, "X").clicked()).inner;
        if let Some(i) = there.filter(|_| hit) {
            if inner(keys[i].0) {
                keys.remove(i);
            } else {
                keys[i].1 = self.plain();
            }
            self.store(form, view, &keys);
        }
    }
}

fn inner(t: f32) -> bool {
    t > SAME && t < 1.0 - SAME
}

fn dnam(form: &Form, field: &str) -> f32 {
    form.path(b"DNAM").and_then(|p| layout::float_at(form, &p, field)).unwrap_or(0.0)
}

fn animated(form: &Form) -> bool {
    form.bytes(b"DNAM").and_then(|b| b.first().copied()).unwrap_or(0) != 0
}

pub fn is_animated(form: &Form, _: &FormView) -> bool {
    animated(form)
}

/// `Animatable`; without it there is only the beginning.
pub fn animatable(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    switch(ui, form, view, "Animatable", "Animatable");
    if !animated(form) {
        set_now(view, 0.0);
    }
}

/// A tick of a number that is 0 or 1.
pub fn switch(ui: &mut Ui, form: &mut Form, view: &mut FormView, field: &str, label: &'static str) {
    change(form, view, b"DNAM", field, |v| {
        let Value::Int(x) = v else { return false };
        let mut on = *x != 0;
        let hit = layout::tick(ui, &mut on, label);
        if hit {
            *x = i64::from(on);
        }
        hit
    });
}

pub fn moment(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let mut t = now(view) * 100.0;
    ui.spacing_mut().slider_width = ui.available_width();
    if layout::slider(ui, egui::Slider::new(&mut t, 0.0..=100.0)).changed() {
        set_now(view, t / 100.0);
    }
}

/// The time in seconds of the whole duration.
pub fn seconds(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    let whole = dnam(form, "Duration");
    let mut t = now(view) * whole;
    if ui.add(DragValue::new(&mut t).speed(0.01).range(0.0..=whole.max(0.0)).fixed_decimals(4)).changed() && whole > 0.0 {
        set_now(view, t / whole);
    }
}

/// To the nearest key of any of the values before or after this time.
pub fn step(ui: &mut Ui, form: &mut Form, view: &mut FormView, back: bool) {
    if !layout::button(ui, if back { "<-" } else { "->" }).clicked() {
        return;
    }
    let t = now(view);
    let all = CURVES.iter().flat_map(|c| c.keys(form)).map(|k| k.0);
    let next = if back { all.filter(|x| *x < t - SAME).reduce(f32::max) } else { all.filter(|x| *x > t + SAME).reduce(f32::min) };
    if let Some(t) = next {
        set_now(view, t);
    }
}

/// The two lower bits of the flags of the depth of field; both of them are none of the CK's modes.
pub fn dof_mode(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    const NAMES: [&str; 3] = ["Front/Back", "Front", "Back"];
    change(form, view, b"DNAM", "DoF Flags", |v| {
        let Value::Int(x) = v else { return false };
        let mut row = *x & 3;
        egui::ComboBox::from_id_salt("dof mode").width(ui.available_width()).selected_text(NAMES.get(row as usize).map_or("", |n| tl(n))).show_ui(ui, |ui| {
            for (i, n) in NAMES.iter().enumerate() {
                ui.selectable_value(&mut row, i as i64, tl(n));
            }
        });
        let changed = row != *x & 3;
        *x = *x & !3 | row;
        changed
    });
}

/// The radius of the blur from the bit 3 on.
pub fn dof_radius(ui: &mut Ui, _: &mut Session, form: &mut Form, view: &mut FormView) {
    change(form, view, b"DNAM", "DoF Flags", |v| {
        let Value::Int(x) = v else { return false };
        let mut r = *x >> 3 & 7;
        let changed = ui.add(DragValue::new(&mut r).range(0..=7)).changed();
        *x = *x & !(7 << 3) | r << 3;
        changed
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, DayPart, OpenOptions, sky_color};

    fn open() -> Option<Session> {
        let data = openck_testdata::data_dir()?;
        let game = data.parent().unwrap().to_path_buf();
        Some(Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-editor-test.esp".into()) }).unwrap())
    }

    #[test]
    fn sky_and_blur_of_an_image_space() {
        assert_eq!([packed(false, 0), packed(true, 0), packed(false, 1), packed(false, 7), packed(true, 1)], [16384, 16576, 16672, 17000, 16736]);
    }

    #[test]
    fn dials() {
        assert_eq!(WIND_DIRECTION.shown(255), 360.0);
        assert!(SPEED_X.shown(127).abs() < 1e-9);
        assert!((TRANS.shown(0) - 0.01).abs() < 1e-9);
    }

    /// Every colour, layer and time of the weathers of the game has its field.
    #[test]
    fn fields_of_weathers() {
        let Some(mut s) = open() else { return };
        let mut n = 0;
        for g in s.forms_of(openck_esp::Sig(*b"WTHR")).into_iter().step_by(5) {
            let mut f = s.open_form(g).unwrap();
            let mut view = FormView::default();
            for t in 0..4 {
                view.rows.insert(TIME, t);
                for k in 0..17 {
                    view.rows.insert(TYPE, k);
                    let (sig, field) = color(&view);
                    let mut there = false;
                    change(&mut f, &mut view, sig, &field, |v| {
                        there = matches!(v, Value::Struct(c) if c.len() >= 3);
                        false
                    });
                    // Old records end earlier.
                    assert!(there || k > 9, "{} {field}", s.describe(g));
                }
                let p = sides(&f, &view).unwrap();
                for side in ["Directional>X+", "Directional>Z-", "Specular"] {
                    let mut there = false;
                    change_at(&mut f, &mut view, &p, side, |v| {
                        there = matches!(v, Value::Struct(_));
                        false
                    });
                    assert!(there || side == "Specular", "{} {side}", s.describe(g));
                }
            }
            for l in 0..32 {
                view.rows.insert(LAYER, l);
                assert!(texture(&f, &view).is_some());
            }
            n += 1;
        }
        assert!(n > 5);
    }

    /// Every weather has colours for the picture, every modifier an effect; an empty one changes nothing.
    #[test]
    fn shown_in_the_render_window() {
        let Some(mut s) = open() else { return };
        let (mut lit, mut images) = (0, 0);
        for g in s.forms_of(openck_esp::Sig(*b"WTHR")) {
            let f = s.open_form(g).unwrap();
            let mut view = FormView::default();
            assert!(weather(&s, &f, &view).is_none());
            view.rows.insert(IN_RENDER, 1);
            view.rows.insert(TIME, 1);
            let w = weather(&s, &f, &view).unwrap();
            assert_eq!(w.images, s.weather_images(g));
            images += w.images.iter().flatten().count();
            let day = DayPart::only(1);
            assert!((0..17).flat_map(|i| w.look.color(i, day)).all(|c| (0.0..=1.0).contains(&c)));
            let [near, far, ..] = w.look.fog_at(day);
            lit += usize::from(w.look.color(sky_color::AMBIENT, day).iter().sum::<f32>() > 0.0 && far > near);
        }
        assert!(lit > 50, "{lit}");
        assert!(images > 100, "{images}");
        let (mut n, mut same, mut focus) = (0, 0, 0);
        for g in s.forms_of(openck_esp::Sig(*b"IMAD")) {
            let f = s.open_form(g).unwrap();
            let mut view = FormView::default();
            assert!(effect(&f, &mut view, 0.0).is_none());
            view.rows.insert(TEST, 1001);
            let long = dnam(&f, "Duration");
            if animated(&f) && long > 0.0 {
                assert!(effect(&f, &mut view, 1.0 + f64::from(long) / 2.0).unwrap().1);
                assert!((now(&view) - 0.5).abs() < 0.01);
                // At the end it goes out by itself.
                assert!(effect(&f, &mut view, 1.1 + f64::from(long)).is_none() && !view.rows.contains_key(TEST));
            }
            view.rows.insert(IN_RENDER, 1);
            let (e, runs) = effect(&f, &mut view, 9999.0).unwrap();
            assert!(!runs && e.cinematic.iter().flatten().all(|x| x.is_finite()));
            same += usize::from(e.cinematic == [[1.0, 0.0]; 3]);
            focus += usize::from(e.focus.strength > 0.0);
            n += 1;
        }
        assert!(n > 100 && same > 20 && focus > 10, "{n} {same} {focus}");
    }

    /// The number of the keys in the data of a modifier is that of the lists, and it stays so after a change; a new key
    /// lies between its neighbours and leaves the others as they are.
    #[test]
    fn keys_of_modifiers() {
        let Some(mut s) = open() else { return };
        let mut n = 0;
        for g in s.forms_of(openck_esp::Sig(*b"IMAD")).into_iter().step_by(17) {
            let mut f = s.open_form(g).unwrap();
            let mut view = FormView::default();
            let count = |f: &mut Form, c: &Curve| {
                let mut n = -1;
                change(f, &mut FormView::default(), b"DNAM", c.1, |v| {
                    if let Value::Int(x) = v {
                        n = *x;
                    }
                    false
                });
                n as usize
            };
            for c in CURVES {
                let was = c.keys(&f);
                assert_eq!(count(&mut f, c), was.len(), "{} {}", s.describe(g), c.1);
                assert!(was.windows(2).all(|w| w[0].0 <= w[1].0), "{} {}", s.describe(g), c.1);
                set_now(&mut view, 0.123);
                let x = c.at(&was, 0.123);
                c.set(&mut f, &mut view, x);
                let new = c.keys(&f);
                assert_eq!(new.len(), was.len().max(2) + 1);
                assert_eq!(count(&mut f, c), new.len());
                assert!(new.windows(2).all(|w| w[0].0 <= w[1].0));
            }
            assert!(s.apply(&f).unwrap());
            let again = s.open_form(g).unwrap();
            assert!(CURVES.iter().all(|c| c.keys(&again) == c.keys(&f)), "{}", s.describe(g));
            s.undo().unwrap();
            n += 1;
        }
        assert!(n > 5);
    }
}
