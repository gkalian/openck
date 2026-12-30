//! Drawing models with OpenGL into a texture that egui shows as an image (docs/decisions/0016-render.md). One
//! [`Renderer`] keeps the models and textures for all windows; each window has its own [`Target`].
//!
//! Everything here is called from `App::update`: the GL context is current there, and egui sets the state it needs
//! itself when it paints afterwards.

pub mod camera;
mod gpu;
mod memory;
pub mod load;
pub mod rig;
pub mod made;
pub mod pick;
mod sky;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::glow::{self, HasContext};
use glam::{Mat4, Vec3};
use openck_data::DataFs;
use openck_session::{ModelRef, WaterLook};

use gpu::{GpuCrowd, GpuLines, GpuMesh, GpuModel, GpuTexture, Program, Shade};
use load::{Caps, Job, Kind, Loaded, Loader, Look, ModelData, flag};
use pick::{Frustum, Ray};

pub use gpu::Target;
use openck_session::Focus;
pub use sky::{Cloud, Sky, Sun};

/// How long a frame may spend on uploads.
const UPLOAD_TIME: Duration = Duration::from_millis(6);
/// Video memory for models and textures: above it, what was not drawn for a while is dropped.
const BUDGET: usize = 1 << 30;
/// Frames after which an undrawn model or texture may be dropped.
const IDLE_FRAMES: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModelId(u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CrowdId(u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TextureId(u32);

/// What is known of a model or a texture.
enum State<T> {
    /// Not asked for, or dropped to free memory.
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

struct Slot<K, T> {
    key: K,
    state: State<T>,
    /// The last frame it was wanted in; [`MADE`] for a model that cannot be read again.
    used: u64,
}

/// The mark of a model given with [`Renderer::make`]: it stays until it is freed.
const MADE: u64 = u64::MAX;

/// What a window can say about a model.
pub enum ModelState<'a> {
    Loading,
    Ready { triangles: usize, bounds: Option<(Vec3, Vec3)>, shapes: &'a [String] },
    Failed(&'a str),
}

pub struct Draw {
    pub model: ModelId,
    pub world: Mat4,
    /// 1 as it is, less is seen through.
    pub fade: f32,
    /// Not drawn inside this rectangle of the world: west, south, east, north. All zeros for a whole model.
    pub hole: [f32; 4],
    /// The model at each of these places; `world` is then where they are counted from, a shift only.
    pub crowd: Option<CrowdId>,
    /// How the water of the model looks; `None`: as water nobody has described.
    pub water: Option<Arc<WaterLook>>,
}

impl Draw {
    pub fn new(model: ModelId, world: Mat4) -> Draw {
        Draw { model, world, fade: 1.0, hole: [0.0; 4], crowd: None, water: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub a: Vec3,
    pub b: Vec3,
    pub color: [u8; 4],
}

/// A see-through triangle of one color, seen from both sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub points: [Vec3; 3],
    pub color: [u8; 4],
}

/// A light that shines round itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub at: Vec3,
    pub radius: f32,
    pub color: Vec3,
}

/// What falls from the sky, in a cube round the eye.
#[derive(Clone, Debug, PartialEq)]
pub struct Rain {
    pub texture: String,
    /// Units a second.
    pub velocity: Vec3,
    /// The width and the height of a particle.
    pub size: [f32; 2],
    pub cube: f32,
    pub count: u32,
    pub offset: [f32; 2],
    /// The range of the first turn and the turn in a second, radians.
    pub spin: [f32; 2],
    pub tiles: [u32; 2],
    pub snow: bool,
    pub color: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: Vec3,
    /// It goes over to this colour as it thickens.
    pub far_color: Vec3,
    pub near: f32,
    pub far: f32,
    pub power: f32,
    /// The most it covers, 0..1.
    pub max: f32,
}

/// The light from all around.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ambient {
    pub even: Vec3,
    /// What a normal along each of the axes adds.
    pub slope: [Vec3; 3],
}

impl Ambient {
    /// The same from everywhere.
    pub fn flat(even: Vec3) -> Ambient {
        Ambient { even, ..Ambient::default() }
    }

    /// By the way the light goes: X+, X−, Y+, Y−, Z+, Z−. The rule is the CK's (`142d03490`).
    pub fn of(sides: [Vec3; 6]) -> Ambient {
        Ambient { even: sides.iter().sum::<Vec3>() / 6.0, slope: std::array::from_fn(|i| (sides[i * 2 + 1] - sides[i * 2]) * 0.5) }
    }
}

/// The unit of the picture of the shadows: after those of the textures.
const SHADE: u32 = 8;
/// Lamps that light one mesh, the nearest ones; the array in `lighting.frag` is as long.
const LAMPS: usize = 8;

pub struct View<'a> {
    pub view: Mat4,
    pub projection: Mat4,
    pub eye: Vec3,
    /// Towards the light, any length.
    pub to_light: Vec3,
    pub light: Vec3,
    pub ambient: Ambient,
    pub fog: Option<Fog>,
    pub lamps: &'a [Lamp],
    pub faces: &'a [Face],
    /// The faces and the lines are seen through everything too.
    pub through: bool,
    /// Hidden by what is before them.
    pub lines: &'a [Line],
    /// Seen through everything.
    pub over: &'a [Line],
    pub background: [f32; 3],
    /// Over the background, behind everything else; not drawn without perspective.
    pub sky: Option<&'a Sky>,
    pub wireframe: bool,
    /// Trees without their leaves.
    pub bare: bool,
    pub effect: Option<Effect>,
    /// The seconds since the picture before, for the eye.
    pub step: f32,
    /// Seconds, for the waves and the rain.
    pub time: f32,
    /// The light is the sun and throws shadows in this square: its middle and half of its side.
    pub shadows: Option<(Vec3, f32)>,
    pub rain: Option<&'a Rain>,
}

/// What the sun sees of the square: the picture of the shadows. The middle goes by whole points of the picture, so that the edges
/// of the shadows do not shake when the camera moves.
fn from_the_sun(to_light: Vec3, middle: Vec3, half: f32) -> Mat4 {
    use glam::camera::rh::{proj, view};
    /// How high a thing may stand before the square and still throw its shadow into it.
    const HIGH: f32 = 20_000.0;
    let l = to_light.normalize_or(Vec3::Z);
    let up = if l.z.abs() > 0.99 { Vec3::Y } else { Vec3::Z };
    let turn = view::look_at_mat4(Vec3::ZERO, -l, up);
    let c = turn.transform_point3(middle);
    let point = half * 2.0 / 2048.0;
    let snap = |v: f32| (v / point).round() * point;
    let (x, y) = (snap(c.x), snap(c.y));
    proj::opengl::orthographic(x - half, x + half, y - half, y + half, -c.z - HIGH, -c.z + half * 2.0 + HIGH) * turn
}

/// The eye and the film of an image space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hdr {
    /// The radius of the bloom, how bright its source has to be, its strength, how bright a place may be to take it.
    pub bloom: [f32; 4],
    /// The brightness shown as white.
    pub white: f32,
    /// Eye Adapt Speed and Eye Adapt Strength.
    pub eye: [f32; 2],
}

impl Hdr {
    /// How much the bright end of the curve is lifted. The engine takes the white a tenth higher.
    fn curve(&self) -> f32 {
        1.0 / (self.white * 1.1).max(0.01).powi(2)
    }
}

/// What an image space and its modifier do with the finished picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    /// Saturation, brightness and contrast; 1 changes nothing.
    pub cinematic: [f32; 3],
    /// The last part is how much of the colour there is.
    pub tint: [f32; 4],
    pub fade: [f32; 4],
    /// The radius of the blur, double vision and the strength of the radial blur.
    pub blur: [f32; 3],
    pub center: [f32; 2],
    /// Start, ramp up, down start and ramp down of the radial blur.
    pub ramp: [f32; 4],
    /// `None`: colours stay as they are drawn.
    pub hdr: Option<Hdr>,
    pub focus: Option<Focus>,
}

impl Default for Effect {
    /// Nothing is changed.
    fn default() -> Self {
        let none = [1.0, 1.0, 1.0, 0.0];
        Effect { cinematic: [1.0; 3], tint: none, fade: none, blur: [0.0; 3], center: [0.5; 2], ramp: [0.0; 4], hdr: None, focus: None }
    }
}

pub struct Renderer {
    gl: Arc<glow::Context>,
    caps: Caps,
    lighting: Program,
    effect: Program,
    line: Program,
    screen: Program,
    bloom: Program,
    haze: Program,
    refract: Program,
    dome: Program,
    water: Program,
    shadow: Program,
    rain: Program,
    shade: Shade,
    sky: Option<sky::Models>,
    lines: GpuLines,
    /// By clamp mode (0…3).
    samplers: [glow::Sampler; 4],
    grey: glow::Texture,
    magenta: glow::Texture,
    white: glow::Texture,
    flat: glow::Texture,
    loader: Option<Loader>,
    model_ids: HashMap<ModelRef, ModelId>,
    models: Vec<Slot<ModelRef, GpuModel>>,
    /// With the middle and the radius of the places.
    crowds: Vec<Option<(GpuCrowd, Vec3, f32)>>,
    /// Places of freed models.
    free: Vec<ModelId>,
    texture_ids: HashMap<String, TextureId>,
    textures: Vec<Slot<String, GpuTexture>>,
    /// Jobs whose results have not come.
    waiting: usize,
    /// Uploaded bytes.
    bytes: usize,
    frame: u64,
}

impl Renderer {
    pub fn new(gl: Arc<glow::Context>) -> Result<Renderer, String> {
        let ext = gl.supported_extensions();
        let caps = Caps {
            s3tc: ext.contains("GL_EXT_texture_compression_s3tc"),
            bptc: ext.contains("GL_ARB_texture_compression_bptc"),
        };
        let vert = include_str!("shaders/mesh.vert");
        let common = include_str!("shaders/common.glsl");
        let lighting = Program::new(&gl, vert, &[common, include_str!("shaders/lighting.frag")].concat())?;
        let effect = Program::new(&gl, vert, &[common, include_str!("shaders/effect.frag")].concat())?;
        let line = Program::new(&gl, include_str!("shaders/line.vert"), include_str!("shaders/line.frag"))?;
        let screen = Program::new(&gl, include_str!("shaders/screen.vert"), include_str!("shaders/screen.frag"))?;
        let bloom = Program::new(&gl, include_str!("shaders/screen.vert"), include_str!("shaders/bloom.frag"))?;
        let haze = Program::new(&gl, vert, &[common, include_str!("shaders/haze.frag")].concat())?;
        let refract = Program::new(&gl, include_str!("shaders/screen.vert"), include_str!("shaders/refract.frag"))?;
        let dome = Program::new(&gl, include_str!("shaders/sky.vert"), include_str!("shaders/sky.frag"))?;
        let water = Program::new(&gl, vert, &[common, include_str!("shaders/water.frag")].concat())?;
        let shadow = Program::new(&gl, vert, &[common, include_str!("shaders/shadow.frag")].concat())?;
        let rain = Program::new(&gl, include_str!("shaders/rain.vert"), include_str!("shaders/rain.frag"))?;
        let samplers = gpu::samplers(&gl)?;
        Ok(Renderer {
            caps,
            lighting,
            effect,
            line,
            screen,
            bloom,
            haze,
            refract,
            dome,
            water,
            shadow,
            rain,
            shade: Shade::new(&gl)?,
            sky: None,
            lines: GpuLines::new(&gl)?,
            samplers,
            grey: gpu::solid(&gl, [128, 128, 128, 255])?,
            magenta: gpu::solid(&gl, [255, 0, 255, 255])?,
            white: gpu::solid(&gl, [255; 4])?,
            flat: gpu::solid(&gl, [128, 128, 255, 0])?,
            gl,
            loader: None,
            model_ids: HashMap::new(),
            models: Vec::new(),
            crowds: Vec::new(),
            free: Vec::new(),
            texture_ids: HashMap::new(),
            textures: Vec::new(),
            waiting: 0,
            bytes: 0,
            frame: 0,
        })
    }

    /// Take the files of another session; everything loaded so far is dropped, and the ids with it.
    pub fn open(&mut self, fs: &Arc<DataFs>, ctx: &eframe::egui::Context) {
        self.close();
        let ctx = ctx.clone();
        self.loader = Some(Loader::new(fs, self.caps, move || ctx.request_repaint()));
    }

    /// Drop everything loaded.
    pub fn close(&mut self) {
        self.loader = None;
        for s in self.models.drain(..) {
            if let State::Ready(m) = s.state {
                m.delete(&self.gl);
            }
        }
        for s in self.textures.drain(..) {
            if let State::Ready(t) = s.state {
                t.delete(&self.gl);
            }
        }
        for (c, ..) in self.crowds.drain(..).flatten() {
            c.delete(&self.gl);
        }
        self.sky = None;
        self.model_ids.clear();
        self.free.clear();
        self.texture_ids.clear();
        (self.waiting, self.bytes) = (0, 0);
    }

    /// Give files made in memory: models and textures find them by path. Those under `prefix` before are dropped.
    pub fn put(&self, prefix: &str, files: Vec<(String, Vec<u8>)>) {
        let Some(l) = &self.loader else { return };
        l.forget(prefix);
        files.into_iter().for_each(|(path, b)| l.put(path, b));
    }

    pub fn target(&self) -> Result<Target, String> {
        Target::new(&self.gl)
    }

    /// Put a model that moves on its bones; one that is not loaded yet, or is not such, stays as it is.
    pub fn pose(&mut self, id: ModelId, bones: &rig::Bones, moved: &rig::Moved) {
        if let State::Ready(m) = &mut self.models[id.0 as usize].state {
            m.pose(&self.gl, bones, moved);
        }
    }

    /// Put a model that plays as it is at a moment, its particles before the axes of the camera; one that is not loaded yet, or is not such, stays.
    pub fn play(&mut self, id: ModelId, f: &openck_mesh::nif::play::Frame, axes: [Vec3; 2]) {
        if let State::Ready(m) = &mut self.models[id.0 as usize].state {
            m.play(&self.gl, f, axes);
        }
    }

    /// The id of a model, valid until [`Renderer::open`] or [`Renderer::close`]. Loading starts when it is first drawn or
    /// asked about.
    pub fn model(&mut self, m: &ModelRef) -> ModelId {
        if let Some(&id) = self.model_ids.get(m) {
            return id;
        }
        let id = ModelId(self.models.len() as u32);
        self.model_ids.insert(m.clone(), id);
        self.models.push(Slot { key: m.clone(), state: State::Idle, used: self.frame });
        id
    }

    /// Take a model built in memory. It lives until [`Renderer::free`], [`Renderer::open`] or [`Renderer::close`].
    pub fn make(&mut self, d: &ModelData) -> Result<ModelId, String> {
        let m = self.upload(d)?;
        self.bytes += m.bytes;
        let slot = Slot { key: ModelRef::default(), state: State::Ready(m), used: MADE };
        if let Some(id) = self.free.pop() {
            self.models[id.0 as usize] = slot;
            return Ok(id);
        }
        self.models.push(slot);
        Ok(ModelId(self.models.len() as u32 - 1))
    }

    /// Drop a model given with [`Renderer::make`].
    pub fn free(&mut self, id: ModelId) {
        let slot = &mut self.models[id.0 as usize];
        debug_assert_eq!(slot.used, MADE);
        if let State::Ready(m) = std::mem::replace(&mut slot.state, State::Idle) {
            m.delete(&self.gl);
            self.bytes -= m.bytes;
            self.free.push(id);
        }
    }

    /// Many places for one model, as [`GpuCrowd::new`] takes them. They live as long as a model that was made.
    pub fn crowd(&mut self, places: &[[f32; 16]]) -> Result<CrowdId, String> {
        let c = GpuCrowd::new(&self.gl, places)?;
        self.bytes += c.bytes;
        let at = |p: &[f32; 16]| Vec3::new(p[12], p[13], p[14]);
        let (lo, hi) = places.iter().map(at).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
        let new = Some((c, (lo + hi) * 0.5, (hi - lo).length() * 0.5));
        let i = self.crowds.iter().position(Option::is_none).unwrap_or(self.crowds.len());
        if i == self.crowds.len() { self.crowds.push(new) } else { self.crowds[i] = new }
        Ok(CrowdId(i as u32))
    }

    pub fn free_crowd(&mut self, id: CrowdId) {
        if let Some((c, ..)) = self.crowds.get_mut(id.0 as usize).and_then(Option::take) {
            self.bytes -= c.bytes;
            c.delete(&self.gl);
        }
    }

    /// How far along the ray the model placed by `world` is hit; `None` also until it is loaded.
    pub fn hit(&self, id: ModelId, world: &Mat4, ray: &Ray) -> Option<f32> {
        match &self.models[id.0 as usize].state {
            State::Ready(m) => m.shape.hit(world, ray),
            _ => None,
        }
    }

    fn texture(&mut self, path: &str) -> TextureId {
        if let Some(&id) = self.texture_ids.get(path) {
            return id;
        }
        let id = TextureId(self.textures.len() as u32);
        self.texture_ids.insert(path.to_string(), id);
        self.textures.push(Slot { key: path.to_string(), state: State::Idle, used: self.frame });
        id
    }

    /// Mark a model and its textures as used in this frame and ask for what is not loaded.
    fn want(&mut self, id: ModelId) {
        let Some(loader) = &self.loader else { return };
        let slot = &mut self.models[id.0 as usize];
        if slot.used != MADE {
            slot.used = self.frame;
        }
        match &slot.state {
            State::Idle if slot.used == MADE => {}
            State::Idle => {
                slot.state = State::Loading;
                loader.push(Job::Model(id.0, slot.key.clone()));
                self.waiting += 1;
            }
            State::Ready(m) => {
                for t in m.meshes.iter().flat_map(|m| m.textures.iter().flatten()) {
                    let slot = &mut self.textures[t.0 as usize];
                    slot.used = self.frame;
                    if matches!(slot.state, State::Idle) {
                        slot.state = State::Loading;
                        loader.push(Job::Texture(t.0, slot.key.clone()));
                        self.waiting += 1;
                    }
                }
            }
            State::Loading | State::Failed(_) => {}
        }
    }

    pub fn state(&mut self, id: ModelId) -> ModelState<'_> {
        self.want(id);
        match &self.models[id.0 as usize].state {
            State::Idle | State::Loading => ModelState::Loading,
            State::Ready(m) => ModelState::Ready { triangles: m.triangles, bounds: m.bounds, shapes: &m.names },
            State::Failed(e) => ModelState::Failed(e),
        }
    }

    pub fn path_of(&self, id: ModelId) -> &str {
        &self.models[id.0 as usize].key.path
    }

    /// The textures of a model and their bytes; `None`: not read yet.
    pub fn textures_of(&self, id: ModelId) -> Vec<(&str, Option<usize>)> {
        let State::Ready(m) = &self.models[id.0 as usize].state else { return Vec::new() };
        let used = m.meshes.iter().flat_map(|m| m.textures.iter().flatten());
        used.map(|t| &self.textures[t.0 as usize])
            .map(|t| {
                let bytes = match &t.state {
                    State::Ready(x) => Some(x.bytes),
                    State::Failed(_) => Some(0),
                    _ => None,
                };
                (t.key.as_str(), bytes)
            })
            .collect()
    }

    /// Textures of a model that could not be read: the path and why.
    pub fn failed_textures(&self, id: ModelId) -> Vec<(&str, &str)> {
        let State::Ready(m) = &self.models[id.0 as usize].state else { return Vec::new() };
        let mut out: Vec<(&str, &str)> = m
            .meshes
            .iter()
            .flat_map(|m| m.textures.iter().flatten())
            .filter_map(|t| match &self.textures[t.0 as usize] {
                Slot { key, state: State::Failed(e), .. } => Some((key.as_str(), e.as_str())),
                _ => None,
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether something asked for has not come yet.
    pub fn busy(&self) -> bool {
        self.waiting > 0
    }

    /// Once per window frame: upload what the threads have read and free memory.
    pub fn poll(&mut self, ctx: &eframe::egui::Context) {
        self.frame += 1;
        let start = Instant::now();
        while let Some(r) = self.loader.as_ref().and_then(|l| l.results.try_recv().ok()) {
            self.waiting -= 1;
            match r {
                Loaded::Model(id, r) => {
                    self.models[id as usize].state = match r.and_then(|d| self.upload(&d)) {
                        Ok(m) => {
                            self.bytes += m.bytes;
                            State::Ready(m)
                        }
                        Err(e) => State::Failed(e),
                    };
                }
                Loaded::Texture(id, r) => {
                    self.textures[id as usize].state = match r.and_then(|d| GpuTexture::new(&self.gl, &d)) {
                        Ok(t) => {
                            self.bytes += t.bytes;
                            State::Ready(t)
                        }
                        Err(e) => State::Failed(e),
                    };
                }
            }
            if start.elapsed() > UPLOAD_TIME {
                ctx.request_repaint();
                break;
            }
        }
        self.trim();
    }

    fn upload(&mut self, d: &ModelData) -> Result<GpuModel, String> {
        let mut m = GpuModel::new(&self.gl, d)?;
        for (to, from) in m.meshes.iter_mut().zip(&d.meshes) {
            for (slot, path) in from.look.textures.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
                if uses_slot(&from.look, slot) {
                    to.textures[slot] = Some(self.texture(path));
                }
            }
        }
        Ok(m)
    }

    fn trim(&mut self) {
        if self.bytes <= BUDGET {
            return;
        }
        let before = self.frame.saturating_sub(IDLE_FRAMES);
        for s in self.models.iter_mut().filter(|s| s.used < before) {
            if let State::Ready(m) = &s.state {
                m.delete(&self.gl);
                self.bytes -= m.bytes;
                s.state = State::Idle;
            }
        }
        for s in self.textures.iter_mut().filter(|s| s.used < before) {
            if let State::Ready(t) = &s.state {
                t.delete(&self.gl);
                self.bytes -= t.bytes;
                s.state = State::Idle;
            }
        }
    }

    /// Draw into the target at `size` pixels.
    pub fn draw(&mut self, target: &mut Target, size: [u32; 2], v: &View<'_>, draws: &[Draw]) -> Result<(), String> {
        for d in draws {
            self.want(d.model);
        }
        if let Some(s) = v.sky {
            self.want_sky(s)?;
        }
        for path in draws.iter().filter_map(|d| d.water.as_ref()).flat_map(|w| &w.noise).chain(v.rain.map(|r| &r.texture)).filter(|p| !p.is_empty()) {
            self.want_texture(path);
        }
        target.resize(&self.gl, size)?;
        let gl = &self.gl;
        // Opaque meshes first, then the blended ones from far to near.
        let view_projection = v.projection * v.view;
        let frustum = Frustum::new(&view_projection);
        let sun = v.shadows.map(|(middle, half)| from_the_sun(v.to_light, middle, half));
        let sunny = sun.as_ref().map(Frustum::new);
        let mut casting = Vec::new();
        let mut opaque = Vec::new();
        let mut blended = Vec::new();
        let mut hazy = Vec::new();
        for d in draws {
            let State::Ready(m) = &self.models[d.model.0 as usize].state else { continue };
            let crowd = match d.crowd.map(|c| self.crowds.get(c.0 as usize)) {
                Some(Some(Some(c))) => Some(c),
                Some(_) => continue,
                None => None,
            };
            for (n, mesh) in m.meshes.iter().enumerate().filter(|(_, m)| !m.hidden && (!v.bare || !m.look.leaves())) {
                let world = if crowd.is_some() { mesh.world } else { d.world * mesh.world };
                // The scale is uniform.
                let mut center = world.transform_point3(mesh.center);
                let mut radius = mesh.radius * world.x_axis.length();
                if let Some((_, middle, r)) = crowd {
                    (center, radius) = (d.world.transform_point3(*middle), r + 2.0 * (center.length() + radius));
                }
                let one = || One { m, mesh, world, center, radius, fade: d.fade, hole: d.hole, crowd: crowd.map(|c| (&c.0, d.world.w_axis.truncate())), water: d.water.as_ref() };
                if d.fade >= 1.0 && mesh.look.casts() && sunny.as_ref().is_some_and(|f| f.sees(center, radius)) {
                    casting.push(((d.model.0, n), one()));
                }
                if !frustum.sees(center, radius) {
                    continue;
                }
                let one = one();
                if mesh.look.kind == Kind::Haze {
                    hazy.push(one);
                } else if (mesh.look.blend() && !mesh.look.land) || d.fade < 1.0 || mesh.look.kind == Kind::Water {
                    blended.push((center.distance_squared(v.eye), one));
                } else {
                    opaque.push(((d.model.0, n), one));
                }
            }
        }
        blended.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Equal meshes together: their material is set once. The layers of a landscape stay in their order.
        opaque.sort_by_key(|o| o.0);
        casting.sort_by_key(|o| o.0);
        let wet = blended.iter().any(|b| b.1.mesh.look.kind == Kind::Water);
        // SAFETY: plain GL calls on the current context with objects made by it; the state egui does not set itself is
        // put back at the end.
        unsafe {
            if let Some(sun) = &sun {
                self.shade.begin(gl);
                let p = &self.shadow;
                gl.use_program(Some(p.id));
                gl.uniform_matrix_4_f32_slice(p.at("u_view_projection"), false, &sun.to_cols_array());
                let mut last: Option<&GpuMesh> = None;
                for (_, o) in &casting {
                    self.cast(o, last.is_some_and(|l| std::ptr::eq(l, o.mesh)));
                    last = Some(o.mesh);
                }
                gl.disable(glow::POLYGON_OFFSET_FILL);
            }
            target.begin(gl, v.background);
            if let Some(s) = v.sky {
                self.draw_sky(s, v);
            }
            gl.polygon_mode(glow::FRONT_AND_BACK, if v.wireframe { glow::LINE } else { glow::FILL });
            for p in [&self.lighting, &self.effect, &self.haze, &self.water] {
                gl.use_program(Some(p.id));
                gl.uniform_matrix_4_f32_slice(p.at("u_view"), false, &v.view.to_cols_array());
                gl.uniform_matrix_4_f32_slice(p.at("u_view_projection"), false, &view_projection.to_cols_array());
                gl.uniform_3_f32(p.at("u_eye"), v.eye.x, v.eye.y, v.eye.z);
                let l = v.to_light.normalize_or(Vec3::Z);
                gl.uniform_3_f32(p.at("u_to_light"), l.x, l.y, l.z);
                gl.uniform_3_f32_slice(p.at("u_light"), &v.light.to_array());
                gl.uniform_3_f32_slice(p.at("u_ambient"), &v.ambient.even.to_array());
                gl.uniform_3_f32_slice(p.at("u_ambient_slope"), &v.ambient.slope.map(|c| c.to_array()).concat());
                let f = v.fog.unwrap_or(Fog { color: Vec3::ZERO, far_color: Vec3::ZERO, near: 0.0, far: 0.0, power: 1.0, max: 0.0 });
                gl.uniform_4_f32(p.at("u_fog"), f.color.x, f.color.y, f.color.z, f.max);
                gl.uniform_3_f32_slice(p.at("u_fog_far"), &f.far_color.to_array());
                gl.uniform_3_f32(p.at("u_fog_range"), f.near, f.far, f.power.max(0.01));
            }
            gl.use_program(Some(self.lighting.id));
            gl.uniform_1_i32(self.lighting.at("u_shade"), SHADE as i32);
            gl.uniform_1_i32(self.lighting.at("u_shaded"), i32::from(sun.is_some()));
            gl.uniform_matrix_4_f32_slice(self.lighting.at("u_shade_at"), false, &sun.unwrap_or_default().to_cols_array());
            gl.active_texture(glow::TEXTURE0 + SHADE);
            gl.bind_sampler(SHADE, None);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.shade.texture));
            let mut last: Option<&GpuMesh> = None;
            for (_, o) in &opaque {
                self.draw_mesh(o, v.lamps, last.is_some_and(|l| std::ptr::eq(l, o.mesh)));
                last = Some(o.mesh);
            }
            if wet {
                let depth = target.copy_depth(gl);
                self.begin_water(v, &view_projection, depth);
            }
            for (_, o) in &blended {
                if o.mesh.look.kind == Kind::Water {
                    self.draw_water(o, v.time);
                    last = None;
                    continue;
                }
                self.draw_mesh(o, v.lamps, last.is_some_and(|l| std::ptr::eq(l, o.mesh)));
                last = Some(o.mesh);
            }
            if let Some(rain) = v.rain {
                self.draw_rain(rain, v, &view_projection, target.nothing());
            }
            gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
            gl.disable(glow::POLYGON_OFFSET_FILL);
            gl.depth_mask(true);
            gl.use_program(Some(self.line.id));
            gl.uniform_matrix_4_f32_slice(self.line.at("u_view_projection"), false, &view_projection.to_cols_array());
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            if !v.faces.is_empty() {
                gl.disable(glow::CULL_FACE);
                gl.depth_mask(false);
                if v.through { gl.disable(glow::DEPTH_TEST) } else { gl.enable(glow::DEPTH_TEST) }
                self.lines.draw_faces(gl, v.faces);
                gl.depth_mask(true);
            }
            for (lines, tested) in [(v.lines, !v.through), (v.over, false)] {
                if !lines.is_empty() {
                    if tested { gl.enable(glow::DEPTH_TEST) } else { gl.disable(glow::DEPTH_TEST) }
                    self.lines.draw(gl, lines);
                }
            }
            target.end(gl);
            if !hazy.is_empty() {
                target.begin_haze(gl);
                for o in &hazy {
                    self.draw_mesh(o, &[], false);
                }
                gl.disable(glow::POLYGON_OFFSET_FILL);
                gl.disable(glow::DEPTH_TEST);
                gl.disable(glow::CULL_FACE);
                gl.depth_mask(true);
            }
            gl.bind_vertex_array(None);
            gl.use_program(None);
            for unit in 0..=SHADE {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_sampler(unit, None);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_texture(glow::TEXTURE_CUBE_MAP, None);
            }
            gl.active_texture(glow::TEXTURE0);
            if !hazy.is_empty() {
                target.refract(gl, &self.refract);
            }
            target.over(gl, &self.screen, &self.bloom, v);
        }
        Ok(())
    }

    /// The texture to bind for a slot, and whether it is the model's own.
    fn pick(&self, look: &Look, mesh: &GpuMesh, slot: usize) -> (Option<glow::Texture>, bool, bool) {
        let state = mesh.textures[slot].map(|t| &self.textures[t.0 as usize].state);
        if let Some(State::Ready(t)) = state
            && t.cube == is_cube(look, slot)
        {
            return (Some(t.id), true, t.two_channels);
        }
        let failed = matches!(state, Some(State::Ready(_) | State::Failed(_)));
        let stand_in = match (look.kind, slot) {
            _ if is_cube(look, slot) => None,
            // Seen at once: the file is missing or bad.
            (_, 0) if failed => Some(self.magenta),
            (Kind::Lighting, 0) => Some(if state.is_some() { self.grey } else { self.white }),
            (Kind::Lighting | Kind::Haze, 1) => Some(self.flat),
            _ => Some(self.white),
        };
        (stand_in, slot == 0, false)
    }

    /// `again`: the mesh before was the same, only its place is new.
    ///
    /// SAFETY: the context is current, the target is bound.
    unsafe fn draw_mesh(&self, o: &One<'_>, lamps: &[Lamp], again: bool) {
        let gl = &self.gl;
        let (mesh, look, faded) = (o.mesh, &o.mesh.look, o.fade < 1.0);
        let p = match look.kind {
            Kind::Lighting => &self.lighting,
            Kind::Effect => &self.effect,
            Kind::Haze => &self.haze,
            // It has a way of its own.
            Kind::Water => return,
        };
        unsafe {
            if !again {
                self.set_look(o.m, mesh, p);
            }
            if (look.blend() || faded) && look.kind != Kind::Haze {
                gl.enable(glow::BLEND);
                let f = if look.blend() { look.alpha_flags } else { 6 << 1 | 7 << 5 };
                gl.blend_func(gpu::blend_factor(f >> 1), gpu::blend_factor(f >> 5));
            } else {
                gl.disable(glow::BLEND);
            }
            gl.uniform_1_i32(p.at("u_crowd"), i32::from(o.crowd.is_some()));
            gl.uniform_1_f32(p.at("u_fade"), o.fade);
            gl.uniform_4_f32_slice(p.at("u_hole"), &o.hole);
            gl.uniform_matrix_4_f32_slice(p.at("u_world"), false, &o.world.to_cols_array());
            if look.kind == Kind::Lighting {
                let mut near: Vec<(f32, &Lamp)> = lamps
                    .iter()
                    .map(|l| (l.at.distance(o.center) - l.radius - o.radius, l))
                    .filter(|(gap, _)| *gap < 0.0)
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                near.truncate(LAMPS);
                gl.uniform_1_i32(p.at("u_lamps"), near.len() as i32);
                if !near.is_empty() {
                    let at: Vec<f32> =
                        near.iter().flat_map(|(_, l)| [l.at.x, l.at.y, l.at.z, l.radius.max(1.0)]).collect();
                    let color: Vec<f32> = near.iter().flat_map(|(_, l)| l.color.to_array()).collect();
                    gl.uniform_4_f32_slice(p.at("u_lamp[0]"), &at);
                    gl.uniform_3_f32_slice(p.at("u_lamp_color[0]"), &color);
                }
            }
            if let Some((c, corner)) = o.crowd {
                gl.uniform_3_f32_slice(p.at("u_corner"), &corner.to_array());
                c.bind(gl, true);
                gl.draw_elements_instanced_base_vertex(glow::TRIANGLES, mesh.count, glow::UNSIGNED_SHORT, mesh.first, c.count, mesh.base);
                c.bind(gl, false);
                return;
            }
            gl.draw_elements_base_vertex(glow::TRIANGLES, mesh.count, glow::UNSIGNED_SHORT, mesh.first, mesh.base);
        }
    }

    /// What all the water of the picture has in common.
    ///
    /// SAFETY: as for `draw_mesh`.
    unsafe fn begin_water(&self, v: &View, view_projection: &Mat4, depth: glow::Texture) {
        let (gl, p) = (&self.gl, &self.water);
        unsafe {
            gl.use_program(Some(p.id));
            gl.uniform_matrix_4_f32_slice(p.at("u_unproject"), false, &view_projection.inverse().to_cols_array());
            gl.uniform_1_i32(p.at("u_sky"), i32::from(v.sky.is_some()));
            gl.uniform_1_i32(p.at("u_sunny"), i32::from(v.sky.is_some()));
            if let Some(s) = v.sky {
                gl.uniform_3_f32_slice(p.at("u_upper"), &s.upper);
                gl.uniform_3_f32_slice(p.at("u_horizon"), &s.horizon);
            }
            gl.active_texture(glow::TEXTURE0 + 3);
            gl.bind_sampler(3, None);
            gl.bind_texture(glow::TEXTURE_2D, Some(depth));
        }
    }

    /// SAFETY: as for `draw_mesh`, after `begin_water`.
    unsafe fn draw_water(&self, o: &One<'_>, time: f32) {
        let (gl, p) = (&self.gl, &self.water);
        let none = WaterLook::default();
        let w = o.water.map_or(&none, |w| w);
        unsafe {
            gl.use_program(Some(p.id));
            gl.bind_vertex_array(Some(o.m.array));
            for cap in [glow::CULL_FACE, glow::POLYGON_OFFSET_FILL] {
                gl.disable(cap);
            }
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            gl.enable(glow::BLEND);
            // The colour is multiplied by its alpha in the shader: the glitter adds to what is behind.
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.active_texture(glow::TEXTURE0 + 3);
            gl.bind_sampler(3, None);
            let mut waves = w.amplitude;
            for (i, path) in w.noise.iter().enumerate() {
                let texture = self.sky_texture(self.texture_ids.get(path).copied());
                // Still water until the texture is there.
                if texture.is_none() || w.scale[i].abs() < 1e-3 {
                    waves[i] = 0.0;
                }
                gl.active_texture(glow::TEXTURE0 + i as u32);
                gl.bind_texture(glow::TEXTURE_2D, texture);
                gl.bind_sampler(i as u32, Some(self.samplers[3]));
            }
            let shift: Vec<f32> = (0..3)
                .flat_map(|i| {
                    let (s, c) = w.wind[i].to_radians().sin_cos();
                    [c, -s].map(|a| (a * w.speed[i] * time).fract())
                })
                .collect();
            gl.uniform_2_f32_slice(p.at("u_shift[0]"), &shift);
            gl.uniform_3_f32_slice(p.at("u_shallow"), &w.shallow);
            gl.uniform_3_f32_slice(p.at("u_deep"), &w.deep);
            gl.uniform_3_f32_slice(p.at("u_reflection"), &w.reflection);
            gl.uniform_3_f32(p.at("u_mirror"), w.reflectivity, w.fresnel, w.bend);
            let [far, long] = w.depths();
            gl.uniform_3_f32(p.at("u_murk"), far, long, w.murk[2].max(1.0));
            gl.uniform_4_f32_slice(p.at("u_by_depth"), &w.by_depth);
            gl.uniform_4_f32_slice(p.at("u_sun"), &w.sun);
            gl.uniform_3_f32_slice(p.at("u_scale"), &w.scale);
            gl.uniform_3_f32_slice(p.at("u_amplitude"), &waves);
            gl.uniform_1_i32(p.at("u_crowd"), 0);
            gl.uniform_1_f32(p.at("u_fade"), o.fade);
            gl.uniform_4_f32_slice(p.at("u_hole"), &o.hole);
            gl.uniform_matrix_4_f32_slice(p.at("u_world"), false, &o.world.to_cols_array());
            gl.draw_elements_base_vertex(glow::TRIANGLES, o.mesh.count, glow::UNSIGNED_SHORT, o.mesh.first, o.mesh.base);
        }
    }

    /// A mesh in the picture of the shadows. `again` as for `draw_mesh`.
    ///
    /// SAFETY: as for `draw_mesh`, after [`Shade::begin`].
    unsafe fn cast(&self, o: &One<'_>, again: bool) {
        let (gl, p, mesh, look) = (&self.gl, &self.shadow, o.mesh, &o.mesh.look);
        unsafe {
            if !again {
                gl.bind_vertex_array(Some(o.m.array));
                if look.flags2 & flag::DOUBLE_SIDED == 0 { gl.enable(glow::CULL_FACE) } else { gl.disable(glow::CULL_FACE) }
                let test = if look.alpha_flags & 0x200 != 0 { i32::from(look.alpha_flags >> 10 & 7) } else { 0 };
                gl.uniform_1_i32(p.at("u_test"), test);
                gl.uniform_1_f32(p.at("u_threshold"), look.alpha_threshold);
                gl.uniform_1_f32(p.at("u_alpha"), look.alpha);
                gl.uniform_4_f32_slice(p.at("u_uv"), &look.uv);
                let (texture, own, _) = self.pick(look, mesh, 0);
                gl.uniform_1_u32(p.at("u_has"), u32::from(own));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, texture);
                gl.bind_sampler(0, Some(self.samplers[look.clamp.min(3) as usize]));
            }
            gl.uniform_1_i32(p.at("u_crowd"), i32::from(o.crowd.is_some()));
            gl.uniform_4_f32_slice(p.at("u_hole"), &o.hole);
            gl.uniform_matrix_4_f32_slice(p.at("u_world"), false, &o.world.to_cols_array());
            if let Some((c, corner)) = o.crowd {
                gl.uniform_3_f32_slice(p.at("u_corner"), &corner.to_array());
                c.bind(gl, true);
                gl.draw_elements_instanced_base_vertex(glow::TRIANGLES, mesh.count, glow::UNSIGNED_SHORT, mesh.first, c.count, mesh.base);
                c.bind(gl, false);
                return;
            }
            gl.draw_elements_base_vertex(glow::TRIANGLES, mesh.count, glow::UNSIGNED_SHORT, mesh.first, mesh.base);
        }
    }

    /// SAFETY: as for `draw_mesh`.
    unsafe fn draw_rain(&self, r: &Rain, v: &View, view_projection: &Mat4, nothing: glow::VertexArray) {
        let (gl, p) = (&self.gl, &self.rain);
        let Some(texture) = self.sky_texture(self.texture_ids.get(&r.texture).copied()) else { return };
        unsafe {
            gl.use_program(Some(p.id));
            gl.bind_vertex_array(Some(nothing));
            for cap in [glow::CULL_FACE, glow::POLYGON_OFFSET_FILL] {
                gl.disable(cap);
            }
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.bind_sampler(0, Some(self.samplers[0]));
            gl.uniform_matrix_4_f32_slice(p.at("u_view_projection"), false, &view_projection.to_cols_array());
            gl.uniform_3_f32_slice(p.at("u_eye"), &v.eye.to_array());
            gl.uniform_1_f32(p.at("u_time"), v.time);
            gl.uniform_3_f32_slice(p.at("u_velocity"), &r.velocity.to_array());
            gl.uniform_2_f32(p.at("u_size"), r.size[0] * 0.5, r.size[1] * 0.5);
            gl.uniform_1_f32(p.at("u_box"), r.cube);
            gl.uniform_2_f32_slice(p.at("u_offset"), &r.offset);
            gl.uniform_2_f32_slice(p.at("u_spin"), &r.spin);
            gl.uniform_2_i32(p.at("u_tiles"), r.tiles[0].max(1) as i32, r.tiles[1].max(1) as i32);
            gl.uniform_1_i32(p.at("u_snow"), i32::from(r.snow));
            gl.uniform_3_f32_slice(p.at("u_color"), &r.color.to_array());
            gl.draw_arrays(glow::TRIANGLES, 0, r.count.min(20_000) as i32 * 6);
            gl.depth_mask(true);
        }
    }

    /// Everything but the place and the blending.
    ///
    /// SAFETY: as for `draw_mesh`.
    unsafe fn set_look(&self, m: &GpuModel, mesh: &GpuMesh, p: &Program) {
        let gl = &self.gl;
        let look = &mesh.look;
        let set = |cap: u32, on: bool| unsafe { if on { gl.enable(cap) } else { gl.disable(cap) } };
        unsafe {
            gl.use_program(Some(p.id));
            gl.bind_vertex_array(Some(m.array));
            set(glow::CULL_FACE, look.flags2 & flag::DOUBLE_SIDED == 0);
            set(glow::DEPTH_TEST, look.flags1 & flag::DEPTH_TEST != 0);
            gl.depth_mask(look.flags2 & flag::DEPTH_WRITE != 0 && look.kind != Kind::Haze);
            set(glow::POLYGON_OFFSET_FILL, look.flags1 & flag::DECAL != 0);
            let mut has = 0u32;
            for slot in (0..8).filter(|&s| uses_slot(look, s)) {
                let (texture, own, two_channels) = self.pick(look, mesh, slot);
                has |= u32::from(own) << slot;
                if slot == 1 {
                    gl.uniform_1_i32(p.at("u_two_channels"), i32::from(two_channels));
                }
                gl.active_texture(glow::TEXTURE0 + slot as u32);
                gl.bind_texture(if is_cube(look, slot) { glow::TEXTURE_CUBE_MAP } else { glow::TEXTURE_2D }, texture);
                // A palette does not repeat: its first row would mix with the last one.
                let clamp = if look.kind == Kind::Effect && slot == 1 { 0 } else { look.clamp.min(3) };
                gl.bind_sampler(slot as u32, Some(self.samplers[clamp as usize]));
            }
            gl.uniform_1_u32(p.at("u_has"), has);
            gl.uniform_4_f32_slice(p.at("u_uv"), &look.uv);
            gl.uniform_1_u32(p.at("u_flags1"), look.flags1);
            gl.uniform_1_u32(p.at("u_flags2"), look.flags2);
            gl.uniform_1_f32(p.at("u_alpha"), look.alpha);
            gl.uniform_1_f32(p.at("u_haze"), look.haze);
            gl.uniform_4_f32_slice(p.at("u_emissive"), &look.emissive);
            let test = if look.alpha_flags & 0x200 != 0 { i32::from(look.alpha_flags >> 10 & 7) } else { 0 };
            gl.uniform_1_i32(p.at("u_test"), test);
            gl.uniform_1_f32(p.at("u_threshold"), look.alpha_threshold);
            if look.kind == Kind::Effect {
                gl.uniform_4_f32_slice(p.at("u_falloff"), &look.falloff);
            } else {
                gl.uniform_4_f32_slice(p.at("u_specular"), &look.specular);
                gl.uniform_1_f32(p.at("u_glossiness"), look.glossiness);
                gl.uniform_1_f32(p.at("u_env_scale"), look.env_scale);
                gl.uniform_3_f32_slice(p.at("u_tint"), &look.tint);
                gl.uniform_1_i32(p.at("u_land"), i32::from(look.land));
                gl.uniform_1_i32(p.at("u_tone"), look.tone);
            }
        }
    }
}

/// A mesh in its place.
struct One<'a> {
    m: &'a GpuModel,
    mesh: &'a GpuMesh,
    world: Mat4,
    center: Vec3,
    radius: f32,
    fade: f32,
    hole: [f32; 4],
    /// The places and the corner they are counted from.
    crowd: Option<(&'a GpuCrowd, Vec3)>,
    water: Option<&'a Arc<WaterLook>>,
}

/// Whether the shader reads this texture slot (the others are not loaded).
fn uses_slot(l: &Look, slot: usize) -> bool {
    match (l.kind, slot) {
        (Kind::Effect, _) => slot < 2,
        (Kind::Water, _) => false,
        (Kind::Haze, _) => slot == 1 || slot == 0 && l.alpha_flags & 0x200 != 0,
        (_, 0 | 1) => true,
        (_, 2) => l.flags2 & flag::GLOW_MAP != 0,
        (_, 4 | 5) => l.flags1 & (flag::ENVIRONMENT | flag::EYE_ENVIRONMENT) != 0 && l.env_scale > 0.0,
        (_, 3 | 6) => l.tone == 2,
        (_, 7) => l.flags1 & flag::MODEL_NORMALS != 0,
        _ => false,
    }
}

fn is_cube(l: &Look, slot: usize) -> bool {
    l.kind == Kind::Lighting && slot == 4
}
