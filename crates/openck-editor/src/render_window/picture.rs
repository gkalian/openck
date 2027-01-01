//! What the Render Window draws of the scene, and how it is lit.

use eframe::egui::{self, Color32, Stroke, StrokeKind};
use glam::{Mat4, Vec3};
use openck_session::{Climate, DayPart, Focus, ImageSpace, WeatherLook, hdr, sky_color, sun_at, sun_seen, sunlight_at};
use openck_world::lighting::Lighting;

use super::gizmo::{Gizmo, Screen, Tool};
use super::primitives::push_primitive;
use super::lines::{push_ball, push_border, push_box, push_grid, push_sphere};
use super::{Drag, RED, RenderWindow, corner, moves};
use crate::render::made::{self, CELL};
use crate::render::{Ambient, Cloud, Draw, Effect, Fog, Hdr, Lamp, Rain, Renderer, Sky, Sun, View};

const SELECTED: [u8; 4] = [120, 170, 255, 255];
const LAST: [u8; 4] = [255, 230, 90, 255];
const BOX: [u8; 4] = [230, 120, 200, 255];
const BORDER: [u8; 4] = [255, 210, 40, 255];
/// Behind a scene without a sky, as in the CK: an interior never shows the colour of its fog there.
const SKY: [f32; 3] = [0.5; 3];
/// The CK clears the picture with the far colour of the fog, or that grey, a little darker.
const BEHIND: f32 = 0.83333;
/// The CK's is white.
const GRID: [u8; 4] = [255; 4];
/// How much is left of what is seen through.
const VEIL: f32 = 0.35;

/// A weather as its window has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub look: WeatherLook,
    pub images: [Option<ImageSpace>; 4],
}

/// A weather at one moment.
struct Moment<'a> {
    look: &'a WeatherLook,
    images: &'a [Option<ImageSpace>; 4],
    climate: &'a Climate,
    part: DayPart,
    hour: f32,
}

/// The colour of Test Radius in the CK: a fifth of it is seen.
const TEST: [u8; 4] = [166, 191, 242, 51];

impl Moment<'_> {
    fn color(&self, which: usize) -> [f32; 3] {
        self.look.color(which, self.part)
    }

    fn light(&self) -> Light {
        let to_light = sunlight_at(self.hour, self.climate.times).into();
        let [near, far, power, max] = self.look.fog_at(self.part);
        let fog = (far > near).then(|| Fog {
            color: self.color(sky_color::FOG_NEAR).into(),
            far_color: self.color(sky_color::FOG_FAR).into(),
            near,
            far,
            power: if power > 0.0 { power } else { 1.0 },
            max: if max > 0.0 { max.min(1.0) } else { 1.0 },
        });
        Light { to_light, light: self.color(sky_color::SUNLIGHT).into(), ambient: Ambient::of(self.look.sides_at(self.part).map(Vec3::from)), fog }
    }

    /// The image space of this hour.
    fn image(&self) -> Option<ImageSpace> {
        let all: Vec<_> = self.part.0.iter().zip(self.images).filter_map(|(k, i)| Some((*k, (*i)?))).filter(|x| x.0 > 0.0).collect();
        ImageSpace::mix(&all)
    }

    /// What falls now, in the light of the place.
    fn rain(&self, light: Vec3) -> Option<Rain> {
        /// fPrecipWindMult.
        const WIND: f32 = 500.0;
        /// Particles of one piece of the CK's, of which it has ten.
        const PIECE: f32 = 1000.0;
        let p = self.look.falls.as_ref().filter(|p| p.cube > 0.0 && p.density > 0.0)?;
        let [strength, way] = self.look.wind;
        let (s, c) = way.to_radians().sin_cos();
        Some(Rain {
            texture: p.texture.clone(),
            velocity: Vec3::new(c * strength * WIND, s * strength * WIND, -p.gravity),
            size: p.size,
            cube: p.cube,
            // ⚠ How many of the pieces a density means was not read: here it is their number.
            count: (PIECE * p.density.clamp(0.1, 10.0)) as u32,
            offset: p.offset,
            spin: [p.turn.to_radians(), p.spin.to_radians()],
            tiles: p.tiles,
            snow: p.snow,
            color: light,
        })
    }

    fn sky(&self, glow: Glow) -> Sky {
        let color = |which: usize| glow.of(self.color(which));
        let clouds = self.look.clouds.iter().map(|c| Cloud {
            layer: c.layer,
            texture: c.texture.clone(),
            color: glow.of(self.part.color(c.color)),
            alpha: self.part.number(c.alpha),
            // The clouds go with the time of the day and stand still with it: ⚠ an hour here is a minute of the game's wind.
            shift: c.speed.map(|v| (v * self.hour * 60.0).fract()),
        });
        let alpha = sun_seen(self.hour, self.climate.times);
        Sky {
            upper: color(sky_color::UPPER),
            lower: color(sky_color::LOWER),
            horizon: color(sky_color::HORIZON),
            stars: (color(sky_color::STARS), self.part.0[3]),
            sun: (alpha > 0.0).then(|| Sun {
                at: sun_at(self.hour, self.climate.times).into(),
                texture: self.climate.sun.clone(),
                color: color(sky_color::SUN),
                glare: self.climate.glare.clone(),
                glare_color: color(sky_color::SUN_GLARE),
                alpha,
            }),
            clouds: clouds.collect(),
        }
    }
}

/// How the colours of the sky are made brighter: an image space adds, a modifier alone multiplies.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glow {
    times: f32,
    plus: f32,
}

impl Glow {
    fn of(self, c: [f32; 3]) -> [f32; 3] {
        c.map(|x| (x * self.times + self.plus).max(0.0))
    }
}

/// An image space modifier at one moment. A number of the place is multiplied by the first of a pair, the second is added.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adapter {
    /// In the order of [`hdr`].
    pub hdr: [[f32; 2]; 8],
    pub cinematic: [[f32; 2]; 3],
    pub tint: [f32; 4],
    pub fade: [f32; 4],
    pub blur: [f32; 3],
    pub center: [f32; 2],
    pub ramp: [f32; 4],
    pub focus: Focus,
    /// Use Target of the radial blur and of the depth of field.
    pub aims: [bool; 2],
}

impl Adapter {
    /// With the target it is used on: its place on the screen, if it is before the camera, and how far it is. Without one
    /// the numbers of the record stay.
    fn aimed(mut self, target: Option<(Option<[f32; 2]>, f32)>) -> Adapter {
        if let Some((place, far)) = target {
            self.center = place.filter(|_| self.aims[0]).unwrap_or(self.center);
            self.focus.distance = if self.aims[1] { far } else { self.focus.distance };
        }
        self
    }
}

/// What an image space and a modifier over it do.
struct Seen {
    picture: Effect,
    sunlight: f32,
    glow: Glow,
}

/// One tint over another.
fn tinted(below: [f32; 4], over: [f32; 4]) -> [f32; 4] {
    let (b, t) = (below[3], over[3]);
    let all = 1.0 - (1.0 - b) * (1.0 - t);
    if all <= 0.0 {
        return over;
    }
    let c = |i: usize| (below[i] * b * (1.0 - t) + over[i] * t) / all;
    [c(0), c(1), c(2), all]
}

impl Seen {
    fn new(place: Option<ImageSpace>, over: Option<&Adapter>) -> Seen {
        let by = |pair: Option<[f32; 2]>, x: f32| pair.map_or(x, |[times, plus]| x * times + plus);
        let hdr = |i: usize, x: f32| by(over.map(|a| a.hdr[i]), x);
        let own = place.map_or([1.0; 3], |p| p.cinematic);
        let mut picture = Effect { cinematic: std::array::from_fn(|i| by(over.map(|a| a.cinematic[i]), own[i])), ..Effect::default() };
        if let Some(p) = place {
            let at = |i: usize| hdr(i, p.hdr[i]);
            picture.tint = p.tint;
            picture.focus = Some(p.focus).filter(|f| f.strength > 0.0);
            let bloom = [at(hdr::BLOOM_RADIUS), at(hdr::BLOOM_THRESHOLD), at(hdr::BLOOM_SCALE), at(hdr::BLOOM_UNDER)];
            picture.hdr = Some(Hdr { bloom, white: at(hdr::WHITE), eye: [at(hdr::EYE_SPEED), p.hdr[hdr::EYE_STRENGTH]] });
        }
        if let Some(a) = over {
            picture = Effect { tint: tinted(picture.tint, a.tint), fade: a.fade, blur: a.blur, center: a.center, ramp: a.ramp, ..picture };
            picture.focus = Some(a.focus).filter(|f| f.strength > 0.0).or(picture.focus);
        }
        let glow = match place {
            Some(p) => Glow { times: 1.0, plus: hdr(hdr::SKY, p.hdr[hdr::SKY]) },
            None => Glow { times: hdr(hdr::SKY, 1.0).max(0.0), plus: 0.0 },
        };
        Seen { picture, sunlight: hdr(hdr::SUNLIGHT, place.map_or(1.0, |p| p.hdr[hdr::SUNLIGHT])).max(0.0), glow }
    }
}

struct Light {
    to_light: Vec3,
    light: Vec3,
    ambient: Ambient,
    fog: Option<Fog>,
}

fn rgb(c: [u8; 4]) -> Vec3 {
    Vec3::new(c[0].into(), c[1].into(), c[2].into()) / 255.0
}

/// The fog of an interior as the CK mends it: no far end is the farthest one, a near end that is not before the far one is
/// at 0.17 of it.
fn fog_ends(near: f32, far: f32) -> [f32; 2] {
    let far = if far <= 0.0 || far > FARTHEST_FOG { FARTHEST_FOG } else { far };
    [if near <= 0.0 || near > far { 0.17 * far } else { near }, far]
}

const FARTHEST_FOG: f32 = 163_840.0;

/// The light of an interior; `None`, a world or a cell without lighting, is plain daylight.
fn light(cell: Option<&Lighting>) -> Light {
    let day = Light { to_light: Vec3::new(0.35, -0.5, 0.8), light: Vec3::splat(0.85), ambient: Ambient::flat(Vec3::splat(0.45)), fog: None };
    let Some(l) = cell else { return day };
    // The CK turns the light, which goes along X, by the second angle about Y and then by the first about Z: at 90 it goes
    // straight up.
    let [round, height] = l.rotation.map(|d| (d as f32).to_radians());
    let to_light = -Vec3::new(round.cos() * height.cos(), -round.sin() * height.cos(), height.sin());
    let [near, far] = fog_ends(l.fog_near, l.fog_far);
    let fog = (far > near).then(|| Fog {
        color: rgb(l.fog_near_color),
        far_color: rgb(l.fog_far_color),
        near,
        far,
        power: if l.power > 0.0 { l.power } else { 1.0 },
        max: if l.fog_max > 0.0 { l.fog_max.min(1.0) } else { 1.0 },
    });
    Light { to_light, light: rgb(l.directional) * l.fade.max(0.0), ambient: Ambient::of(std::array::from_fn(|i| rgb(l.sides[i]))), fog }
}

/// The lighting where the camera is: from room to room it goes over in a while, as in the CK.
#[derive(Clone, Copy, Debug, Default)]
pub struct RoomLight {
    cell: Option<openck_plugins::GlobalId>,
    now: Option<Lighting>,
    /// What it was, and when it began to change.
    from: Option<(Lighting, f64)>,
}

impl RoomLight {
    /// `fRoomLightingTransitionDuration` of the CK, in seconds.
    const TIME: f64 = 3.0;

    /// The lighting to be seen at the moment and whether it still changes.
    fn at(&mut self, cell: Option<openck_plugins::GlobalId>, light: Option<Lighting>, time: f64) -> (Option<Lighting>, bool) {
        if self.cell != cell || self.now.is_none() || light.is_none() {
            // Another cell is lit at once.
            *self = RoomLight { cell, now: light, from: None };
        } else if self.now != light {
            let seen = self.seen(time);
            (self.now, self.from) = (light, seen.map(|l| (l, time)));
        }
        if self.from.is_some_and(|f| time - f.1 >= Self::TIME) {
            self.from = None;
        }
        (self.seen(time), self.from.is_some())
    }

    fn seen(&self, time: f64) -> Option<Lighting> {
        let now = self.now?;
        Some(self.from.map_or(now, |(l, t)| l.mix(&now, ((time - t) / Self::TIME) as f32)))
    }
}

impl RenderWindow {
    /// The scene is an exterior, or there is none: a weather can be shown.
    pub fn outdoors(&self) -> bool {
        self.cells.iter().all(|c| c.grid.is_some())
    }

    /// The weather to show: of a window that asks for it, or of the open cell at the time of the day.
    fn moment(&self) -> Option<Moment<'_>> {
        if !self.outdoors() {
            return None;
        }
        if let Some(w) = &self.weather {
            // At the time of the day of the main toolbar, as in the CK, and not at the one its window edits.
            let climate = self.sky.as_ref().map_or(&self.climate, |s| &s.climate);
            return Some(Moment { look: &w.look, images: &w.images, climate, part: DayPart::at(self.hour, climate.times), hour: self.hour });
        }
        let s = self.sky.as_ref().filter(|_| self.show.sky)?;
        Some(Moment { look: &s.look, images: &s.images, climate: &s.climate, part: DayPart::at(self.hour, s.climate.times), hour: self.hour })
    }

    pub(super) fn screen(&self, rect: egui::Rect) -> Screen {
        Screen { rect, view_projection: self.camera.projection(rect.width() / rect.height(), self.reach()) * self.camera.view() }
    }

    /// How far from the camera's target the scene goes.
    fn reach(&self) -> f32 {
        let t = self.camera.target;
        let items = self.items.iter().map(|i| i.world.w_axis.truncate().distance_squared(t)).fold(0.0, f32::max).sqrt();
        let lands = self.cells.iter().filter_map(|c| c.grid);
        let lands = lands.map(|g| (corner(g) - self.origin + CELL * 0.5).truncate().distance(t.truncate()) + CELL).fold(0.0, f32::max);
        let lod = if self.show.lod { super::lod::FAR } else { 0.0 };
        items.max(lands).max(lod) + 2000.0
    }

    /// The square the shadows are seen in: before the camera, wider the farther it is from what it looks at.
    fn shaded(&self) -> (Vec3, f32) {
        let half = (self.camera.distance * 1.5).clamp(1500.0, 12_000.0);
        (self.camera.target + (self.camera.forward() * Vec3::new(1.0, 1.0, 0.0)) * half * 0.5, half)
    }

    pub(super) fn gizmo(&self, screen: &Screen) -> Option<Gizmo> {
        let (tool, from) = (self.tool?, self.chosen());
        let (_, last) = from.last()?;
        let axes = std::array::from_fn(|i| moves::axis((self.local || tool == Tool::Scale).then_some(last), i));
        let pivot = moves::pivot(&from) - self.origin;
        Gizmo::new(tool, screen, pivot, axes, self.camera.unit_at(pivot, screen.rect.height()))
    }

    pub(super) fn picture(&mut self, ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response, r: &mut Renderer, frame: &mut eframe::Frame) {
        let (mut draws, mut lines, mut over, mut lamps) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let alone = self.nav_only();
        for c in &self.cells {
            let Some(grid) = c.grid else { continue };
            let at = corner(grid) - self.origin;
            if let Some(g) = self.ground.get(&c.form).filter(|_| self.show.land && !alone) {
                draws.push(Draw::new(g.model, Mat4::from_translation(at)));
            }
            if let Some(l) = c.land.as_ref().filter(|_| self.show.borders) {
                push_border(&mut lines, l, at, BORDER);
            }
            if let Some(z) = c.water.filter(|_| self.show.water && !alone) {
                if self.water.is_none() {
                    self.water = r.make(&made::water()).ok();
                }
                if let Some(model) = self.water {
                    draws.push(Draw { water: c.water_look.clone(), ..Draw::new(model, Mat4::from_translation(at + Vec3::Z * z)) });
                }
            }
        }
        if !alone {
            self.push_lod(&mut draws);
            self.push_extra(&mut draws);
        }
        let eye: [f32; 3] = (self.camera.eye() + self.origin).into();
        let interior = self.cells.iter().find(|c| c.grid.is_none());
        let rooms = interior.and_then(|c| c.rooms.as_ref());
        // The room the camera is in goes before the cell.
        let inside = rooms.and_then(|r| r.light_at(eye)).or(interior.and_then(|c| c.light.as_ref())).copied();
        let (inside, changes) = self.room_light.at(interior.map(|c| c.form), inside, ui.input(|i| i.time));
        if changes {
            ui.ctx().request_repaint();
        }
        let inside = inside.as_ref();
        let radii = crate::reference::test_radii(ui.ctx());
        let mut faces = Vec::new();
        for it in &self.items {
            let at = it.world.w_axis.truncate();
            if let Some(l) = it.light.filter(|_| inside.is_some() && !self.show.bright) {
                let own = l.swing.filter(|_| self.show.animate).map_or(1.0, |w| w.at(self.clock, it.form.0));
                let color = Vec3::from(l.color.map(f32::from)) / 255.0 * l.fade * own;
                lamps.push(Lamp { at, radius: l.radius, color });
            }
            if alone || !self.visible(it) {
                continue;
            }
            let selected = self.selection.contains(&it.form);
            if let Some(l) = it.light.filter(|_| selected || self.show.radii) {
                let [x, y, z] = l.color;
                push_sphere(&mut lines, &Mat4::from_translation(at), Vec3::splat(l.radius), [x, y, z, 255]);
            }
            if let Some(x) = radii.get(&it.form) {
                // A part of the object in the CK: it is scaled with it.
                push_ball(&mut faces, &it.world, *x, TEST);
            }
            if let Some(p) = it.primitive {
                let [x, y, z] = p.color.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8);
                let color = [x, y, z, 255];
                push_primitive(&mut lines, &it.world, p.shape, p.half.into(), color);
            } else {
                let fade = if self.veiled.contains_key(&it.form) { VEIL } else { 1.0 };
                match Self::model_of(it, r) {
                    _ if self.body_of(it).is_some() => {
                        let b = self.body_of(it).unwrap();
                        draws.extend(b.parts.iter().map(|m| Draw { fade, ..Draw::new(*m, b.world(it)) }));
                    }
                    Some(model) => {
                        draws.push(Draw { fade, water: it.water.clone(), ..Draw::new(model, it.world) });
                    }
                    None => push_box(&mut lines, &it.world, it.bounds, BOX),
                }
            }
            if selected {
                let color = if self.primary() == Some(it.form) { LAST } else { SELECTED };
                push_box(&mut over, &it.world, self.box_of(it, r), color);
            }
        }

        if self.show.grid && self.camera.ortho {
            let c = &self.camera;
            let one = c.unit_at(c.target, rect.height()) * 0.5;
            push_grid(&mut lines, self.snap.grid, c.target, self.origin, [c.right(), c.up(), c.forward()], [rect.width() * one, rect.height() * one], GRID);
        }
        self.push_brush(&mut over);
        self.push_new(&mut over);
        self.push_flows(&mut lines);
        self.push_navmeshes(&mut faces, &mut lines, &mut over);
        let moment = self.moment();
        // Bright lights are plain ones; the window of a weather is asked for its own.
        let lit = moment.as_ref().filter(|_| self.weather.is_some() || !self.show.bright);
        let mut l = match lit {
            Some(m) => m.light(),
            None => light(inside.filter(|_| !self.show.bright)),
        };
        // The fog also in a bright picture.
        let fog = moment.as_ref().map_or_else(|| light(inside), Moment::light).fog.filter(|_| if moment.is_some() { self.show.fog } else { self.show.fog_inside });
        let place = match &moment {
            // A cell's own is only for the inside.
            Some(m) => m.image(),
            None => rooms.and_then(|r| r.at(eye)).or(interior.and_then(|c| c.image)),
        };
        // ⚠ The game is given the target by a script: here it is the reference chosen last.
        let target = self.primary().and_then(|g| self.item(g)).map(|it| {
            let at = it.world.w_axis.truncate();
            // The shader measures along the camera's axis.
            let depth = (at - self.camera.eye()).dot(self.camera.forward()).max(0.0);
            let c = self.screen(rect).view_projection * at.extend(1.0);
            ((c.w > 1e-3).then(|| [c.x / c.w * 0.5 + 0.5, c.y / c.w * 0.5 + 0.5]), depth)
        });
        let effect = self.effect.map(|a| a.aimed(target));
        let seen = Seen::new(place.filter(|_| self.show.image && !self.show.bright), effect.as_ref());
        let sky = moment.as_ref().map(|m| m.sky(seen.glow));
        let mut background = match (inside, &moment) {
            (_, Some(m)) => m.color(sky_color::FOG_FAR).map(|x| x * BEHIND),
            _ => SKY.map(|x| x * BEHIND),
        };
        l.light *= seen.sunlight;
        if inside.is_none() {
            background = background.map(|c| c * seen.glow.times);
        }
        let rain = moment.as_ref().filter(|_| self.show.rain && !alone).and_then(|m| m.rain(l.ambient.even + l.light * 0.5));
        if rain.is_some() {
            // As often as the timer of the CK's window.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        // The sun and what stands under it: only in the open, and not where everything is lit alike.
        let shadows = lit.filter(|_| self.show.shadows && !alone).map(|_| self.shaded());
        let c = &self.camera;
        let screen = self.screen(rect);
        let v = View {
            view: c.view(),
            projection: c.projection(rect.width() / rect.height(), self.reach()),
            eye: c.eye(),
            to_light: l.to_light,
            light: l.light,
            ambient: l.ambient,
            fog,
            lamps: &lamps,
            faces: &faces,
            through: self.nav_mode() && self.nav_through(),
            lines: &lines,
            over: &over,
            background,
            sky: sky.as_ref(),
            wireframe: self.show.wireframe,
            bare: !self.show.leaves,
            effect: Some(seen.picture),
            // After a rest the first frame is not as long as the rest was.
            step: ui.input(|i| i.stable_dt).min(0.1),
            time: if rain.is_some() || self.show.animate { self.clock } else { 0.0 },
            shadows,
            rain: rain.as_ref(),
        };
        let size = (rect.size() * ui.ctx().pixels_per_point()).round();
        if self.target.is_none() {
            match r.target() {
                Ok(t) => {
                    let id = frame.register_native_glow_texture(t.texture);
                    self.target = Some((t, id));
                }
                Err(e) => {
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, e, egui::FontId::default(), RED);
                    return;
                }
            }
        }
        let gizmo = self.gizmo(&screen).filter(|_| !self.land_mode() && !self.nav_mode());
        let Some((target, id)) = self.target.as_mut() else { return };
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        // What comes into the scene while it is read is not a flash of light.
        if r.busy() {
            target.memory.close();
        }
        match r.draw(target, [size.x as u32, size.y as u32], &v, &draws) {
            // OpenGL's rows go up.
            Ok(()) => {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 1.0), egui::pos2(1.0, 0.0));
                painter.image(*id, rect, uv, Color32::WHITE);
                if target.memory.changes {
                    ui.ctx().request_repaint();
                }
            }
            Err(e) => {
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, e, egui::FontId::default(), RED);
            }
        }
        if let Some(g) = gizmo {
            let hot = resp.hover_pos().filter(|_| self.drag.is_none()).and_then(|p| g.hit(p));
            g.paint(&painter, hot);
        }
        if let (Some(Drag::Frame(a)), Some(b)) = (&self.drag, resp.interact_pointer_pos()) {
            let stroke = Stroke::new(1.0_f32, Color32::WHITE);
            painter.rect(egui::Rect::from_two_pos(*a, b), 0.0, Color32::from_white_alpha(24), stroke, StrokeKind::Inside);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A weather gives its colours, and its fog only if it has a depth.
    #[test]
    fn weathers() {
        let mut look = WeatherLook::of(&[]);
        for (which, v) in [(sky_color::SUNLIGHT, 0.3), (sky_color::FOG_NEAR, 0.4), (sky_color::FOG_FAR, 0.6)] {
            look.colors[which] = [[v; 3]; 4];
        }
        look.sides = [[[0.2; 3]; 6]; 4];
        look.fog = [10.0, 100.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0];
        let mut w = RenderWindow { weather: Some(Weather { look, images: [None; 4] }), hour: 8.0, ..Default::default() };
        let l = w.moment().unwrap().light();
        assert!(l.to_light.x > 0.0 && (l.light.x, l.ambient.slope) == (0.3, [Vec3::ZERO; 3]) && (l.ambient.even.x - 0.2).abs() < 1e-6);
        assert_eq!(l.fog.unwrap(), Fog { color: Vec3::splat(0.4), far_color: Vec3::splat(0.6), near: 10.0, far: 100.0, power: 0.5, max: 1.0 });
        w.hour = 17.0;
        assert!(w.moment().unwrap().light().to_light.x < 0.0);
        // By night the fog has a depth of its own, here none; the sun is down, the stars are out.
        w.hour = 0.0;
        let night = w.moment().unwrap();
        let sky = night.sky(Glow { times: 1.0, plus: 0.5 });
        assert!(night.light().fog.is_none() && sky.sun.is_none() && sky.stars.1 == 1.0 && sky.upper == [0.5; 3]);
        w.weather = None;
        assert!(w.moment().is_none());
    }

    /// From room to room the light changes in three seconds, also from the middle of a change; another cell is lit at once.
    #[test]
    fn light_of_the_rooms() {
        let lit = |x: f32| Some(Lighting { fog_far: x, ..Lighting::default() });
        let (one, two) = (Some(openck_plugins::GlobalId(1)), Some(openck_plugins::GlobalId(2)));
        let mut r = RoomLight::default();
        let mut at = |cell, light, time| {
            let (l, moving) = r.at(cell, light, time);
            (l.map(|l| l.fog_far), moving)
        };
        assert_eq!(at(one, lit(0.0), 10.0), (Some(0.0), false));
        assert_eq!(at(one, lit(300.0), 11.0), (Some(0.0), true));
        assert_eq!(at(one, lit(300.0), 12.5), (Some(150.0), true));
        assert_eq!(at(one, lit(0.0), 12.5), (Some(150.0), true));
        assert_eq!(at(one, lit(0.0), 14.0), (Some(75.0), true));
        assert_eq!(at(one, lit(0.0), 15.5), (Some(0.0), false));
        assert_eq!(at(two, lit(300.0), 15.6), (Some(300.0), false));
        assert_eq!(at(two, None, 15.7), (None, false));
    }

    /// Nothing changes the picture, a modifier alone does it by its own numbers, over an image space by both.
    #[test]
    fn image_spaces() {
        let focus = |x| Focus::new(x, 10.0, 5.0, 2);
        let none = Seen::new(None, None);
        assert!(none.picture == Effect::default() && none.sunlight == 1.0 && none.glow == Glow { times: 1.0, plus: 0.0 });
        let place = ImageSpace { hdr: [2.0, 7.0, 0.5, 3.0, 0.6, 0.9, 2.5, 0.25, 5.0], cinematic: [1.2, 1.1, 1.3], tint: [1.0, 0.0, 0.0, 0.5], focus: focus(0.4) };
        let of = Seen::new(Some(place), None);
        assert_eq!(of.picture.hdr, Some(Hdr { bloom: [7.0, 0.5, 3.0, 0.6], white: 0.9, eye: [2.0, 5.0] }));
        assert!(of.picture.tint == place.tint && of.sunlight == 2.5 && of.glow.plus == 0.25 && of.picture.focus == Some(place.focus));
        let mut a = Adapter {
            hdr: [[2.0, 1.0]; 8],
            cinematic: [[0.5, 0.0]; 3],
            tint: [0.0, 1.0, 0.0, 0.0],
            fade: [0.0; 4],
            blur: [0.0; 3],
            center: [0.5; 2],
            ramp: [0.0; 4],
            focus: focus(0.0),
            aims: [false; 2],
        };
        let both = Seen::new(Some(place), Some(&a));
        assert!(both.picture.hdr.unwrap().eye == [5.0, 5.0]);
        assert!(both.sunlight == 6.0 && both.glow.plus == 1.5 && both.picture.cinematic[0] == 0.6 && both.picture.hdr.unwrap().bloom[1] == 2.0);
        // The modifier has no tint and no focus of its own: those of the place stay.
        assert!(both.picture.tint == place.tint && both.picture.focus == Some(place.focus));
        a.tint[3] = 0.5;
        a.focus = focus(1.0);
        let both = Seen::new(Some(place), Some(&a)).picture;
        assert!(both.tint[3] == 0.75 && both.tint[1] > both.tint[0] && both.focus == Some(a.focus));
        // A target gives only what it is asked for, and one behind the camera has no place on the screen.
        let to = |aims, place| {
            let a = Adapter { aims, ..a }.aimed(Some((place, 70.0)));
            (a.center, a.focus.distance)
        };
        assert_eq!([to([false; 2], Some([0.1; 2])), to([true, false], Some([0.1; 2]))], [([0.5; 2], 10.0), ([0.1; 2], 10.0)]);
        assert_eq!([to([true; 2], None), to([false, true], Some([0.1; 2]))], [([0.5; 2], 70.0); 2]);
        assert_eq!(Adapter { aims: [true; 2], ..a }.aimed(None).focus, a.focus);
        let alone = Seen::new(None, Some(&a));
        assert!(alone.picture.hdr.is_none() && alone.sunlight == 3.0 && alone.picture.cinematic == [0.5; 3]);
    }

    #[test]
    fn lights() {
        assert!(light(None).fog.is_none() && light(None).to_light.z > 0.0);
        let l = Lighting {
            sides: [[0; 4], [0; 4], [0; 4], [0; 4], [51, 0, 0, 0], [153, 0, 0, 0], [0; 4]],
            directional: [255, 0, 0, 0],
            fade: 0.5,
            rotation: [0, 90],
            fog_far: 100.0,
            ..Default::default()
        };
        let r = light(Some(&l));
        assert!((r.to_light + Vec3::Z).length() < 1e-6);
        let to = |rotation| light(Some(&Lighting { rotation, ..l })).to_light;
        assert!((to([90, 0]) - Vec3::Y).length() < 1e-6 && (to([0, 270]) - Vec3::Z).length() < 1e-6 && (to([0, 0]) + Vec3::X).length() < 1e-6);
        // The light that goes down is seen on what looks up.
        assert_eq!(r.light.x, 0.5);
        assert!((r.ambient.even.x - 0.8 / 6.0).abs() < 1e-6 && (r.ambient.slope[2].x - 0.2).abs() < 1e-6 && r.ambient.slope[0] == Vec3::ZERO);
        let f = r.fog.unwrap();
        assert_eq!((f.near, f.far, f.power, f.max), (17.0, 100.0, 1.0, 1.0));
        // A place without distances has its fog too far to be seen.
        assert_eq!(light(Some(&Lighting::default())).fog.map(|f| f.far), Some(FARTHEST_FOG));
        assert_eq!((fog_ends(500.0, 100.0), fog_ends(-1.0, 200.0), fog_ends(100.0, 1e6)), ([17.0, 100.0], [34.0, 200.0], [100.0, FARTHEST_FOG]));
    }
}
