//! The Heightmap Editor (docs/ck/heightmap.md): the heights of 64 × 64 cells of a world as a coloured map with brushes,
//! noise and erosion. The map is edited apart from the plugin and written with "Save to plugin", as in the CK.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, Color32, ColorImage, Key, PointerButton, Pos2, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, Vec2};
use openck_plugins::GlobalId;
use openck_session::heightmap::{Area, Dab, Erosion, HeightMap, MAP_CELLS, MAP_SHIFT, MAP_UNIT, MapOp, Noise, NoiseMode, Piece, Shape};
use openck_session::{LandWorld, Session};

use crate::commands::{HEIGHT, HeightAct};
use crate::height_solid::Solid;
use crate::i18n::tl;
use crate::toolbar::{Icons, Strip};

type Scheme = [(f32, [f32; 3]); 10];

/// Points from cell to cell.
const STEP: f32 = 32.0;
/// The CK's colours (rColorScheme0–9) and the map values they are for (iColorSchemeHeight0–9).
const COLORS: Scheme = [
    (0.0, [0.0, 0.0, 0.0]),
    (4096.0, [0.0, 0.0, 128.0]),
    (8192.0, [0.0, 255.0, 255.0]),
    (16384.0, [128.0, 0.0, 0.0]),
    (24576.0, [255.0, 255.0, 0.0]),
    (32768.0, [255.0, 0.0, 0.0]),
    (40960.0, [255.0, 128.0, 192.0]),
    (49152.0, [128.0, 0.0, 128.0]),
    (57344.0, [102.0, 255.0, 51.0]),
    (65535.0, [128.0, 128.0, 128.0]),
];
/// rColorSchemeGrid and rColorSchemeBrush.
const GREEN: Color32 = Color32::from_rgb(0, 255, 0);
const CHOSEN: Color32 = Color32::from_rgb(255, 255, 255);
/// The intensity that takes a point the whole way at once.
const FULL: f32 = 4000.0;
/// How much undo may keep, in points.
const KEEP: usize = 64 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Raise,
    Smooth,
    Level,
    Noise,
    Erode,
    Smudge,
    /// To the height that was picked.
    Paint,
    /// Picks the height.
    Sample,
    Select,
    Lasso,
}

/// Those with a brush go first, in the order of the brushes. Erosion as a brush is ours.
const TOOLS: [(Tool, &str); 10] = [
    (Tool::Raise, "Raise and lower"),
    (Tool::Smooth, "Smooth heights"),
    (Tool::Level, "Level heights"),
    (Tool::Noise, "Noise brush"),
    (Tool::Erode, "Erosion brush"),
    (Tool::Smudge, "Smudge Terrain"),
    (Tool::Paint, "Paint Terrain"),
    (Tool::Sample, "Sample Terrain Height"),
    (Tool::Select, "Selection"),
    (Tool::Lasso, "Lasso"),
];

/// The keys of the CK: the tool, and whether it lowers.
const KEYS: [(Key, Tool, bool); 7] = [
    (Key::A, Tool::Level, false),
    (Key::S, Tool::Raise, false),
    (Key::D, Tool::Raise, true),
    (Key::F, Tool::Smooth, false),
    (Key::G, Tool::Noise, false),
    (Key::H, Tool::Smudge, false),
    (Key::B, Tool::Paint, false),
];

/// Every tool has a brush of its own, as in the CK.
#[derive(Clone, Copy)]
struct Brush {
    /// Points.
    size: f32,
    intensity: f32,
    /// Percent.
    falloff: f32,
}

struct Live {
    old: Vec<f32>,
    button: PointerButton,
    last: [f32; 2],
}

/// An erosion in a thread of its own.
struct Job {
    area: Area,
    total: u32,
    done: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    result: Receiver<Vec<f32>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct HeightOut {
    pub changed: bool,
    pub status: Option<String>,
    pub error: Option<String>,
}

pub struct HeightWin {
    pub open: bool,
    /// The pointer is over the map: undo is for it.
    pub hot: bool,
    /// The world to begin with.
    wanted: String,
    worlds: Vec<LandWorld>,
    world: usize,
    corner: [i32; 2],
    map: Option<HeightMap>,
    /// The map is not as in the plugin.
    pub edited: bool,
    /// The generation of the session the map was read at.
    read: Option<u64>,
    picture: Option<TextureHandle>,
    /// To be drawn again.
    stale: Option<Area>,
    overview: Option<(TextureHandle, [i32; 2])>,
    show_overview: bool,
    overlay: Option<TextureHandle>,
    /// Screen points in a point of the map; 0 to fit.
    zoom: f32,
    /// The point of the map in the middle.
    middle: Vec2,
    tool: Tool,
    /// The left button lowers and the right one raises.
    lower: bool,
    brushes: [Brush; 7],
    /// The height that was picked.
    level: f32,
    /// The height a stroke of «Flatten» began at.
    flat: f32,
    noise: Noise,
    random_seed: bool,
    erosion: Erosion,
    /// What the tools and the buttons act on; `None`: everything.
    chosen: Option<Shape>,
    /// Everything but what is chosen.
    inverted: bool,
    piece: Option<Piece>,
    /// Clicks put the copied piece.
    laying: bool,
    solid: Solid,
    scheme: Scheme,
    /// Asking whether to delete the cells.
    deleting: bool,
    live: Option<Live>,
    job: Option<Job>,
    undo: Vec<(Area, Vec<f32>)>,
    redo: Vec<(Area, Vec<f32>)>,
    grid: bool,
    relief: bool,
    mask: bool,
    show_overlay: bool,
    /// Percent.
    alpha: f32,
    shift: i32,
}

/// The colour of a map value: between two marks, what is between their colours.
fn color(scheme: &Scheme, value: f32) -> [f32; 3] {
    let v = value.clamp(scheme[0].0, scheme[9].0);
    let i = scheme[1..9].iter().take_while(|c| c.0 <= v).count();
    let ((from, a), (to, b)) = (scheme[i], scheme[i + 1]);
    let t = if to > from { (v - from) / (to - from) } else { 0.0 };
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

/// The seed of the clock.
fn seed() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| (d.as_millis() % 100_000) as u32)
}

impl HeightWin {
    /// `world` is an Editor ID; without it the largest world is opened.
    pub fn new(world: &str) -> HeightWin {
        let brush = Brush { size: 25.0, intensity: 800.0, falloff: 50.0 };
        HeightWin {
            open: true,
            hot: false,
            wanted: world.to_string(),
            worlds: Vec::new(),
            world: 0,
            corner: [-(MAP_CELLS as i32) / 2; 2],
            map: None,
            edited: false,
            read: None,
            picture: None,
            stale: None,
            overview: None,
            show_overview: false,
            overlay: None,
            zoom: 0.0,
            middle: Vec2::ZERO,
            tool: Tool::Raise,
            lower: false,
            brushes: [brush; 7],
            level: 0.0,
            flat: 0.0,
            noise: Noise { frequency: 16.0, amplitude: 4000.0, base: 0.0, persistence: 0.5, octaves: 8, seed: 1, mode: NoiseMode::Replace },
            random_seed: false,
            erosion: Erosion { iterations: 10, rate: 50.0, sediment: 50.0, smoothing: 50.0 },
            chosen: None,
            inverted: false,
            piece: None,
            laying: false,
            solid: Solid::default(),
            scheme: COLORS,
            deleting: false,
            live: None,
            job: None,
            undo: Vec::new(),
            redo: Vec::new(),
            grid: true,
            relief: true,
            mask: false,
            show_overlay: true,
            alpha: 50.0,
            shift: MAP_SHIFT,
        }
    }

    pub fn title(&self) -> String {
        let world = self.worlds.get(self.world).map_or("", |w| &w.edid);
        format!("{} {world}{}", tl("Heightmap Editor"), if self.edited { " *" } else { "" })
    }

    /// The session has moved on by this window's own edit: the map is what it holds.
    pub fn follow(&mut self, generation: u64) {
        self.read = Some(generation);
        self.overview = None;
    }

    pub fn turn(&mut self, redo: bool) {
        if self.live.is_some() || self.job.is_some() {
            return;
        }
        let Some(map) = &mut self.map else { return };
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some((area, z)) = from.pop() else { return };
        to.push((area, map.copy(area)));
        map.paste(area, &z);
        self.touch(area);
        self.edited = self.map.as_ref().is_some_and(|m| m.is_changed());
    }

    /// Choose a part of the map; `None`: everything.
    fn choose(&mut self, shape: Option<Shape>) {
        self.chosen = shape;
        self.rechoose();
    }

    fn rechoose(&mut self) {
        if let Some(m) = &mut self.map {
            m.choose(self.chosen.as_ref(), self.inverted);
        }
        self.solid.focus = None;
    }

    fn copy(&mut self) {
        self.piece = self.map.as_ref().and_then(|m| m.take());
        self.laying = self.piece.is_some();
    }

    /// Put the copied piece with its middle at a point; one undo step.
    fn lay(&mut self, at: [usize; 2]) {
        let (Some(m), Some(p)) = (&mut self.map, &self.piece) else { return };
        let old = m.heights().to_vec();
        m.lay(at, p);
        self.commit(&old);
    }

    fn touch(&mut self, a: Area) {
        self.solid.stale();
        self.stale = Some(self.stale.map_or(a, |s| s.join(a)));
    }

    /// Make an undo step of what differs from `old`.
    fn commit(&mut self, old: &[f32]) {
        let Some(map) = &self.map else { return };
        let Some(area) = map.differs(old) else { return };
        let side = map.side();
        let [w, _] = area.size();
        let was = (area.from[1]..=area.to[1]).flat_map(|r| &old[r * side + area.from[0]..][..w]).copied().collect();
        self.redo.clear();
        self.undo.push((area, was));
        let mut kept = 0;
        let fits = self.undo.iter().rev().take_while(|(_, z)| {
            kept += z.len();
            kept <= KEEP
        });
        // The last step stays whatever its size.
        let drop = self.undo.len() - fits.count().max(1);
        self.undo.drain(..drop);
        self.edited = map.is_changed();
        self.touch(area);
    }

    /// The heights a tool may change.
    fn keep(&self) -> (f32, f32) {
        // Between the first and the last colour; where they have not been moved, there is no end.
        let z = |v: f32| (v - self.shift as f32) * MAP_UNIT;
        let (low, high) = (self.scheme[0].0, self.scheme[9].0);
        (if low <= 0.0 { f32::NEG_INFINITY } else { z(low) }, if high >= 65535.0 { f32::INFINITY } else { z(high) })
    }

    fn read(&mut self, s: &mut Session, generation: u64) -> Result<(), String> {
        self.read = Some(generation);
        let form = self.worlds.get(self.world).map(|w| w.form);
        self.worlds = s.land_worlds().map_err(|e| e.to_string())?;
        self.overview = None;
        let same = |g: GlobalId| self.worlds.iter().position(|w| w.form == g);
        let wanted = std::mem::take(&mut self.wanted);
        let named = self.worlds.iter().position(|w| !wanted.is_empty() && w.edid.eq_ignore_ascii_case(&wanted));
        let largest = || (0..self.worlds.len()).max_by_key(|&i| (self.worlds[i].cells.len(), std::cmp::Reverse(i)));
        let kept = form.and_then(same);
        let Some(world) = kept.or(named).or_else(largest) else { return Err(tl("no landscape").into()) };
        self.world = world;
        if kept.is_none() {
            self.center();
        }
        self.load(s)
    }

    /// Put the map over the middle of the world's landscape.
    fn center(&mut self) {
        let half = MAP_CELLS as i32 / 2;
        self.corner = [-half; 2];
        if let Some([a, b]) = self.worlds[self.world].bounds
            && (0..2).any(|i| a[i] < -half || b[i] >= half)
            && (0..2).all(|i| b[i] - a[i] < MAP_CELLS as i32)
        {
            self.corner = [0, 1].map(|i| (a[i] + b[i] + 1).div_euclid(2) - half);
        }
        self.zoom = 0.0;
    }

    fn load(&mut self, s: &mut Session) -> Result<(), String> {
        (self.live, self.job, self.edited) = (None, None, false);
        self.undo.clear();
        self.redo.clear();
        self.map = None;
        (self.chosen, self.laying, self.deleting) = (None, false, false);
        let map = s.height_map(self.worlds[self.world].form, self.corner, MAP_CELLS).map_err(|e| e.to_string())?;
        // The sea of the game is below the CK's shift and would be all black.
        let low = map.heights().iter().copied().fold(0.0, f32::min);
        self.shift = MAP_SHIFT.max((-low / MAP_UNIT / 1024.0).ceil() as i32 * 1024);
        self.touch(map.whole());
        self.map = Some(map);
        Ok(())
    }

    /// A piece of the picture; its first row is the north one.
    fn paint(&self, map: &HeightMap, a: Area) -> ColorImage {
        let [w, h] = a.size();
        let last = map.side() - 1;
        let keep = self.keep();
        let mut pixels = Vec::with_capacity(w * h);
        for r in (a.from[1]..=a.to[1]).rev() {
            for c in a.from[0]..=a.to[0] {
                let z = map.z(c, r);
                let mut rgb = color(&self.scheme, z / MAP_UNIT + self.shift as f32);
                let mut k = 1.0;
                if self.relief {
                    // The light is from the north-west.
                    let x = map.z((c + 1).min(last), r) - map.z(c.saturating_sub(1), r);
                    let y = map.z(c, r.saturating_sub(1)) - map.z(c, (r + 1).min(last));
                    k += ((x + y) / 1024.0).clamp(-0.45, 0.45);
                    // Black shows no shades.
                    rgb = rgb.map(|v| v.max(24.0));
                }
                if z < keep.0 || z > keep.1 {
                    k *= 0.25;
                }
                let cell = |v: usize| (v / STEP as usize).min(map.cells() - 1);
                if !map.has_land(cell(c), cell(r)) {
                    k *= 0.5;
                }
                let [r, g, b] = rgb.map(|v| (v * k).clamp(0.0, 255.0) as u8);
                pixels.push(Color32::from_rgb(r, g, b));
            }
        }
        ColorImage { size: [w, h], pixels }
    }

    fn update_picture(&mut self, ctx: &egui::Context) {
        let Some(mut a) = self.stale.take() else { return };
        let Some(map) = &self.map else { return };
        let options = TextureOptions { magnification: egui::TextureFilter::Nearest, ..TextureOptions::LINEAR };
        let last = map.side() - 1;
        // The shades look at the neighbours.
        a = Area { from: a.from.map(|v| v.saturating_sub(1)), to: a.to.map(|v| (v + 1).min(last)) };
        match &self.picture {
            Some(_) if a != map.whole() => {
                let image = self.paint(map, a);
                self.picture.as_mut().unwrap().set_partial([a.from[0], last - a.to[1]], image, options);
            }
            _ => {
                let image = self.paint(map, map.whole());
                self.picture = Some(ctx.load_texture("height", image, options));
            }
        }
    }

        fn generate(&mut self) {
        if self.random_seed {
            self.noise.seed = seed();
        }
        let keep = self.keep();
        let Some(map) = &mut self.map else { return };
        let old = map.heights().to_vec();
        map.generate(map.chosen(), &self.noise, keep);
        self.commit(&old);
    }

    fn erode(&mut self, ctx: &egui::Context) {
        let Some(map) = &self.map else { return };
        let area = map.chosen();
        let (mut z, e) = (map.copy(area), self.erosion);
        let (done, stop) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (send, result) = channel();
        let (d, st, ctx) = (done.clone(), stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            e.run(area.size(), &mut z, &st, &d);
            let _ = send.send(z);
            ctx.request_repaint();
        });
        self.job = Some(Job { area, total: e.iterations, done, stop, result });
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        match job.result.try_recv() {
            Ok(new) => {
                let (area, keep) = (job.area, self.keep());
                self.job = None;
                let Some(map) = &mut self.map else { return };
                let old = map.heights().to_vec();
                map.paste_free(area, &new, keep);
                self.commit(&old);
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => self.job = None,
        }
    }

    /// One frame of a stroke at a point of the map.
    fn stroke(&mut self, to: [f32; 2], from: [f32; 2], back: bool, dt: f32) {
        let Some(at) = self.brush() else { return };
        let (b, keep) = (self.brushes[at], self.keep());
        let Some(map) = &mut self.map else { return };
        let way = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let steps = (way / (b.size * 0.25).max(0.5)).ceil().clamp(1.0, 64.0);
        let part = dt / steps;
        // How much of the way the soft tools go: all of it in a tenth of a second at the full intensity.
        let k = (b.intensity / FULL * part * 10.0).clamp(0.0, 1.0);
        let sign = if back { -1.0 } else { 1.0 };
        let mut touched: Option<Area> = None;
        for i in 1..=steps as usize {
            let t = i as f32 / steps;
            let center = [0, 1].map(|a| from[a] + (to[a] - from[a]) * t);
            let d = Dab { center, radius: b.size.max(0.75), falloff: b.falloff / 100.0 };
            let area = match self.tool {
                Tool::Raise => map.dab(&d, MapOp::Raise(sign * b.intensity * part), keep),
                Tool::Smooth => map.dab(&d, MapOp::Smooth(k), keep),
                // All the way at once, whatever the intensity, as in the CK.
                Tool::Level => map.dab(&d, MapOp::Level(self.flat, 1.0), keep),
                Tool::Paint => map.dab(&d, MapOp::Level(self.level, 1.0), keep),
                Tool::Smudge => map.dab(&d, MapOp::Smudge(k), keep),
                Tool::Noise => {
                    // Replacing is for the button: a brush only adds.
                    let mode = if self.noise.mode == NoiseMode::Subtract { NoiseMode::Subtract } else { NoiseMode::Add };
                    map.dab(&d, MapOp::Noise(Noise { mode, ..self.noise }, sign * k), keep)
                }
                Tool::Erode => {
                    // An empty touch tells the area.
                    let area = map.dab(&d, MapOp::Raise(0.0), keep);
                    if let Some(a) = area {
                        let was = map.copy(a);
                        let mut z = was.clone();
                        Erosion { iterations: 1, ..self.erosion }.run(a.size(), &mut z, &AtomicBool::new(false), &AtomicU32::new(0));
                        let [w, _] = a.size();
                        for (i, z) in z.iter_mut().enumerate() {
                            let o = was[i];
                            let weight = d.weight(a.from[0] + i % w, a.from[1] + i / w);
                            *z = o + (*z - o) * weight * (k * 4.0).min(1.0);
                        }
                        map.paste_free(a, &z, keep);
                    }
                    area
                }
                Tool::Select | Tool::Lasso | Tool::Sample => None,
            };
            touched = match (touched, area) {
                (Some(a), Some(b)) => Some(a.join(b)),
                (a, b) => a.or(b),
            };
        }
        if let Some(a) = touched {
            self.touch(a);
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &mut Session, icons: &mut Icons, generation: u64) -> HeightOut {
        let mut out = HeightOut::default();
        // Edits elsewhere: a map without changes of its own is read again.
        if self.read != Some(generation) && !self.edited && self.live.is_none() && self.job.is_none() {
            out.error = self.read(s, generation).err();
        }
        let ctx = ui.ctx().clone();
        self.poll_job(&ctx);
        let whole = ui.available_rect_before_wrap();
        egui::SidePanel::left("height_settings").resizable(false).exact_width(262.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.settings(ui, s, icons, &mut out));
        });
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| self.canvas(ui));
        if self.solid.open
            && let Some(map) = &self.map
        {
            let (scheme, shift) = (self.scheme, self.shift as f32);
            let mut open = true;
            egui::Window::new(tl("Preview Terrain")).id(egui::Id::new("height_solid")).open(&mut open).default_size([640.0, 480.0]).show(&ctx, |ui| {
                self.solid.show(ui, map, |z| color(&scheme, z / MAP_UNIT + shift), tl("Height scale"));
            });
            self.solid.open = open;
        }
        // The panels do not tell the window how large they are.
        ui.expand_to_include_rect(whole);
        out
    }

    /// Whether a button of the toolbar can be pressed and whether it is down.
    fn state(&self, a: HeightAct) -> (bool, Option<bool>) {
        let free = self.map.is_some() && self.live.is_none() && self.job.is_none();
        let tool = |t| (true, Some(self.tool == t));
        match a {
            HeightAct::Save => (free && self.edited, None),
            HeightAct::Undo => (free && !self.undo.is_empty(), None),
            HeightAct::Grid => (true, Some(self.grid)),
            HeightAct::Mask => (true, Some(self.mask)),
            HeightAct::Select => tool(Tool::Select),
            HeightAct::Flatten => tool(Tool::Level),
            HeightAct::Raise => (true, Some(self.tool == Tool::Raise && !self.lower)),
            HeightAct::Lower => (true, Some(self.tool == Tool::Raise && self.lower)),
            HeightAct::Smooth => tool(Tool::Smooth),
            HeightAct::Noise => tool(Tool::Noise),
            HeightAct::Overview => (true, Some(self.show_overview)),
            HeightAct::Lasso => tool(Tool::Lasso),
            HeightAct::Smudge => tool(Tool::Smudge),
            HeightAct::Solid => (self.map.is_some(), Some(self.solid.open)),
            HeightAct::Paint => tool(Tool::Paint),
            HeightAct::Sample => tool(Tool::Sample),
        }
    }

    fn command(&mut self, a: HeightAct, s: &mut Session, out: &mut HeightOut) {
        match a {
            HeightAct::Save => self.save(s, out),
            HeightAct::Undo => self.turn(false),
            HeightAct::Grid => self.grid = !self.grid,
            HeightAct::Mask => self.mask = !self.mask,
            HeightAct::Select => self.pick(Tool::Select, false),
            HeightAct::Flatten => self.pick(Tool::Level, false),
            HeightAct::Raise => self.pick(Tool::Raise, false),
            HeightAct::Lower => self.pick(Tool::Raise, true),
            HeightAct::Smooth => self.pick(Tool::Smooth, false),
            HeightAct::Noise => self.pick(Tool::Noise, false),
            HeightAct::Overview => self.show_overview = !self.show_overview,
            HeightAct::Lasso => self.pick(Tool::Lasso, false),
            HeightAct::Smudge => self.pick(Tool::Smudge, false),
            HeightAct::Solid => self.solid.open = !self.solid.open,
            HeightAct::Paint => self.pick(Tool::Paint, false),
            HeightAct::Sample => self.pick(Tool::Sample, false),
        }
    }

    fn pick(&mut self, tool: Tool, lower: bool) {
        (self.tool, self.lower, self.laying) = (tool, lower, false);
    }

    fn settings(&mut self, ui: &mut egui::Ui, s: &mut Session, icons: &mut Icons, out: &mut HeightOut) {
        if let Some(a) = ui.horizontal_wrapped(|ui| icons.bar(ui, Strip::Heightmap, HEIGHT, |a| self.state(a))).inner {
            self.command(a, s, out);
        }
        ui.separator();
        let free = self.live.is_none() && self.job.is_none();
        ui.add_enabled_ui(free && !self.edited, |ui| {
            let mut to = self.world;
            ui.horizontal(|ui| {
                ui.label(tl("World"));
                let name = self.worlds.get(to).map_or("", |w| &w.edid);
                egui::ComboBox::from_id_salt("height_world").selected_text(name).width(190.0).show_ui(ui, |ui| {
                    for (i, w) in self.worlds.iter().enumerate() {
                        ui.selectable_value(&mut to, i, format!("{} ({})", w.edid, w.cells.len()));
                    }
                });
            });
            if to != self.world {
                self.world = to;
                self.overview = None;
                self.center();
                out.error = self.load(s).err();
            }
            let shown = egui::CollapsingHeader::new(tl("Overview")).open(Some(self.show_overview)).show(ui, |ui| {
                if let Some(corner) = self.overview(ui) {
                    self.corner = corner;
                    out.error = self.load(s).err();
                }
            });
            if shown.header_response.clicked() {
                self.show_overview = !self.show_overview;
            }
        });
        if self.edited {
            ui.label(RichText::new(tl("Save or reload the map before going to another place")).weak().small());
        }
        ui.add_enabled_ui(free && self.map.is_some(), |ui| {
            ui.horizontal(|ui| {
                if ui.add_enabled(self.edited, egui::Button::new(tl("Save to plugin"))).clicked() {
                    self.save(s, out);
                }
                if ui.add_enabled(self.edited, egui::Button::new(tl("Reload the map"))).clicked()
                    && let Some(m) = &mut self.map
                {
                    let old = m.heights().to_vec();
                    m.reload();
                    self.commit(&old);
                }
            });
            ui.horizontal(|ui| {
                let folder = s.height_folder().join("Q1.raw … Q4.raw").display().to_string();
                if ui.button(tl("Import RAW")).on_hover_text(&folder).clicked()
                    && let Some(m) = &mut self.map
                {
                    let old = m.heights().to_vec();
                    match s.height_import(m, self.shift) {
                        Ok(0) => out.error = Some(tl("No Q1.raw–Q4.raw in Data\\HeightField").into()),
                        Ok(n) => out.status = Some(format!("{}: {n}", tl("RAW files read"))),
                        Err(e) => out.error = Some(e.to_string()),
                    }
                    self.commit(&old);
                }
                if ui.button(tl("Export RAW")).on_hover_text(&folder).clicked()
                    && let Some(m) = &self.map
                {
                    match s.height_export(m, self.shift) {
                        Ok(()) => out.status = Some(format!("{}: {}", tl("RAW files written"), s.height_folder().display())),
                        Err(e) => out.error = Some(e.to_string()),
                    }
                }
            });
        });
        ui.add_enabled_ui(free && !self.edited && self.map.is_some(), |ui| {
            if ui.button(tl("Delete the cells of the map…")).on_hover_text(tl("The cells the map shows are taken out of the active plugin with all that is in them")).clicked() {
                self.deleting = true;
            }
            if self.deleting {
                ui.label(tl("Take out of the plugin all the cells of the map with their landscape and references?"));
                ui.horizontal(|ui| {
                    if ui.button(tl("Delete")).clicked() {
                        self.delete_cells(s, out);
                    }
                    if ui.button(tl("Cancel")).clicked() {
                        self.deleting = false;
                    }
                });
            }
        });
        ui.separator();
        for (tool, label) in TOOLS {
            let keys: Vec<&str> = KEYS.iter().filter(|k| k.1 == tool).map(|k| k.0.name()).collect();
            let text = if keys.is_empty() { tl(label).to_string() } else { format!("{} ({})", tl(label), keys.join(", ")) };
            if ui.selectable_label(self.tool == tool, text).clicked() {
                self.pick(tool, false);
            }
        }
        let hint = match self.tool {
            Tool::Raise if self.lower => "Left button: down, right button: up",
            Tool::Raise => "Left button: up, right button: down",
            Tool::Level => "Left button: to the height of the first point",
            Tool::Paint => "Left button: to the picked height, right button: pick a height",
            Tool::Sample => "Left button: pick the height for «Paint Terrain»",
            Tool::Select => "Left button: choose, with Shift by cells; right button: choose nothing",
            Tool::Lasso => "Left button: draw round what to choose; right button: choose nothing",
            Tool::Noise => "Right button takes the noise away",
            _ => "Middle button: move the map, wheel: zoom",
        };
        ui.add(egui::Label::new(RichText::new(tl(hint)).weak().small()).wrap());
        ui.add_enabled_ui(free && self.chosen.is_some(), |ui| {
            ui.horizontal(|ui| {
                if ui.button(tl("Unselect")).clicked() {
                    self.choose(None);
                }
                if ui.checkbox(&mut self.inverted, tl("Invert Selection")).changed() {
                    self.rechoose();
                }
            });
        });
        ui.horizontal(|ui| {
            if ui.add_enabled(free && self.chosen.is_some(), egui::Button::new(tl("Copy"))).on_hover_text("Ctrl+C").clicked() {
                self.copy();
            }
            let paste = egui::Button::new(tl("Paste")).selected(self.laying);
            if ui.add_enabled(free && self.piece.is_some(), paste).on_hover_text("Ctrl+V").clicked() {
                self.laying = !self.laying;
            }
        });
        if self.laying {
            ui.add(egui::Label::new(RichText::new(tl("Left button: put the copied heights here, right button: enough")).weak().small()).wrap());
        }
        if self.tool == Tool::Sample {
            self.picked(ui);
        }
        let slider = |ui: &mut egui::Ui, label: &'static str, s: egui::Slider| {
            ui.label(tl(label));
            ui.spacing_mut().slider_width = 74.0;
            ui.add(s);
            ui.end_row();
        };
        if let Some(i) = self.brush() {
            egui::CollapsingHeader::new(tl("Brush Control")).default_open(true).show(ui, |ui| {
                if self.tool == Tool::Paint {
                    self.picked(ui);
                }
                let b = &mut self.brushes[i];
                egui::Grid::new("height_brush").num_columns(2).show(ui, |ui| {
                    slider(ui, "Brush size", egui::Slider::new(&mut b.size, 1.0..=300.0).fixed_decimals(0).logarithmic(true));
                    if !matches!(self.tool, Tool::Level | Tool::Paint) {
                        slider(ui, "Brush intensity", egui::Slider::new(&mut b.intensity, 1.0..=FULL).fixed_decimals(0).logarithmic(true));
                    }
                    slider(ui, "Brush falloff", egui::Slider::new(&mut b.falloff, 20.0..=100.0).fixed_decimals(0).suffix(" %"));
                });
            });
        }
        egui::CollapsingHeader::new(tl("Noise Parameters")).default_open(true).show(ui, |ui| {
            let n = &mut self.noise;
            egui::Grid::new("height_noise").num_columns(2).show(ui, |ui| {
                // The CK's slider is ten times as large.
                slider(ui, "Noise frequency", egui::Slider::new(&mut n.frequency, 0.1..=1000.0).fixed_decimals(1).logarithmic(true));
                slider(ui, "Noise amplitude", egui::Slider::new(&mut n.amplitude, 1.0..=64000.0).fixed_decimals(0).logarithmic(true));
                ui.label(tl("Base Offset"));
                ui.add(egui::DragValue::new(&mut n.base).speed(16.0).fixed_decimals(0));
                ui.end_row();
                let mut percent = n.persistence * 100.0;
                slider(ui, "Noise persistence", egui::Slider::new(&mut percent, 0.0..=100.0).fixed_decimals(0).suffix(" %"));
                n.persistence = percent / 100.0;
                slider(ui, "Noise octaves", egui::Slider::new(&mut n.octaves, 1..=16));
                ui.label(tl("Noise seed"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut n.seed));
                    if ui.button(tl("New Seed")).clicked() {
                        n.seed = seed();
                    }
                });
                ui.end_row();
            });
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in
                    [(NoiseMode::Replace, "Replace heights"), (NoiseMode::Add, "Additive"), (NoiseMode::Subtract, "Subtractive")]
                {
                    ui.radio_value(&mut n.mode, mode, tl(label));
                }
            });
            ui.checkbox(&mut self.random_seed, tl("Random Seed"));
            if ui.add_enabled(free && self.map.is_some(), egui::Button::new(tl("Generate!"))).on_hover_text(self.where_to()).clicked() {
                self.generate();
            }
        });
        egui::CollapsingHeader::new(tl("Erosion Settings")).default_open(true).show(ui, |ui| {
            let e = &mut self.erosion;
            egui::Grid::new("height_erosion").num_columns(2).show(ui, |ui| {
                slider(ui, "Erosion iterations", egui::Slider::new(&mut e.iterations, 1..=100));
                slider(ui, "Erosion Rate", egui::Slider::new(&mut e.rate, 1.0..=100.0).fixed_decimals(0));
                slider(ui, "Sedimentation", egui::Slider::new(&mut e.sediment, 1.0..=100.0).fixed_decimals(0));
                slider(ui, "Land Smoothing", egui::Slider::new(&mut e.smoothing, 0.0..=100.0).fixed_decimals(0));
            });
            match &self.job {
                Some(j) => {
                    let done = j.done.load(Ordering::Relaxed);
                    ui.add(egui::ProgressBar::new(done as f32 / j.total as f32).text(format!("{done} / {}", j.total)));
                    // What it has done by then stays.
                    if ui.button(tl("Stop erosion")).clicked() {
                        j.stop.store(true, Ordering::Relaxed);
                    }
                }
                None => {
                    if ui.add_enabled(free && self.map.is_some(), egui::Button::new(tl("Erode"))).on_hover_text(self.where_to()).clicked() {
                        self.erode(ui.ctx());
                    }
                }
            }
        });
        let shown = egui::CollapsingHeader::new(tl("Color Masking")).open(Some(self.mask)).show(ui, |ui| self.masking(ui));
        if shown.header_response.clicked() {
            self.mask = !self.mask;
        }
        egui::CollapsingHeader::new(tl("View")).id_salt("height_view").default_open(true).show(ui, |ui| {
            ui.checkbox(&mut self.grid, tl("Gridlines"));
            let mut redraw = ui.checkbox(&mut self.relief, tl("Relief shading")).changed();
            ui.horizontal(|ui| {
                ui.label(tl("Color shift"));
                redraw |= ui.add(egui::DragValue::new(&mut self.shift).speed(32.0).range(0..=32768)).on_hover_text(tl("The map value of height 0, also in RAW; iHeightMapEditorShift of the CK is 4096")).changed();
            });
            if redraw && let Some(a) = self.map.as_ref().map(|m| m.whole()) {
                self.touch(a);
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.show_overlay, tl("Show Overlay"));
                if ui.button(tl("Overlay picture…")).clicked()
                    && let Some(path) = rfd::FileDialog::new().add_filter("PNG", &["png"]).pick_file()
                {
                    match image::open(&path) {
                        Ok(i) => {
                            let i = i.to_rgba8();
                            let image = ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
                            self.overlay = Some(ui.ctx().load_texture("height_overlay", image, TextureOptions::LINEAR));
                        }
                        Err(e) => out.error = Some(format!("{}: {e}", path.display())),
                    }
                }
            });
            if self.overlay.is_some() {
                ui.add(egui::Slider::new(&mut self.alpha, 0.0..=100.0).fixed_decimals(0).suffix(" %").text(tl("Overlay Alpha")));
            }
        });
    }

    /// The height that was picked, with its colour.
    fn picked(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(tl("Target height"));
            ui.add(egui::DragValue::new(&mut self.level).speed(8.0).fixed_decimals(0));
            let [r, g, b] = color(&self.scheme, self.level / MAP_UNIT + self.shift as f32).map(|v| v as u8);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(24.0, 14.0), Sense::hover());
            ui.painter().rect_filled(rect, 2.0, Color32::from_rgb(r, g, b));
        });
    }

    /// The colours and the heights they are for: a mark is not above the next one. The tools do not touch what is below the
    /// first one and above the last one.
    fn masking(&mut self, ui: &mut egui::Ui) {
        let mut redraw = false;
        ui.add(egui::Label::new(RichText::new(tl("The tools do not touch heights below the first mark and above the last one")).weak().small()).wrap());
        egui::Grid::new("height_scheme").num_columns(3).show(ui, |ui| {
            for i in 0..self.scheme.len() {
                let low = if i == 0 { 0.0 } else { self.scheme[i - 1].0 };
                let high = self.scheme.get(i + 1).map_or(65535.0, |c| c.0);
                let (at, rgb) = &mut self.scheme[i];
                let mut c = rgb.map(|v| v as u8);
                if ui.color_edit_button_srgb(&mut c).changed() {
                    *rgb = c.map(f32::from);
                    redraw = true;
                }
                redraw |= ui.add(egui::DragValue::new(at).speed(32.0).range(low..=high).fixed_decimals(0)).changed();
                ui.label(RichText::new(format!("z = {:.0}", (*at - self.shift as f32) * MAP_UNIT)).weak());
                ui.end_row();
            }
        });
        if ui.add_enabled(self.scheme != COLORS, egui::Button::new(tl("Reset"))).clicked() {
            self.scheme = COLORS;
            redraw = true;
        }
        if redraw && let Some(a) = self.map.as_ref().map(|m| m.whole()) {
            self.touch(a);
        }
    }

    /// Which brush the tool has.
    fn brush(&self) -> Option<usize> {
        TOOLS.iter().position(|t| t.0 == self.tool).filter(|i| *i < self.brushes.len())
    }

    fn delete_cells(&mut self, s: &mut Session, out: &mut HeightOut) {
        self.deleting = false;
        match s.height_delete(self.worlds[self.world].form, self.corner, MAP_CELLS) {
            Ok(0) => out.status = Some(tl("The active plugin has none of these cells").into()),
            Ok(n) => {
                (out.changed, out.status) = (true, Some(format!("{}: {n}", tl("Cells taken out of the plugin"))));
                let world = self.worlds[self.world].form;
                match s.land_worlds() {
                    Ok(w) => {
                        self.world = w.iter().position(|w| w.form == world).unwrap_or(0);
                        self.worlds = w;
                        out.error = self.load(s).err();
                    }
                    Err(e) => out.error = Some(e.to_string()),
                }
            }
            Err(e) => out.error = Some(e.to_string()),
        }
    }

    fn where_to(&self) -> &'static str {
        tl("The erosion acts on the selected cells or on the whole map")
    }

    pub fn save(&mut self, s: &mut Session, out: &mut HeightOut) {
        let form = self.worlds[self.world].form;
        let Some(map) = &mut self.map else { return };
        let r = s.height_save(form, map);
        // It has been eased even if it was not written.
        self.edited = map.is_changed();
        let whole = map.whole();
        self.undo.clear();
        self.redo.clear();
        self.touch(whole);
        match r {
            Ok(d) if d.lands == 0 => out.status = Some(tl("Nothing has changed").into()),
            Ok(d) => {
                out.changed = true;
                let mut text = format!("{}: {} {}", tl("Map saved"), d.lands, tl("landscapes"));
                for (n, what) in [(d.cells, tl("new cells")), (d.eased, tl("points eased"))] {
                    if n > 0 {
                        text += &format!(", {n} {what}");
                    }
                }
                out.status = Some(text);
            }
            Err(e) => out.error = Some(e.to_string()),
        }
    }

    /// The whole world, a dot for a cell, with the frame of the map; a click moves it.
    fn overview(&mut self, ui: &mut egui::Ui) -> Option<[i32; 2]> {
        let w = self.worlds.get(self.world)?;
        let half = MAP_CELLS as i32 / 2;
        let [a, b] = w.bounds.unwrap_or([[-half; 2], [half - 1; 2]]);
        let a = [0, 1].map(|i| a[i].min(-half).min(self.corner[i]));
        let b = [0, 1].map(|i| b[i].max(half - 1).max(self.corner[i] + MAP_CELLS as i32 - 1));
        let size = [0, 1].map(|i| (b[i] - a[i] + 1) as usize);
        if self.overview.as_ref().is_none_or(|(t, from)| *from != a || t.size() != size) {
            let mut image = ColorImage::new(size, Color32::from_gray(30));
            for c in &w.cells {
                image[((c[0] - a[0]) as usize, (b[1] - c[1]) as usize)] = Color32::from_rgb(110, 150, 90);
            }
            self.overview = Some((ui.ctx().load_texture("height_overview", image, TextureOptions::NEAREST), a));
        }
        let k = 230.0 / size[0].max(size[1]) as f32;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(size[0] as f32, size[1] as f32) * k, Sense::click());
        let texture = self.overview.as_ref().unwrap().0.id();
        ui.painter().image(texture, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        let frame = |corner: [i32; 2]| {
            let at = Vec2::new((corner[0] - a[0]) as f32, (b[1] - corner[1] - MAP_CELLS as i32 + 1) as f32) * k;
            Rect::from_min_size(rect.min + at, Vec2::splat(MAP_CELLS as f32 * k))
        };
        ui.painter().rect_stroke(frame(self.corner), 0.0, Stroke::new(1.5_f32, GREEN), egui::StrokeKind::Inside);
        let p = resp.hover_pos()?;
        let d = (p - rect.min) / k;
        let under = [a[0] + d.x as i32, b[1] - d.y as i32];
        // To even cells: the pictures of the CK's quarters stay together.
        let to = under.map(|v| (v - half).div_euclid(8) * 8);
        ui.painter().rect_stroke(frame(to), 0.0, Stroke::new(1.0_f32, CHOSEN), egui::StrokeKind::Inside);
        let resp = resp.on_hover_text(format!("{}, {}", under[0], under[1]));
        (resp.clicked() && to != self.corner).then_some(to)
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        self.update_picture(ui.ctx());
        let bar = 20.0;
        let (rect, resp) = ui.allocate_exact_size((ui.available_size() - Vec2::new(0.0, bar)).max(Vec2::splat(32.0)), Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 0.0, Color32::from_gray(20));
        let (Some(side), Some(texture)) = (self.map.as_ref().map(|m| m.side()), self.picture.as_ref().map(|t| t.id())) else {
            self.hot = false;
            return;
        };
        let size = side as f32;
        if self.zoom <= 0.0 {
            self.zoom = rect.width().min(rect.height()) / size;
            self.middle = Vec2::splat(size * 0.5);
        }
        let hover = resp.hover_pos();
        self.hot = resp.contains_pointer() || self.live.is_some();
        // Wheel and the middle button.
        let (wheel, delta, typing) = (ui.input(|i| i.smooth_scroll_delta.y), ui.input(|i| i.pointer.delta()), ui.ctx().wants_keyboard_input());
        if let Some(p) = hover
            && wheel != 0.0
        {
            let old = self.zoom;
            self.zoom = (old * (wheel / 240.0).exp()).clamp(0.1, 32.0);
            // What is under the pointer stays there.
            let off = (p - rect.center()) * Vec2::new(1.0, -1.0);
            self.middle += off / old - off / self.zoom;
        }
        if resp.dragged_by(PointerButton::Middle) {
            self.middle -= delta * Vec2::new(1.0, -1.0) / self.zoom;
        }
        self.middle = self.middle.clamp(Vec2::ZERO, Vec2::splat(size));
        let (zoom, middle) = (self.zoom, self.middle);
        // A point of the map is a pixel of the picture: its middle is half of it further.
        let to_screen = |p: Vec2| rect.center() + (p + Vec2::splat(0.5) - middle) * Vec2::new(zoom, -zoom);
        let to_map = |p: Pos2| (p - rect.center()) * Vec2::new(1.0, -1.0) / zoom + middle - Vec2::splat(0.5);
        let whole = Rect::from_two_pos(to_screen(Vec2::splat(-0.5)), to_screen(Vec2::splat(size - 0.5)));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(texture, whole, uv, Color32::WHITE);
        if let Some(t) = self.overlay.as_ref().filter(|_| self.show_overlay) {
            painter.image(t.id(), whole, uv, Color32::from_white_alpha((self.alpha * 2.55) as u8));
        }
        let cells = side as i32 / STEP as i32;
        if self.grid {
            let every = [1, 2, 4, 8, 16, 32].into_iter().find(|n| *n as f32 * STEP * zoom >= 14.0).unwrap_or(32);
            for i in (0..=cells).step_by(every) {
                let v = i as f32 * STEP;
                let (a, b) = (to_screen(Vec2::new(v, 0.0)), to_screen(Vec2::new(0.0, v)));
                // The axes of the world are the strongest.
                let of = |corner: i32| Stroke::new(1.0_f32, GREEN.gamma_multiply(if corner + i == 0 { 0.9 } else { 0.25 }));
                painter.vline(a.x, whole.y_range(), of(self.corner[0]));
                painter.hline(whole.x_range(), b.y, of(self.corner[1]));
            }
        }
        match &self.chosen {
            Some(Shape::Rect([a, b])) => {
                let r = Rect::from_two_pos(to_screen(a.map(|v| v as f32).into()), to_screen(b.map(|v| v as f32).into()));
                painter.rect(r, 0.0, Color32::from_white_alpha(if self.inverted { 0 } else { 28 }), Stroke::new(2.0_f32, CHOSEN), egui::StrokeKind::Middle);
            }
            Some(Shape::Lasso(p)) => {
                let line = p.iter().map(|p| to_screen((*p).into())).collect();
                painter.add(egui::Shape::closed_line(line, Stroke::new(2.0_f32, CHOSEN)));
            }
            None => {}
        }

        let at = ui.input(|i| i.pointer.latest_pos()).map(to_map);
        self.act(ui, &resp, at);
        if let (Some(p), Some(piece), true) = (hover, &self.piece, self.laying) {
            let size = Vec2::new(piece.size[0] as f32, piece.size[1] as f32) * zoom;
            painter.rect_stroke(Rect::from_center_size(p, size), 0.0, Stroke::new(1.5_f32, GREEN), egui::StrokeKind::Middle);
        } else if let (Some(p), Some(i)) = (hover, self.brush()) {
            let b = &self.brushes[i];
            painter.circle_stroke(p, b.size * zoom, Stroke::new(1.5_f32, GREEN));
            // Where half of the strength is left.
            let d = Dab { center: [0.0; 2], radius: 1.0, falloff: b.falloff / 100.0 };
            let half = (0..100).map(|i| i as f32 / 100.0).find(|v| d.at(*v) < 0.5).unwrap_or(1.0);
            painter.circle_stroke(p, b.size * half * zoom, Stroke::new(1.0_f32, GREEN.gamma_multiply(0.5)));
        }
        if self.hot && !typing {
            let key = |key| ui.input(|i| i.modifiers.is_none() && i.key_pressed(key));
            for (k, tool, lower) in KEYS {
                if key(k) && self.live.is_none() {
                    self.pick(tool, lower);
                }
            }
            if key(Key::Space) {
                self.solid.open = !self.solid.open;
            }
            if key(Key::Z) && let Some(p) = at {
                self.solid.focus = Some([p.x, p.y]);
            }
            // The keys of copying come as events of their own.
            let (copy, paste) = ui.input(|i| (i.events.contains(&egui::Event::Copy), i.modifiers.command && i.key_pressed(Key::V) || i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))));
            if self.live.is_none() && self.job.is_none() {
                if copy && self.chosen.is_some() {
                    self.copy();
                }
                if paste && let Some(p) = at {
                    self.lay([p.x, p.y].map(|v| v.round().clamp(0.0, size - 1.0) as usize));
                }
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                match (self.live.take(), &self.job) {
                    (Some(l), _) => {
                        // The stroke is dropped.
                        if let Some(m) = &mut self.map {
                            let whole = m.whole();
                            m.paste(whole, &l.old);
                            self.touch(whole);
                        }
                    }
                    (None, Some(j)) => j.stop.store(true, Ordering::Relaxed),
                    _ if self.laying => self.laying = false,
                    _ => self.choose(None),
                }
            }
        }

        let mut text = tl("Middle button: move the map, wheel: zoom").to_string();
        if let (Some(p), Some(m)) = (hover.and(at), &self.map)
            && (0.0..size).contains(&p.x)
            && (0.0..size).contains(&p.y)
        {
            let (c, r) = (p.x.round().min(size - 1.0) as usize, p.y.round().min(size - 1.0) as usize);
            let cell = [c, r].map(|v| (v / STEP as usize).min(m.cells() - 1));
            text = format!("{}, {}   z = {:.0}", self.corner[0] + cell[0] as i32, self.corner[1] + cell[1] as i32, m.z(c, r));
            if !m.has_land(cell[0], cell[1]) {
                text += &format!("   {}", tl("no landscape"));
            }
        }
        ui.add_space(2.0);
        ui.label(RichText::new(text).weak());
    }

    /// The buttons over the map.
    fn act(&mut self, ui: &egui::Ui, resp: &egui::Response, at: Option<Vec2>) {
        let Some(at) = at else { return };
        let Some(side) = self.map.as_ref().map(|m| m.side()) else { return };
        let pressed = |b| resp.contains_pointer() && ui.input(|i| i.pointer.button_pressed(b));
        let button = [PointerButton::Primary, PointerButton::Secondary].into_iter().find(|b| pressed(*b));
        let point = [at.x, at.y].map(|v| v.round().clamp(0.0, side as f32 - 1.0) as usize);
        if self.job.is_some() {
            return;
        }
        if self.laying {
            match button {
                Some(PointerButton::Primary) => self.lay(point),
                Some(_) => self.laying = false,
                None => {}
            }
            return;
        }
        if matches!(self.tool, Tool::Select | Tool::Lasso) {
            let here = [at.x, at.y].map(|v| v.clamp(0.0, side as f32 - 1.0));
            match button {
                Some(PointerButton::Primary) if self.tool == Tool::Select => self.chosen = Some(Shape::Rect([point; 2])),
                Some(PointerButton::Primary) => self.chosen = Some(Shape::Lasso(vec![here])),
                Some(_) => self.choose(None),
                None if resp.dragged_by(PointerButton::Primary) => match &mut self.chosen {
                    Some(Shape::Rect([_, to])) => *to = point,
                    // The CK adds a point after ten pixels.
                    Some(Shape::Lasso(p)) if p.last().is_none_or(|l| (l[0] - here[0]).hypot(l[1] - here[1]) * self.zoom >= 10.0) => p.push(here),
                    _ => {}
                },
                None if resp.drag_stopped_by(PointerButton::Primary) || resp.clicked() => {
                    let shape = self.chosen.take().filter(|s| match s {
                        Shape::Rect([a, b]) => a != b,
                        Shape::Lasso(p) => p.len() > 2,
                    });
                    let shape = match shape {
                        Some(Shape::Rect([a, b])) if ui.input(|i| i.modifiers.shift) => {
                            // From the edges of the cells.
                            let step = STEP as usize;
                            let low = [0, 1].map(|i| a[i].min(b[i]) / step * step);
                            let high = [0, 1].map(|i| (a[i].max(b[i]).div_ceil(step) * step).min(side - 1));
                            Some(Shape::Rect([low, high]))
                        }
                        s => s,
                    };
                    self.choose(shape);
                }
                None => {}
            }
            return;
        }
        if self.tool == Tool::Sample {
            if ui.input(|i| i.pointer.button_down(PointerButton::Primary)) && resp.contains_pointer()
                && let Some(m) = &self.map
            {
                self.level = m.z(point[0], point[1]);
            }
            return;
        }
        let to = [at.x, at.y];
        if let Some(b) = button
            && self.live.is_none()
            && let Some(m) = &self.map
        {
            let z = m.z(point[0], point[1]);
            match (self.tool, b) {
                (Tool::Paint, PointerButton::Secondary) => {
                    self.level = z;
                    return;
                }
                (Tool::Level, PointerButton::Secondary) => return,
                _ => self.flat = z,
            }
            self.live = Some(Live { old: m.heights().to_vec(), button: b, last: to });
        }
        let Some(l) = &mut self.live else { return };
        let (button, from) = (l.button, std::mem::replace(&mut l.last, to));
        if ui.input(|i| i.pointer.button_down(button)) {
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            let back = (button == PointerButton::Secondary) != (self.tool == Tool::Raise && self.lower);
            self.stroke(to, from, back, dt);
            ui.ctx().request_repaint();
        } else if let Some(l) = self.live.take() {
            self.commit(&l.old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        let color = |v| color(&COLORS, v);
        assert_eq!(color(-5.0), [0.0; 3]);
        assert_eq!(color(4096.0), [0.0, 0.0, 128.0]);
        assert_eq!(color(2048.0), [0.0, 0.0, 64.0]);
        assert_eq!(color(1e9), [128.0; 3]);
        assert_eq!(color(61439.5).map(|v| v.round()), [115.0, 192.0, 90.0]);
    }

    fn window() -> HeightWin {
        let mut w = HeightWin::new("");
        w.map = Some(HeightMap::new([-1, -1], 2, 0.0));
        w
    }

    #[test]
    fn strokes_and_undo() {
        let mut w = window();
        let old = w.map.as_ref().unwrap().heights().to_vec();
        w.brushes[0] = Brush { size: 5.0, intensity: 1000.0, falloff: 20.0 };
        w.stroke([30.0, 20.0], [10.0, 20.0], false, 0.5);
        w.commit(&old);
        let high = w.map.as_ref().unwrap().z(20, 20);
        assert!(high > 40.0 && w.edited, "{high}");
        assert_eq!(w.undo.len(), 1);
        w.turn(false);
        assert!(!w.edited && w.map.as_ref().unwrap().heights() == old && w.undo.is_empty());
        w.turn(false);
        w.turn(true);
        assert_eq!(w.map.as_ref().unwrap().z(20, 20), high);
        // An inverted choice spares the chosen cells.
        let old = w.map.as_ref().unwrap().heights().to_vec();
        w.inverted = true;
        w.choose(Some(Shape::Rect([[0, 0], [32, 32]])));
        w.noise.base = 5000.0;
        w.generate();
        let m = w.map.as_ref().unwrap();
        assert_eq!((m.z(20, 20), m.z(50, 50) > 1000.0), (high, true));
        w.commit(&old);
        // The picture: the north goes first, cells without a landscape are darker.
        let m = w.map.as_ref().unwrap();
        w.relief = false;
        let i = w.paint(m, Area { from: [40, 40], to: [41, 42] });
        assert_eq!(i.size, [2, 3]);
        let rgb = color(&COLORS, m.z(40, 42) / 2.0 + 4096.0).map(|v| (v * 0.5) as u8);
        assert_eq!(i.pixels[0], Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
    }

    /// The canvas with a real pointer: a stroke is one step, Esc drops it, the right button picks a height.
    #[test]
    fn mouse() {
        let ctx = egui::Context::default();
        let mut w = window();
        w.touch(w.map.as_ref().unwrap().whole());
        w.brushes[0] = Brush { size: 5.0, intensity: 4000.0, falloff: 20.0 };
        let mut time = 0.0;
        let mut frame = |w: &mut HeightWin, events: Vec<egui::Event>| {
            time += 0.05;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0)));
            let input = egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| w.canvas(ui));
            });
        };
        let button = |pos, button, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        // The map of 65 points is fitted into 380: the middle is at (200, 190).
        let p = Pos2::new(200.0, 190.0);
        frame(&mut w, Vec::new());
        frame(&mut w, vec![egui::Event::PointerMoved(p)]);
        assert!(w.hot);
        frame(&mut w, vec![button(p, PointerButton::Primary, true)]);
        frame(&mut w, vec![egui::Event::PointerMoved(p + Vec2::new(30.0, 0.0))]);
        frame(&mut w, vec![button(p + Vec2::new(30.0, 0.0), PointerButton::Primary, false)]);
        let high = w.map.as_ref().unwrap().z(33, 32);
        assert!(high > 50.0 && w.edited && w.undo.len() == 1 && w.live.is_none(), "{high} {}", w.undo.len());
        // Nothing in the north: the picture is not upside down for the pointer.
        assert_eq!(w.map.as_ref().unwrap().z(33, 45), 0.0);

        frame(&mut w, vec![button(p, PointerButton::Secondary, true)]);
        frame(&mut w, Vec::new());
        assert!(w.map.as_ref().unwrap().z(33, 32) < high);
        let key = egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        frame(&mut w, vec![key]);
        frame(&mut w, vec![button(p, PointerButton::Secondary, false)]);
        assert_eq!((w.map.as_ref().unwrap().z(33, 32), w.undo.len()), (high, 1));

        // «Lower Terrain» turns the buttons over.
        w.pick(Tool::Raise, true);
        frame(&mut w, vec![button(p, PointerButton::Primary, true)]);
        frame(&mut w, Vec::new());
        frame(&mut w, vec![button(p, PointerButton::Primary, false)]);
        assert!(w.map.as_ref().unwrap().z(33, 32) < high && w.undo.len() == 2);
        w.turn(false);

        w.pick(Tool::Paint, false);
        frame(&mut w, vec![button(p, PointerButton::Secondary, true)]);
        assert!(w.level > 50.0 && w.live.is_none());
        frame(&mut w, vec![button(p, PointerButton::Secondary, false)]);
        w.pick(Tool::Sample, false);
        let far = p + Vec2::new(-120.0, 0.0);
        frame(&mut w, vec![egui::Event::PointerMoved(far), button(far, PointerButton::Primary, true)]);
        assert_eq!(w.level, 0.0);
        frame(&mut w, vec![button(far, PointerButton::Primary, false)]);

        // A frame round the hill, copied and put to the west.
        w.pick(Tool::Select, false);
        let (a, b) = (p + Vec2::new(-30.0, -30.0), p + Vec2::new(60.0, 30.0));
        frame(&mut w, vec![egui::Event::PointerMoved(a), button(a, PointerButton::Primary, true)]);
        frame(&mut w, vec![egui::Event::PointerMoved(p)]);
        frame(&mut w, vec![egui::Event::PointerMoved(b)]);
        frame(&mut w, vec![button(b, PointerButton::Primary, false)]);
        let Some(Shape::Rect([from, to])) = w.chosen else { panic!("{:?}", w.chosen) };
        assert!(from[0] < 31 && to[0] > 38 && from[1] > to[1]);
        let steps = w.undo.len();
        frame(&mut w, vec![egui::Event::Copy]);
        assert!(w.laying && w.piece.is_some());
        let far = p + Vec2::new(-100.0, 0.0);
        frame(&mut w, vec![egui::Event::PointerMoved(far), button(far, PointerButton::Primary, true)]);
        frame(&mut w, vec![button(far, PointerButton::Primary, false)]);
        let row = |w: &HeightWin| (0..25).map(|c| w.map.as_ref().unwrap().z(c, 32)).fold(0.0, f32::max);
        assert!(row(&w) >= high * 0.9 && w.undo.len() == steps + 1, "{}", row(&w));
        frame(&mut w, vec![button(far, PointerButton::Secondary, true)]);
        frame(&mut w, vec![button(far, PointerButton::Secondary, false)]);
        assert!(!w.laying);
        // The tools act only on what is chosen.
        w.pick(Tool::Raise, false);
        let old = w.map.as_ref().unwrap().z(16, 32);
        w.stroke([16.0, 32.0], [16.0, 32.0], false, 1.0);
        assert_eq!(w.map.as_ref().unwrap().z(16, 32), old);
        // The lasso takes a line; a click with it chooses nothing.
        w.pick(Tool::Lasso, false);
        frame(&mut w, vec![egui::Event::PointerMoved(p), button(p, PointerButton::Primary, true)]);
        for d in [Vec2::new(60.0, 0.0), Vec2::new(60.0, 60.0), Vec2::new(0.0, 60.0)] {
            frame(&mut w, vec![egui::Event::PointerMoved(p + d)]);
        }
        frame(&mut w, vec![button(p + Vec2::new(0.0, 60.0), PointerButton::Primary, false)]);
        assert!(matches!(&w.chosen, Some(Shape::Lasso(l)) if l.len() == 4), "{:?}", w.chosen);
        assert!(w.map.as_ref().unwrap().chosen().size()[0] < 15);
        // The marks of the colours are the limits of the tools.
        w.choose(None);
        w.scheme[9].0 = 4096.0;
        assert_eq!(w.keep(), (f32::NEG_INFINITY, 0.0));
        w.scheme[0].0 = 4000.0;
        assert_eq!(w.keep().0, -192.0);
    }

    #[test]
    fn erosion_in_the_background() {
        let mut w = window();
        w.noise = Noise { frequency: 300.0, ..w.noise };
        w.generate();
        let ctx = egui::Context::default();
        w.erosion.iterations = 3;
        w.erode(&ctx);
        while w.job.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            w.poll_job(&ctx);
        }
        assert_eq!(w.undo.len(), 2);
        assert!(w.map.as_ref().unwrap().heights().iter().all(|z| z.is_finite()));
    }
}
