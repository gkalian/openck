//! Render Window: the cell in 3D, where references are chosen, moved, copied and deleted
//! (docs/ck/render-window.md, docs/decisions/0016-render.md).
//!
//! The scene is drawn relative to [`RenderWindow::origin`], the corner of the middle cell: at the edge of a world `f32`
//! is too coarse for a smooth picture. Transforms of references stay in the game's coordinates.

mod actors;
mod extra;
mod filter;
mod flow;
mod gizmo;
mod input;
pub mod keys;
mod land;
mod lines;
mod moves;
mod lod;
mod navmesh;
mod picture;
mod primitives;

pub use filter::SceneInfo;
pub use picture::{Adapter, Weather};
pub use primitives::Make;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Pos2, RichText};
use glam::{Mat4, Vec3};
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{BaseKind, Climate, LampPart, Light, OCCLUSION, Primitive, SceneBase, SceneCell, SceneLand, SceneSky, Shape};
use openck_session::{RowState, Session, WaterLook};
use openck_world::Transform;

use crate::cells::DEFAULT_CELL_NAME;
use crate::i18n::tl;
use crate::objects::Action;
use crate::ref_pick::Want;
use crate::render::camera::Camera;
use crate::render::made::{self, CELL};
use crate::render::pick::Ray;
use crate::render::{ModelId, ModelState, Renderer, Target};
use gizmo::Tool;
use moves::{Places, Quick};
pub use navmesh::{NavAct, Paint, generation_fields};

const RED: Color32 = Color32::from_rgb(200, 60, 40);
/// How long a frame may build landscapes.
const LAND_TIME: Duration = Duration::from_millis(12);
/// Cells round the middle one: the game's uGridsToLoad is 5.
const RADIUS: i32 = 2;

/// What the menu and the toolbars of the main window ask this one for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    /// A switch of [`TOGGLES`] by its label.
    Show(&'static str),
    NextAngle,
    Top,
    Refresh,
    SnapGrid,
    SnapAngle,
    LocalAxes,
    Cut,
    Copy,
    Paste,
    PasteInPlace,
    Duplicate,
    Landscape,
    Navmesh,
    Nav(NavAct),
    /// A primitive; the application asks for its form first if it needs one.
    Make(Make, Shape),
    /// Only rooms and portals are taken by the mouse.
    PortalMode,
    Portal,
    LinkPortal,
    DetachPortal,
    JoinRooms,
}

/// What the window asks the application for.
#[derive(Default)]
pub struct Outcome {
    pub action: Option<Action>,
    /// The session has changed.
    pub changed: bool,
    pub error: Option<String>,
    /// Another reference has become the last selected one.
    pub picked: Option<GlobalId>,
    /// The reference chosen in answer to [`RenderWindow::picking`]; `Some(None)`: a double click beside those that suit.
    pub target: Option<Option<GlobalId>>,
    /// Reference Batch Action is asked for.
    pub batch: bool,
    /// A window of the application is asked for.
    pub ask: Option<crate::commands::Cmd>,
    /// For the status line.
    pub note: Option<&'static str>,
}

/// One reference of the scene.
struct Item {
    form: GlobalId,
    base: Option<GlobalId>,
    kind: BaseKind,
    at: Transform,
    world: Mat4,
    /// `None`: drawn as a box.
    model: Option<ModelId>,
    /// The box in the object's axes until the model is loaded, or for one without a model.
    bounds: (Vec3, Vec3),
    light: Option<Light>,
    primitive: Option<Primitive>,
    /// How it looks, for water.
    water: Option<Arc<WaterLook>>,
    /// The type of the base object.
    sig: Option<Sig>,
}

struct Ground {
    land: SceneLand,
    model: ModelId,
    grass: extra::Grown,
}

/// The switches of the View menu.
#[derive(Clone, Copy)]
struct Show {
    markers: bool,
    light_markers: bool,
    sound_markers: bool,
    trees: bool,
    leaves: bool,
    grass: bool,
    collision: bool,
    occlusion: bool,
    objects: bool,
    /// Everything that stands in the cells.
    all: bool,
    land: bool,
    water: bool,
    /// The fog of a weather, and of an interior: in the CK (2026-12-30) there was none inside.
    fog: bool,
    fog_inside: bool,
    sky: bool,
    /// The image space of the place.
    image: bool,
    bright: bool,
    /// Actors have bodies instead of boxes.
    bodies: bool,
    /// Lamps flicker.
    animate: bool,
    borders: bool,
    /// What the game shows beyond the loaded cells.
    lod: bool,
    /// It is shown in the loaded cells too.
    lod_here: bool,
    radii: bool,
    primitives: bool,
    wireframe: bool,
    /// Only the middle cell.
    single: bool,
    /// The sun throws shadows.
    shadows: bool,
    /// Rain and snow of the weather.
    rain: bool,
    /// Lines of the snap, seen only without perspective.
    grid: bool,
}

impl Default for Show {
    fn default() -> Self {
        Show {
            markers: true,
            light_markers: true,
            sound_markers: true,
            trees: true,
            leaves: true,
            grass: false,
            collision: false,
            occlusion: true,
            objects: true,
            all: true,
            land: true,
            water: true,
            fog: true,
            fog_inside: false,
            sky: true,
            image: true,
            bright: false,
            bodies: true,
            animate: false,
            borders: false,
            radii: false,
            primitives: true,
            wireframe: false,
            lod: false,
            lod_here: false,
            single: false,
            shadows: true,
            rain: true,
            grid: false,
        }
    }
}

/// Ctrl, Alt, Shift.
type Mods = (bool, bool, bool);
const PLAIN: Mods = (false, false, false);
const CTRL: Mods = (true, false, false);
const ALT: Mods = (false, true, false);
const SHIFT: Mods = (false, false, true);

struct Toggle {
    label: &'static str,
    field: fn(&mut Show) -> &mut bool,
}

const TOGGLES: [Toggle; 29] = [
    Toggle { label: "Markers", field: |s| &mut s.markers },
    Toggle { label: "Light markers", field: |s| &mut s.light_markers },
    Toggle { label: "Sound markers", field: |s| &mut s.sound_markers },
    Toggle { label: "Trees", field: |s| &mut s.trees },
    Toggle { label: "Leaves", field: |s| &mut s.leaves },
    Toggle { label: "Grass", field: |s| &mut s.grass },
    Toggle { label: "Collision Geometry", field: |s| &mut s.collision },
    Toggle { label: "Occlusion Planes", field: |s| &mut s.occlusion },
    Toggle { label: "Bodies of actors", field: |s| &mut s.bodies },
    Toggle { label: "Objects", field: |s| &mut s.all },
    Toggle { label: "Other objects", field: |s| &mut s.objects },
    Toggle { label: "Triggers and planes", field: |s| &mut s.primitives },
    Toggle { label: "Landscape", field: |s| &mut s.land },
    Toggle { label: "Water", field: |s| &mut s.water },
    Toggle { label: "Fog", field: |s| &mut s.fog },
    Toggle { label: "Fog in interiors", field: |s| &mut s.fog_inside },
    Toggle { label: "Sky", field: |s| &mut s.sky },
    Toggle { label: "Image space", field: |s| &mut s.image },
    Toggle { label: "Bright lights", field: |s| &mut s.bright },
    Toggle { label: "Animated lights", field: |s| &mut s.animate },
    Toggle { label: "Cell borders", field: |s| &mut s.borders },
    Toggle { label: "Distant LOD", field: |s| &mut s.lod },
    Toggle { label: "LOD in the loaded cells", field: |s| &mut s.lod_here },
    Toggle { label: "Light radius", field: |s| &mut s.radii },
    Toggle { label: "Wireframe", field: |s| &mut s.wireframe },
    Toggle { label: "Single cell", field: |s| &mut s.single },
    Toggle { label: "Shadows", field: |s| &mut s.shadows },
    Toggle { label: "Precipitation", field: |s| &mut s.rain },
    Toggle { label: "Grid", field: |s| &mut s.grid },
];

struct Snap {
    move_on: bool,
    turn_on: bool,
    /// Game units; the CK's iSnap Grid.
    grid: f32,
    /// Degrees; the CK's iSnap Angle.
    angle: f32,
    /// The grid and the angles are those of this reference.
    to: Option<GlobalId>,
}

/// What the pressed button does until it is released.
enum Drag {
    /// The right button on an empty place.
    Orbit,
    /// Choose with a frame.
    Frame(Pos2),
    /// Along one axis, by the parameter of its line.
    Along { from: Places, start: f32, pivot: Vec3, axis: Vec3, world: bool },
    /// In the horizontal plane through the grabbed point.
    Plane { from: Places, start: Vec3 },
    /// `by_ring`: the pointer goes round the pivot, otherwise its way to the side counts.
    Turn { from: Places, pivot: Vec3, axis: Vec3, angle: f32, by_ring: bool },
    Scale { from: Places, way: f32 },
    /// The light of lamps with their radii; `from` are the others, which are scaled.
    Lamp { lamps: Vec<(GlobalId, f32)>, part: LampPart, from: Places, way: f32 },
    /// The size of a primitive along one of its axes.
    Size { form: GlobalId, from: [f32; 3], pivot: Vec3, axis: usize, dir: Vec3, start: f32 },
}

pub struct RenderWindow {
    cell: Option<GlobalId>,
    origin: Vec3,
    cells: Vec<SceneCell>,
    /// Built landscapes by cell.
    lod: lod::Lod,
    ground: HashMap<GlobalId, Ground>,
    solid: extra::Solid,
    actors: actors::Actors,
    water: Option<ModelId>,
    items: Vec<Item>,
    index: HashMap<GlobalId, usize>,
    /// The session's generation the scene was read in.
    read: Option<u64>,
    /// The scene could not be read in this generation.
    failed: Option<(u64, String)>,
    /// Look at this when the scene is read; for a cell itself, at its middle.
    look_at: Option<GlobalId>,
    /// Markers of teleports: the number of the item in the scene and the door whose teleport it is.
    arrivals: HashMap<GlobalId, GlobalId>,
    /// The marker of this door is to be shown after the scene is read.
    look_arrival: Option<GlobalId>,
    camera: Camera,
    /// In the order of choosing: the last one leads.
    selection: Vec<GlobalId>,
    /// A double click names a reference that suits another window instead of opening it.
    pub picking: Option<Want>,
    /// What is under the pointer suits.
    aimed: bool,
    /// 1 seen through, 2 hidden.
    veiled: HashMap<GlobalId, u8>,
    tool: Option<Tool>,
    /// The handles go along the axes of the last selected reference.
    local: bool,
    snap: Snap,
    show: Show,
    drag: Option<Drag>,
    /// A primitive to be drawn out.
    new: Option<primitives::New>,
    portal_mode: bool,
    /// What the next click on a reference tells.
    aim: Option<keys::Aim>,
    /// The next cells are read when the camera goes into them.
    follow: bool,
    pub keys: keys::Keys,
    clipboard: Places,
    /// The place under the pointer when the menu was opened.
    spot: Option<Vec3>,
    seed: u32,
    /// Shown or not, by [`filter::KINDS`].
    kinds: [bool; filter::KINDS.len()],
    /// What the mouse takes, by [`filter::PICKED`].
    picks: [filter::Pick; filter::PICKED.len()],
    /// What a click puts, from the Object Palette; Escape asks to end it.
    pub palette: Option<openck_session::PaletteItem>,
    pub palette_end: bool,
    /// Seconds, for the lamps that burn unevenly.
    clock: f32,
    room_light: picture::RoomLight,
    target: Option<(Target, egui::TextureId)>,
    /// From the windows of a weather and of an image space modifier that ask to be shown here.
    pub weather: Option<Weather>,
    /// The sky of the open cell.
    sky: Option<SceneSky>,
    /// For a weather shown without a cell.
    climate: Climate,
    /// The time of the day, 0..24.
    pub hour: f32,
    /// The camera to begin with, once: yaw and pitch in degrees, the distance.
    pub start: Option<[f32; 3]>,
    pub effect: Option<Adapter>,
    land: land::LandEdit,
    nav: navmesh::NavEdit,
}

impl Default for RenderWindow {
    fn default() -> Self {
        RenderWindow {
            cell: None,
            origin: Vec3::ZERO,
            cells: Vec::new(),
            lod: Default::default(),
            ground: HashMap::new(),
            solid: Default::default(),
            actors: Default::default(),
            water: None,
            items: Vec::new(),
            index: HashMap::new(),
            read: None,
            failed: None,
            look_at: None,
            arrivals: HashMap::new(),
            look_arrival: None,
            camera: Camera::default(),
            selection: Vec::new(),
            picking: None,
            aimed: false,
            veiled: HashMap::new(),
            tool: Some(Tool::Move),
            local: false,
            snap: Snap { move_on: false, turn_on: false, grid: 64.0, angle: 45.0, to: None },
            show: Show::default(),
            drag: None,
            new: None,
            portal_mode: false,
            aim: None,
            follow: true,
            keys: Default::default(),
            clipboard: Vec::new(),
            spot: None,
            seed: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos() | 1),
            kinds: [true; filter::KINDS.len()],
            picks: Default::default(),
            palette: None,
            palette_end: false,
            clock: 0.0,
            room_light: Default::default(),
            target: None,
            weather: None,
            sky: None,
            climate: Climate::default(),
            hour: 10.0,
            start: None,
            effect: None,
            land: land::LandEdit::default(),
            nav: navmesh::NavEdit::default(),
        }
    }
}

/// The box of a reference whose model is not known.
fn default_box(sig: Option<Sig>) -> (Vec3, Vec3) {
    match sig.map(|s| s.0) {
        // A man's height.
        Some([b'N', b'P', b'C', b'_'] | [b'L', b'V', b'L', b'N']) => (Vec3::new(-20.0, -20.0, 0.0), Vec3::new(20.0, 20.0, 128.0)),
        _ => (Vec3::splat(-16.0), Vec3::splat(16.0)),
    }
}

fn corner(grid: (i32, i32)) -> Vec3 {
    Vec3::new(grid.0 as f32, grid.1 as f32, 0.0) * CELL
}

impl RenderWindow {
    /// Forget the session; the switches and the snap stay. The renderer drops its models by itself.
    pub fn reset(&mut self) {
        let old = std::mem::take(self);
        let (land, nav) = (old.land.kept(), old.nav.kept());
        *self = RenderWindow { tool: old.tool, local: old.local, snap: Snap { to: None, ..old.snap }, follow: old.follow, keys: old.keys, show: old.show, hour: old.hour, start: old.start, target: old.target, land, nav, ..Default::default() };
    }

    /// Open a cell, or the cell of a reference with the camera on it. `false` if the set has no such place.
    pub fn go_to(&mut self, s: &mut Session, g: GlobalId) -> bool {
        let Ok(w) = s.build_world() else { return false };
        let cell = match w.refs.get(&g) {
            Some(r) => w.shown_cell(r).unwrap_or(r.cell),
            None => g,
        };
        if s.scene_cells(cell, 0).is_empty() {
            return false;
        }
        self.cell = Some(cell);
        self.read = None;
        self.failed = None;
        self.look_at = Some(g);
        self.drag = None;
        self.new = None;
        self.selection = if g == cell { Vec::new() } else { vec![g] };
        true
    }

    /// Show the place where the teleport of a door leads; the other door if there is no marker yet.
    pub fn go_to_arrival(&mut self, s: &mut Session, door: GlobalId) -> bool {
        let Some(to) = s.open_form(door).ok().and_then(|f| f.teleport()?.door) else { return false };
        let ok = self.go_to(s, to);
        self.look_arrival = ok.then_some(door);
        ok
    }

    /// Choose a reference of the scene, as Cell View does; one that is not there changes nothing.
    pub fn select(&mut self, g: GlobalId) {
        if self.index.contains_key(&g) && self.primary() != Some(g) {
            self.selection = vec![g];
        }
    }

    /// Follow Cell View: its chosen references, the leading one first.
    pub fn select_all(&mut self, refs: &[GlobalId]) {
        let mut v: Vec<GlobalId> = refs.iter().rev().copied().filter(|g| self.index.contains_key(g)).collect();
        if v.len() < 2 {
            v.truncate(1);
            v.into_iter().for_each(|g| self.select(g));
        } else {
            self.selection = v;
        }
    }

    /// Landscapes are still being built.
    pub fn busy(&self) -> bool {
        self.cell.is_some()
            && self.failed.is_none()
            && (self.read.is_none() || self.cells.iter().any(|c| c.land.is_some() && !self.ground.contains_key(&c.form)))
    }

    /// A reference can be pointed at: there is a cell, and the mouse is not taken by another mode.
    pub fn can_pick(&self) -> bool {
        self.cell.is_some() && self.failed.is_none() && !self.land_mode() && !self.nav_mode()
    }

    /// The selected references, the leading one first.
    pub fn selected(&self) -> Vec<GlobalId> {
        self.selection.iter().rev().copied().filter(|g| !self.arrivals.contains_key(g)).collect()
    }

    /// The door a marker of a teleport belongs to, any other reference itself.
    fn owner(&self, g: GlobalId) -> GlobalId {
        self.arrivals.get(&g).copied().unwrap_or(g)
    }

    /// The selection without markers of teleports, which are not references.
    fn only_refs(&self) -> Places {
        self.chosen().into_iter().filter(|x| !self.arrivals.contains_key(&x.0)).collect()
    }

    fn primary(&self) -> Option<GlobalId> {
        self.selection.last().copied()
    }

    fn item(&self, g: GlobalId) -> Option<&Item> {
        self.index.get(&g).map(|&i| &self.items[i])
    }

    /// The selected references with their transforms.
    fn chosen(&self) -> Places {
        self.selection.iter().filter_map(|&g| Some((g, self.item(g)?.at))).collect()
    }

    /// Show references in new places; the session does not know of it yet.
    fn put(&mut self, places: &[(GlobalId, Transform)]) {
        for (g, t) in places {
            if let Some(&i) = self.index.get(g) {
                let it = &mut self.items[i];
                it.at = *t;
                it.world = moves::matrix(t, self.origin);
            }
        }
    }

    /// Write the places to the plugin as one undo step.
    fn commit(&mut self, s: &mut Session, places: &[(GlobalId, Transform)], out: &mut Outcome) {
        if places.is_empty() {
            return;
        }
        self.put(places);
        let (marks, refs): (Places, Places) = places.iter().partition(|x| self.arrivals.contains_key(&x.0));
        // A marker has no scale.
        let marks: Places = marks.into_iter().map(|(g, t)| (self.arrivals[&g], Transform { scale: 1.0, ..t })).collect();
        let r = s.move_with_arrivals(&refs, &marks);
        self.done(r.map(|changed| out.changed |= changed), out);
    }

    fn done<T>(&mut self, r: Result<T, openck_session::Error>, out: &mut Outcome) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                out.error = Some(e.to_string());
                // The picture may be ahead of the data.
                self.read = None;
                None
            }
        }
    }

    fn read_scene(&mut self, s: &mut Session, r: &mut Renderer, generation: u64) {
        let Some(cell) = self.cell else { return };
        if self.read == Some(generation) || self.failed.as_ref().is_some_and(|(g, _)| *g == generation) {
            return;
        }
        self.failed = s.build_world().err().map(|e| (generation, e.to_string()));
        let list = s.scene_cells(cell, if self.show.single { 0 } else { RADIUS });
        if self.failed.is_none() && list.is_empty() {
            self.failed = Some((generation, tl("no such cell").into()));
        }
        self.drag = None;
        self.forget_stroke();
        self.items.clear();
        self.index.clear();
        self.arrivals.clear();
        self.cells.clear();
        if self.failed.is_some() {
            return;
        }
        let mut bases: HashMap<GlobalId, SceneBase> = HashMap::new();
        self.cells = list.into_iter().filter_map(|c| s.scene_cell(c, &mut bases)).collect();
        let origin = self.cells.iter().find(|c| c.form == cell).and_then(|c| c.grid).map_or(Vec3::ZERO, corner);
        self.camera.target += self.origin - origin;
        self.origin = origin;
        let models: HashMap<GlobalId, Option<ModelId>> =
            bases.iter().map(|(g, b)| (*g, b.model.as_ref().map(|m| r.model(m)))).collect();
        for i in self.cells.iter_mut().flat_map(|c| std::mem::take(&mut c.refs)) {
            let base = i.base.and_then(|b| bases.get(&b));
            let sig = base.map(|b| b.sig);
            self.index.insert(i.form, self.items.len());
            self.items.push(Item {
                form: i.form,
                base: i.base,
                kind: base.map_or(BaseKind::Object, |b| b.kind),
                at: i.transform,
                world: moves::matrix(&i.transform, origin),
                model: i.base.and_then(|b| models[&b]),
                bounds: base.and_then(|b| b.bounds).map_or_else(|| default_box(sig), |(lo, hi)| (lo.into(), hi.into())),
                light: base.and_then(|b| b.light).map(|l| Light { radius: (l.radius + i.radius).max(0.0), fade: (l.fade + i.fade).max(0.0), ..l }),
                water: base.and_then(|b| b.water.clone()),
                primitive: i.primitive,
                sig,
            });
        }
        self.read_arrivals(s, r);
        self.sky = s.scene_sky(cell);
        // A landscape is built again only if it has changed.
        let cells = &self.cells;
        self.ground.retain(|g, old| {
            let keep = cells.iter().any(|c| c.form == *g && c.land.as_ref() == Some(&old.land));
            if !keep {
                r.free(old.model);
                std::mem::take(&mut old.grass).free(r);
            }
            keep
        });
        let index = &self.index;
        self.selection.retain(|g| index.contains_key(g));
        self.read = Some(generation);
        if let Some(door) = self.look_arrival.take()
            && let Some(g) = self.arrivals.iter().find(|x| *x.1 == door).map(|x| *x.0)
        {
            self.look_at = Some(g);
            self.selection = vec![g];
        }
        if let Some(g) = self.look_at.take() {
            self.look(g);
            if let Some([yaw, pitch, distance]) = self.start.take() {
                (self.camera.yaw, self.camera.pitch, self.camera.distance) = (yaw.to_radians(), pitch.to_radians(), distance);
            }
        }
    }

    /// The markers of teleports, as the CK puts them by the doors.
    fn read_arrivals(&mut self, s: &Session, r: &mut Renderer) {
        let doors: Vec<GlobalId> = self.items.iter().filter(|i| i.sig == Some(Sig(*b"DOOR"))).map(|i| i.form).collect();
        for door in doors {
            let Some((from, at)) = s.arrival(door) else { continue };
            // No plugin has the number 0xFF; the same door has the same one the next time, so that it stays selected.
            let mut g = GlobalId(0xFF00_0000 | from.0);
            while self.arrivals.contains_key(&g) {
                g = GlobalId(0xFF00_0000 | g.0.wrapping_add(1));
            }
            self.arrivals.insert(g, from);
            self.index.insert(g, self.items.len());
            self.items.push(Item {
                form: g,
                base: None,
                kind: BaseKind::Marker,
                at,
                world: moves::matrix(&at, self.origin),
                model: Some(r.model(&Session::arrival_model())),
                bounds: default_box(None),
                light: None,
                primitive: None,
                water: None,
                sig: None,
            });
        }
    }

    fn build_ground(&mut self, r: &mut Renderer) {
        let start = Instant::now();
        for c in &self.cells {
            let (Some(land), Some(grid)) = (&c.land, c.grid) else { continue };
            if self.ground.contains_key(&c.form) {
                continue;
            }
            match r.make(&made::land(land, grid)) {
                Ok(model) => {
                    self.ground.insert(c.form, Ground { land: land.clone(), model, grass: Default::default() });
                }
                Err(e) => {
                    self.failed = Some((self.read.unwrap_or(0), e));
                    return;
                }
            }
            if start.elapsed() > LAND_TIME {
                return;
            }
        }
    }

    /// Put the camera before a reference or over the middle of the cell.
    fn look(&mut self, g: GlobalId) {
        if let Some(it) = self.item(g) {
            let (lo, hi) = it.bounds;
            let radius = ((hi - lo).length() * 0.5 * it.at.scale).clamp(60.0, 4000.0);
            let center = it.world.transform_point3((lo + hi) * 0.5);
            self.camera.focus(center, radius * 1.6);
            return;
        }
        let middle = self.cells.iter().find(|c| Some(c.form) == self.cell);
        let (target, distance) = match middle.and_then(|c| c.grid) {
            Some(_) => {
                let z = middle.and_then(|c| c.land.as_ref()).and_then(|l| l.heights.get(l.heights.len() / 2)).copied();
                (Vec3::new(CELL * 0.5, CELL * 0.5, z.unwrap_or(0.0)), 3000.0)
            }
            None => {
                let n = self.items.len().max(1) as f32;
                (self.items.iter().map(|i| i.world.w_axis.truncate()).sum::<Vec3>() / n, 1200.0)
            }
        };
        self.camera = Camera { target, yaw: 0.0, pitch: -0.5, distance, ortho: self.camera.ortho };
    }

    /// The camera has gone into the next cell of the world: make it the middle one.
    fn follow_camera(&mut self, s: &Session) {
        if !self.follow || self.drag.is_some() || self.drawing() || self.show.single || self.read.is_none() {
            return;
        }
        let Some(cell) = self.cell.filter(|c| self.cells.iter().any(|x| x.form == *c && x.grid.is_some())) else { return };
        let t = self.camera.target;
        // Beyond the border by a quarter of a cell, so that a camera over the border does not swing the scene.
        if (t.truncate() - CELL * 0.5).abs().max_element() < CELL * 0.75 {
            return;
        }
        if let Some(next) = s.cell_for(cell, (t + self.origin).to_array()).filter(|n| *n != cell) {
            self.cell = Some(next);
            self.read = None;
        }
    }

    fn visible(&self, it: &Item) -> bool {
        let kind = match it.kind {
            _ if it.primitive.is_some() && it.base == Some(OCCLUSION) => self.show.occlusion && self.show.primitives,
            _ if it.primitive.is_some() => self.show.primitives,
            BaseKind::Object => self.show.objects,
            BaseKind::Tree => self.show.trees,
            BaseKind::Marker => self.show.markers,
            BaseKind::LightMarker => self.show.light_markers,
            BaseKind::SoundMarker => self.show.sound_markers,
        };
        kind && self.show.all && self.kind_shown(it) && self.veiled.get(&it.form) != Some(&2)
    }

    /// The model to draw for an item: the CK's error marker for one that cannot be read, `None` for a box.
    fn model_of(it: &Item, r: &mut Renderer) -> Option<ModelId> {
        let id = it.model.filter(|_| it.primitive.is_none())?;
        if matches!(r.state(id), ModelState::Failed(_)) {
            return Some(r.model(&Session::error_model()));
        }
        Some(id)
    }

    /// The box of an item in its own axes.
    fn box_of(&self, it: &Item, r: &mut Renderer) -> (Vec3, Vec3) {
        if let Some(p) = it.primitive {
            let h = Vec3::from(p.half);
            return (-h, h);
        }
        if let Some(b) = self.body_of(it) {
            return b.bounds(r).unwrap_or(it.bounds);
        }
        match Self::model_of(it, r).map(|id| r.state(id)) {
            Some(ModelState::Ready { bounds: Some(b), .. }) => b,
            _ => it.bounds,
        }
    }

    pub fn title(&self, s: &Session) -> String {
        let Some(c) = self.cell else { return tl("Render Window").to_string() };
        let edid = s.editor_id(c);
        let name = if edid.is_empty() { DEFAULT_CELL_NAME } else { &edid };
        match self.cells.iter().find(|x| x.form == c).and_then(|x| x.grid) {
            Some((x, y)) => format!("{}: {name} ({x}, {y})", tl("Render Window")),
            None => format!("{}: {name}", tl("Render Window")),
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, s: &mut Session, r: &mut Renderer, frame: &mut eframe::Frame, generation: u64) -> Outcome {
        let mut out = Outcome::default();
        let before = self.primary();
        self.read_scene(s, r, generation);
        self.build_ground(r);
        self.read_navmeshes(s);
        self.read_lod(s, r);
        self.read_grass(s, r);
        self.read_solid(s, r);
        self.read_actors(s, r);
        self.clock = ui.input(|i| i.time % 3600.0) as f32;
        if self.busy() || self.extra_busy() || self.actors_busy() || self.show.animate {
            ui.ctx().request_repaint();
        }
        // The status line is below, the picture takes the rest.
        let line = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let size = (ui.available_size() - egui::vec2(0.0, line)).max(egui::vec2(320.0, 200.0));
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        match (&self.cell, &self.failed) {
            (None, _) => {
                let text = tl("Double-click a cell in Cell View");
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::default(), ui.visuals().weak_text_color());
            }
            (_, Some((_, e))) => {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, e, egui::FontId::default(), RED);
            }
            _ => {
                let picking = self.picking.is_some();
                self.input(ui, &resp, s, r, &mut out);
                self.follow_camera(s);
                self.picture(ui, rect, &resp, r, frame);
                // The right button paints in the landscape mode and makes vertices in the navmesh mode.
                // While a reference is pointed at it cancels.
                if !self.land_mode() && !self.nav_mode() && !picking {
                    resp.context_menu(|ui| self.menu(ui, s, r, &mut out));
                }
            }
        }
        let text = RichText::new(self.status(s));
        // On one line whatever it says: the picture has already taken the rest of the window.
        ui.add(egui::Label::new(if self.nav_is_wrong() { text.color(RED) } else { text }).truncate());
        if self.primary() != before {
            out.picked = self.primary();
        }
        out
    }

    /// The steps of the snap: the grid in game units, the angle in degrees.
    pub fn snap_steps(&mut self) -> [&mut f32; 2] {
        [&mut self.snap.grid, &mut self.snap.angle]
    }

    /// Whether a command can be given now, and whether it is on if it is a switch.
    pub fn state(&self, v: View) -> (bool, Option<bool>) {
        let scene = self.cell.is_some() && self.failed.is_none();
        let plain = scene && !self.land_mode() && !self.nav_mode();
        let some = plain && !self.selection.is_empty();
        match v {
            // `Show` is a table of functions to a field of a mutable one.
            View::Show(label) => {
                let mut copy = self.show;
                (true, TOGGLES.iter().find(|t| t.label == label).map(|t| *(t.field)(&mut copy)))
            }
            View::NextAngle | View::Top | View::Refresh => (scene, None),
            View::SnapGrid => (true, Some(self.snap.move_on)),
            View::SnapAngle => (true, Some(self.snap.turn_on)),
            View::LocalAxes => (true, Some(self.local)),
            View::Cut | View::Copy | View::Duplicate => (some, None),
            View::Paste | View::PasteInPlace => (plain && !self.clipboard.is_empty(), None),
            View::Landscape => (true, Some(self.land_mode())),
            View::Navmesh => (true, Some(self.nav_mode())),
            View::Nav(a) => (scene && self.nav_mode(), self.nav_down(a)),
            // Its buttons are on the toolbar of the navmesh.
            View::Make(Make::NavCut, _) => (scene && !self.land_mode(), None),
            View::Make(..) => (plain, None),
            View::PortalMode => (plain, Some(self.portal_mode)),
            View::Portal | View::LinkPortal | View::DetachPortal | View::JoinRooms => (some, None),
        }
    }

    /// Do what the menu or a toolbar asks for.
    pub fn run(&mut self, v: View, ctx: &egui::Context, s: &mut Session, r: &mut Renderer) -> Outcome {
        let mut out = Outcome::default();
        match v {
            View::Show(label) => self.flip(label),
            View::NextAngle => self.next_view(),
            View::Top => self.look_down(),
            View::Refresh => self.read = None,
            View::SnapGrid => self.snap.move_on = !self.snap.move_on,
            View::SnapAngle => self.snap.turn_on = !self.snap.turn_on,
            View::LocalAxes => self.local = !self.local,
            View::Cut => {
                self.copy(ctx);
                self.delete(s, &mut out);
            }
            View::Copy => self.copy(ctx),
            // There is no pointer over the scene: in front of the camera.
            View::Paste => self.paste(s, Some(self.camera.target), &mut out),
            View::PasteInPlace => self.paste(s, None, &mut out),
            View::Duplicate => {
                let places = self.chosen();
                self.add_copies(s, places, &mut out);
            }
            View::Landscape => self.set_land_mode(!self.land_mode(), Some(r)),
            View::Navmesh => self.set_nav_mode(!self.nav_mode(), Some(r)),
            View::Nav(a) => self.nav_act(a, s, r, &mut out),
            View::Make(what, shape) => return self.make(what, shape, None, s, r),
            View::PortalMode => self.portal_mode = !self.portal_mode,
            View::Portal | View::LinkPortal | View::DetachPortal | View::JoinRooms => self.rooms(v, s, &mut out),
        }
        out
    }

    pub fn flip(&mut self, label: &str) {
        if let Some(t) = TOGGLES.iter().find(|t| t.label == label) {
            let on = (t.field)(&mut self.show);
            *on = !*on;
            if t.label == "Single cell" {
                self.read = None;
            }
        }
    }

    fn switches(&mut self, ui: &mut egui::Ui) {
        for t in &TOGGLES {
            let on = (t.field)(&mut self.show);
            let key = self.keys.text(keys::Act::View(View::Show(t.label)));
            let label = if key.is_empty() { tl(t.label).to_string() } else { format!("{}  ({key})", tl(t.label)) };
            if ui.checkbox(on, label).changed() && t.label == "Single cell" {
                self.read = None;
            }
        }
        ui.checkbox(&mut self.camera.ortho, tl("Orthographic"));
        ui.separator();
        if ui.add_enabled(!self.veiled.is_empty(), egui::Button::new(tl("Show all hidden")).shortcut_text("Alt+1")).clicked() {
            self.veiled.clear();
            ui.close_menu();
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui, s: &mut Session, r: &mut Renderer, out: &mut Outcome) {
        // A key the user has given to it stands for the one written here.
        let keys = self.keys.clone();
        let item = |ui: &mut egui::Ui, on: bool, label: &'static str, key: &str| {
            let now = keys::KEYS.iter().position(|k| k.label == label).map(|i| keys.get(i).map(keys::Chord::text).unwrap_or_default());
            let hit = ui.add_enabled(on, egui::Button::new(tl(label)).shortcut_text(now.as_deref().unwrap_or(key))).clicked();
            if hit {
                ui.close_menu();
            }
            hit
        };
        if let Some(g) = self.primary() {
            let base = self.item(g).and_then(|i| i.base);
            ui.label(RichText::new(self.name(s, g)).strong());
            if item(ui, true, "Edit…", "") {
                out.action = Some(Action::Open(self.owner(g)));
            }
            if item(ui, base.is_some(), "Edit Base…", "") {
                out.action = base.map(Action::Open);
            }
            if item(ui, s.uses_ready(), "Use Info…", "") {
                out.action = Some(Action::UseInfo(self.owner(g)));
            }
            if item(ui, s.model_of(g).is_some(), "Preview", "") {
                out.action = Some(Action::Preview(self.owner(g)));
            }
            ui.separator();
            let several = self.selection.len() > 1;
            let mut quick = None;
            ui.add_enabled_ui(several, |ui| {
                ui.menu_button(tl("Align to the last selected"), |ui| {
                    let all = [
                        ("Position X", Quick::AlignPos(0)),
                        ("Position Y", Quick::AlignPos(1)),
                        ("Position Z", Quick::AlignPos(2)),
                        ("Position", Quick::AlignAllPos),
                        ("Rotation", Quick::AlignRotation),
                        ("Scale", Quick::AlignScale),
                    ];
                    for (label, q) in all {
                        if item(ui, true, label, "") {
                            quick = Some(q);
                        }
                    }
                });
            });
            for (label, key, q) in [
                ("Reset rotation", "Ctrl+K", Quick::ResetRotation),
                ("Reset scale", "", Quick::ResetScale),
                ("Random rotation", "", Quick::RandomTurn),
                ("Random scale", "", Quick::RandomScale),
            ] {
                if item(ui, true, label, key) {
                    quick = Some(q);
                }
            }
            if let Some(q) = quick {
                self.quick(s, q, out);
            }
            if item(ui, true, "Drop to the ground", "F") {
                self.drop_down(s, r, out);
            }
            ui.separator();
            if item(ui, true, "Reference Batch Action…", "-") {
                out.batch = true;
            }
            if item(ui, true, "Copy", "Ctrl+C") {
                self.copy(ui.ctx());
            }
            if item(ui, true, "Duplicate", "Ctrl+D") {
                let places = self.chosen();
                self.add_copies(s, places, out);
            }
            if item(ui, true, "Next visibility", "1") {
                self.veil();
            }
            if item(ui, true, "Delete", "Del") {
                self.delete(s, out);
            }
            ui.separator();
        }
        let can = !self.clipboard.is_empty();
        if item(ui, can && self.spot.is_some(), "Paste here", "Ctrl+V")
            && let Some(p) = self.spot
        {
            self.paste(s, Some(p), out);
        }
        if item(ui, can, "Paste in place", "Ctrl+Shift+V") {
            self.paste(s, None, out);
        }
        if item(ui, true, "Focus camera", "Shift+F") {
            self.focus();
        }
        ui.menu_button(tl("Display"), |ui| self.switches(ui));
    }

    /// The editor ID of a reference or of its base object.
    fn name(&self, s: &Session, g: GlobalId) -> String {
        if let Some(door) = self.arrivals.get(&g) {
            return format!("{} ({})", tl("Teleport Marker"), self.name(s, *door));
        }
        let base = self.item(g).and_then(|i| i.base);
        let edid = Some(s.editor_id(g)).filter(|e| !e.is_empty()).or_else(|| base.map(|b| s.editor_id(b))).unwrap_or_default();
        let star = if s.state_of(g) == RowState::Untouched { "" } else { " *" };
        format!("{edid} [{:08X}]{star}", g.0)
    }

    /// As the CK's status line: coordinates, the cell, the snap; then what is selected.
    fn status(&self, s: &Session) -> String {
        let Some(cell) = self.cell else { return String::new() };
        if self.land_mode() {
            return self.land_status(s);
        }
        if let Some(t) = self.new_status().filter(|_| self.nav_mode()) {
            return t;
        }
        if self.nav_mode() {
            return self.nav_status();
        }
        if self.picking.is_some() {
            return tl("Double-click the reference; Esc or a right click cancels").to_string();
        }
        if let Some(t) = self.new_status() {
            return t;
        }
        if let Some(a) = self.aim {
            let what = match a {
                keys::Aim::Snap => "Click the reference to snap to; Esc cancels",
                keys::Aim::Position => "Click the reference whose position to take; Esc cancels",
                keys::Aim::Rotation => "Click the reference whose rotation to take; Esc cancels",
            };
            return tl(what).to_string();
        }
        let chosen = self.primary().and_then(|g| Some((g, self.item(g)?)));
        let p = chosen.map_or(self.camera.eye() + self.origin, |(_, i)| Vec3::from(i.at.pos));
        let place = match self.cells.iter().any(|c| c.grid.is_some()) {
            true => Self::cell_text(p),
            false => s.editor_id(cell),
        };
        let mut t = format!("{:.0}, {:.0}, {:.0} ({place}) [{}: {}]", p.x, p.y, p.z, tl("Snap units"), self.snap.grid);
        if let Some(g) = self.snap.to.filter(|g| self.index.contains_key(g)) {
            t += &format!(" [{} {}]", tl("Snap reference"), self.name(s, g));
        }
        if let Some((g, i)) = chosen {
            // Without «-0.0».
            let d = i.at.degrees().map(|d| (d * 10.0).round() / 10.0 + 0.0);
            t += &format!("  {}  {:.1}°, {:.1}°, {:.1}°  ×{:.2}", self.name(s, g), d[0], d[1], d[2], i.at.scale);
            if let Some(p) = i.primitive {
                let [x, y, z] = p.half.map(|h| h * 2.0);
                t += &format!("  {x:.0}×{y:.0}×{z:.0}");
            }
            if self.selection.len() > 1 {
                t += &format!("  {}: {}", tl("Selected"), self.selection.len());
            }
        }
        t
    }

    fn quick(&mut self, s: &mut Session, what: Quick, out: &mut Outcome) {
        let mut seed = self.seed;
        let places = moves::quick(&self.chosen(), what, || {
            // xorshift
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1u32 << 24) as f32
        });
        self.seed = seed;
        self.commit(s, &places, out);
    }

    fn copy(&mut self, ctx: &egui::Context) {
        self.clipboard = self.only_refs();
        // egui reports Ctrl+V only when the system clipboard has a text.
        ctx.copy_text(self.selection.iter().map(|g| format!("{:08X}", g.0)).collect::<Vec<_>>().join("\n"));
    }

    fn paste(&mut self, s: &mut Session, at: Option<Vec3>, out: &mut Outcome) {
        let from = self.clipboard.clone();
        let delta = at.map_or(Vec3::ZERO, |p| p + self.origin - moves::pivot(&from));
        self.add_copies(s, moves::moved(&from, delta), out);
    }

    fn add_copies(&mut self, s: &mut Session, places: Places, out: &mut Outcome) {
        let places: Places = places.into_iter().filter(|x| !self.arrivals.contains_key(&x.0)).collect();
        let Some(cell) = self.cell.filter(|_| !places.is_empty()) else { return };
        let r = s.copy_refs(&places, cell);
        if let Some(new) = self.done(r, out) {
            self.adopt(new, out);
        }
    }

    /// Read the scene with new references in it and select them.
    fn adopt(&mut self, new: Vec<GlobalId>, out: &mut Outcome) {
        // They are not in the index until the scene is read again: `read_scene` keeps those it finds.
        self.selection = new;
        self.read = None;
        out.changed = true;
    }

    fn place(&mut self, s: &mut Session, base: GlobalId, at: Vec3, out: &mut Outcome) {
        let Some(cell) = self.cell else { return };
        let mut p = at + self.origin;
        if self.snap.move_on {
            p.x = moves::snap(p.x, self.snap.grid);
            p.y = moves::snap(p.y, self.snap.grid);
        }
        let r = s.place_ref(base, cell, Transform { pos: p.to_array(), rot: [0.0; 3], scale: 1.0 });
        if let Some(g) = self.done(r, out) {
            self.adopt(vec![g], out);
        }
    }

    /// Put the chosen object of the Object Palette where the pointer is.
    fn put_palette(&mut self, s: &mut Session, r: &mut Renderer, at: Vec3, out: &mut Outcome) {
        let (Some(i), Some(cell)) = (&self.palette, self.cell) else { return };
        let Some(base) = i.object else { return };
        // The slope by the ground on four sides, at the length of a point of the landscape.
        let height = |x: f32, y: f32| {
            let ray = Ray { origin: at + Vec3::new(x, y, 4096.0), dir: Vec3::NEG_Z };
            self.hit_land(r, &ray).map_or(at.z, |d| ray.origin.z - d)
        };
        let up = Vec3::new(height(-64.0, 0.0) - height(64.0, 0.0), height(0.0, -64.0) - height(0.0, 64.0), 128.0).normalize();
        let mut chance = [0.0; 6];
        for c in &mut chance {
            // Xorshift: the same numbers would show at once.
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 17;
            self.seed ^= self.seed << 5;
            *c = (self.seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
        }
        let t = i.stand((at + self.origin).to_array(), up.to_array(), chance);
        let made = s.place_ref(base, cell, t);
        if let Some(g) = self.done(made, out) {
            self.adopt(vec![g], out);
        }
    }

    fn delete(&mut self, s: &mut Session, out: &mut Outcome) {
        if self.selection.is_empty() {
            return;
        }
        // The others are deleted, as in the CK.
        let mut refs = self.selected();
        if refs.len() < self.selection.len() {
            out.error = Some(tl("A teleport marker is not deleted: take the teleport off the door.").into());
        }
        // Neither are the markers of doors and of journeys.
        refs.retain(|g| match s.undeletable(*g) {
            Some(what) => {
                out.error = Some(format!("{} {what}.", tl("You are not allowed to delete")));
                false
            }
            None => true,
        });
        if refs.is_empty() {
            return;
        }
        if refs.iter().any(|g| s.loc_ref_type(*g).is_some()) {
            out.action = Some(Action::DeleteRefs(refs));
            return;
        }
        let r = s.delete_refs(&refs);
        if self.done(r, out).is_some() {
            self.selection.clear();
            out.changed = true;
        }
    }

    /// As it is → seen through → hidden → as it is.
    fn veil(&mut self) {
        let Some(g) = self.primary() else { return };
        let next = (self.veiled.get(&g).unwrap_or(&0) + 1) % 3;
        for g in &self.selection {
            self.veiled.insert(*g, next);
        }
        self.veiled.retain(|_, v| *v != 0);
    }

    fn focus(&mut self) {
        if let Some(g) = self.primary().or(self.cell) {
            self.look(g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_have_their_own_fields() {
        let mut show = Show::default();
        for (i, a) in TOGGLES.iter().enumerate() {
            let on = (a.field)(&mut show);
            *on = !*on;
            assert!(TOGGLES[..i].iter().all(|b| b.label != a.label));
        }
        // Each switch has its own field: every value has turned over.
        assert!(!show.markers && !show.land && !show.fog && show.fog_inside && show.bright && show.single && show.wireframe && show.radii);
    }

    #[test]
    fn visibility() {
        let mut w = RenderWindow::default();
        let g = GlobalId(1);
        let it = Item {
            form: g,
            base: None,
            kind: BaseKind::Marker,
            at: Transform { pos: [0.0; 3], rot: [0.0; 3], scale: 1.0 },
            world: Mat4::IDENTITY,
            model: None,
            bounds: default_box(None),
            light: None,
            primitive: None,
            water: None,
            sig: Some(Sig(*b"STAT")),
        };
        assert!(w.pickable(&it));
        w.picks[1] = filter::Pick::Only;
        assert!(w.pickable(&it));
        w.picks = Default::default();
        w.picks[0] = filter::Pick::Only;
        assert!(w.pickable(&it), "the kind is a marker");
        w.picks[0] = filter::Pick::Plain;
        w.picks[1] = filter::Pick::Exclude;
        assert!(!w.pickable(&it));
        w.kinds[5] = false;
        assert!(!w.visible(&it));
        w.kinds[5] = true;
        assert!(w.visible(&it));
        w.selection = vec![g];
        w.veil();
        assert!(w.visible(&it));
        w.veil();
        assert!(!w.visible(&it));
        w.veil();
        assert!(w.visible(&it) && w.veiled.is_empty());
        w.show.markers = false;
        assert!(!w.visible(&it));
    }
}
