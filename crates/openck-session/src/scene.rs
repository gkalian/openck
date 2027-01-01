//! What the Render Window draws of a cell: references with their models, the landscape, water and light. No drawing here.

use std::collections::HashMap;
use std::sync::Arc;

use openck_esp::{Field, FormId, RecordFlags, Sig};
use openck_plugins::GlobalId;
use openck_world::bounds::{ERROR_MODEL, marker_model};
use openck_world::land::format::{Land, Layer, POINTS, QUAD_SIDE};
use openck_world::land::grass::{self, Grass, Tuft};
use openck_world::water::WaterLook;
use openck_world::{CellKind, INITIALLY_DISABLED, Transform, World};

use crate::Session;
use crate::folders::{find, u32_at};
use crate::model::ModelRef;

/// "Is Marker" of a base object (docs/formats/record-flags.md).
const IS_MARKER: u32 = 0x80_0000;

/// ⚠ The texture of a quadrant without a base layer: `Dirt02.dds`, which the CK also puts on the plane of its previews.
const DEFAULT_LAND: [&str; 2] = ["textures/landscape/dirt02.dds", "textures/landscape/dirt02_n.dds"];

/// `DefaultWater` of Skyrim.esm: for a cell and a world that name no water.
const DEFAULT_WATER: GlobalId = GlobalId(0x18);

/// What a base object is for the switches of the View menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BaseKind {
    /// Seen in the game.
    Object,
    Tree,
    /// Seen only in the editor.
    Marker,
    LightMarker,
    SoundMarker,
}

/// A light's sphere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub radius: f32,
    pub color: [u8; 3],
    /// How many times the colour is as bright (`FNAM`).
    pub fade: f32,
    /// It burns unevenly.
    pub swing: Option<Swing>,
}

/// How a lamp changes when lights are animated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    /// By chance, not in even waves.
    pub flicker: bool,
    pub slow: bool,
    pub period: f32,
    /// The part of the brightness that goes and comes.
    pub amount: f32,
}

impl Swing {
    /// The brightness at a moment, 1 on average; `own` tells the lamps apart. ⚠ By eye: the game's rule was not read.
    pub fn at(&self, seconds: f32, own: u32) -> f32 {
        let phase = (own % 1024) as f32 * 0.37;
        let turn = std::f32::consts::TAU * seconds / (self.period.clamp(0.1, 60.0) * if self.slow { 4.0 } else { 1.0 }) + phase;
        let wave = if self.flicker { (turn.sin() + (turn * 2.7).sin() * 0.6 + (turn * 5.3).sin() * 0.4) / 2.0 } else { turn.sin() };
        (1.0 + self.amount.clamp(0.0, 1.0) * wave).max(0.0)
    }
}

/// A base object as the scene shows it: one for all its references.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneBase {
    pub sig: Sig,
    pub edid: String,
    pub kind: BaseKind,
    /// `None`: nothing to draw (an actor, a leveled list, a trigger), the reference is shown as a box.
    pub model: Option<ModelRef>,
    /// OBND in the object's axes, if it is set and not empty.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    pub light: Option<Light>,
    /// The water type of an activator that is water (WNAM).
    pub water: Option<Arc<WaterLook>>,
}

/// The primitive of a trigger, an occlusion plane, a room or a portal (XPRM).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Primitive {
    pub half: [f32; 3],
    pub color: [f32; 3],
    /// 1 box, 2 sphere, 3 plane or portal ⚠.
    pub shape: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneRef {
    pub form: GlobalId,
    pub base: Option<GlobalId>,
    /// The cell its record lies in (the world's persistent cell for a persistent exterior reference).
    pub cell: GlobalId,
    pub transform: Transform,
    pub disabled: bool,
    pub persistent: bool,
    pub primitive: Option<Primitive>,
    /// Added to the radius of the lamp.
    pub radius: f32,
    /// Added to the brightness of the lamp.
    pub fade: f32,
}

/// A texture layer of a landscape quadrant.
#[derive(Clone, Debug, PartialEq)]
pub struct LandLayer {
    /// LTEX; `None`: the quadrant has no texture of its own here.
    pub texture: Option<GlobalId>,
    /// Paths by NIF slot.
    pub textures: [String; 8],
    /// The opacity at the 17 × 17 points of the quadrant; `None` for the base layer.
    pub opacity: Option<Vec<f32>>,
}

/// One kind of grass on the landscape of a cell, in the cell's own coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneGrass {
    pub form: GlobalId,
    pub model: ModelRef,
    pub tufts: Vec<Tuft>,
}

/// The landscape of a cell: 33 × 33 points, a row is Y, a column is X.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneLand {
    pub form: GlobalId,
    pub heights: Vec<f32>,
    pub normals: Option<Vec<[i8; 3]>>,
    pub colors: Option<Vec<[u8; 3]>>,
    /// Layers by quadrant, from the lowest; there is always a base one.
    pub quadrants: [Vec<LandLayer>; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneCell {
    pub form: GlobalId,
    /// The exterior cell's coordinates.
    pub grid: Option<(i32, i32)>,
    pub refs: Vec<SceneRef>,
    pub land: Option<SceneLand>,
    /// The water level of an exterior cell.
    pub water: Option<f32>,
    /// How this water looks.
    pub water_look: Option<Arc<WaterLook>>,
    /// The lighting of an interior.
    pub light: Option<openck_world::lighting::Lighting>,
    pub image: Option<crate::ImageSpace>,
    /// Those of the rooms of an interior.
    pub rooms: Option<crate::RoomImages>,
}

fn f32s<const N: usize>(b: &[u8], at: usize) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = f32::from_bits(u32_at(b, at + 4 * i)?);
    }
    Some(out)
}

pub(crate) fn primitive(d: &[u8]) -> Option<Primitive> {
    Some(Primitive { half: f32s(d, 0)?, color: f32s(d, 12)?, shape: u32_at(d, 28)? })
}

fn bounds(d: &[u8]) -> Option<([f32; 3], [f32; 3])> {
    let v: Vec<f32> = d.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b))).collect();
    let (lo, hi) = ([*v.first()?, *v.get(1)?, *v.get(2)?], [*v.get(3)?, *v.get(4)?, *v.get(5)?]);
    (lo != hi && (0..3).all(|i| lo[i] <= hi[i])).then_some((lo, hi))
}

impl Session {
    /// How a water type looks, with the paths of its textures as the models have them.
    pub fn water_look(&self, form: GlobalId) -> Option<Arc<WaterLook>> {
        let mut l = openck_world::water::look_of(&self.set, form)?;
        for path in l.noise.iter_mut().filter(|p| !p.is_empty()) {
            *path = crate::texture_path(path);
        }
        Some(Arc::new(l))
    }

    /// The water of a world seen from afar.
    pub fn lod_water(&self, world: GlobalId) -> Option<Arc<WaterLook>> {
        self.water_look(openck_world::water::lod_form(&self.set, world).unwrap_or(DEFAULT_WATER))
    }

    /// The cells drawn with `cell` in the middle: for an exterior the square of `radius` cells around it, by distance;
    /// for an interior the cell alone. The world's persistent cell has no place of its own: nothing.
    pub fn scene_cells(&self, cell: GlobalId, radius: i32) -> Vec<GlobalId> {
        let Some(w) = self.world() else { return Vec::new() };
        match w.cells.get(&cell).map(|c| c.kind) {
            Some(CellKind::Interior) => vec![cell],
            Some(CellKind::Exterior { world, x, y }) => {
                let mut near: Vec<(i32, i32)> =
                    (-radius..=radius).flat_map(|dy| (-radius..=radius).map(move |dx| (dx, dy))).collect();
                near.sort_by_key(|(dx, dy)| dx * dx + dy * dy);
                near.into_iter().filter_map(|(dx, dy)| w.cell_at(world, x + dx, y + dy)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// A cell for drawing. The base objects it meets are added to `bases`, which is kept between the cells. `None` if
    /// there is no such cell or the world index is not built.
    pub fn scene_cell(&self, cell: GlobalId, bases: &mut HashMap<GlobalId, SceneBase>) -> Option<SceneCell> {
        let w = self.world()?;
        let info = w.cells.get(&cell)?;
        let refs = w.refs_in(cell).into_iter().filter_map(|g| self.scene_ref(g, bases)).collect();
        Some(SceneCell {
            form: cell,
            grid: match info.kind {
                CellKind::Exterior { x, y, .. } => Some((x, y)),
                _ => None,
            },
            refs,
            land: w.land_of(cell).and_then(|g| self.scene_land(g)),
            water: openck_world::water::level(w, &self.set, cell),
            water_look: openck_world::water::level(w, &self.set, cell).and_then(|_| {
                self.water_look(openck_world::water::form_of(w, &self.set, cell).unwrap_or(DEFAULT_WATER))
            }),
            light: openck_world::lighting::of_cell(&self.set, cell).and_then(|(own, template, _)| own.or(template)),
            image: self.cell_image(cell),
            rooms: self.room_images(cell).filter(|_| info.kind == CellKind::Interior),
        })
    }

    /// A reference for drawing; `None` if it, or its base object, is deleted or missing.
    pub fn scene_ref(&self, g: GlobalId, bases: &mut HashMap<GlobalId, SceneBase>) -> Option<SceneRef> {
        let info = self.world()?.refs.get(&g)?;
        let (p, rec) = self.shown(g)?;
        if rec.header.flags.has(RecordFlags::DELETED) {
            return None;
        }
        let fields = rec.fields().ok()?;
        let data = |sig: &[u8; 4]| find(&fields, sig).map(|f| &f.data[..]);
        let base = data(b"NAME").and_then(|d| u32_at(d, 0)).filter(|&id| id != 0).map(|id| self.set.to_global(p, FormId(id)));
        if let Some(b) = base
            && !bases.contains_key(&b)
        {
            bases.insert(b, self.scene_base(b)?);
        }
        Some(SceneRef {
            form: g,
            base,
            cell: info.cell,
            transform: Transform::from_fields(data(b"DATA"), data(b"XSCL")),
            disabled: rec.header.flags.has(INITIALLY_DISABLED),
            persistent: info.persistent,
            primitive: data(b"XPRM").and_then(primitive),
            // XRDS is not the radius but what is added to that of the lamp.
            radius: data(b"XRDS").and_then(|d| u32_at(d, 0)).map_or(0.0, f32::from_bits),
            fade: data(b"XLIG").and_then(|d| u32_at(d, 4)).map_or(0.0, f32::from_bits),
        })
    }

    fn scene_base(&self, g: GlobalId) -> Option<SceneBase> {
        let (p, rec) = self.shown(g)?;
        if rec.header.flags.has(RecordFlags::DELETED) {
            return None;
        }
        let (sig, fields) = (rec.sig(), rec.fields().ok()?);
        let light = find(&fields, b"DATA").filter(|_| &sig.0 == b"LIGH").map(|f| &f.data[..]);
        let mut model = self.model_of(g);
        let mut kind = match &sig.0 {
            b"TREE" => BaseKind::Tree,
            b"SOUN" => BaseKind::SoundMarker,
            _ if rec.header.flags.has(IS_MARKER) => BaseKind::Marker,
            _ => BaseKind::Object,
        };
        if model.is_none()
            && let Some(path) = marker_model(&sig.0, light.and_then(|d| u32_at(d, 12)).unwrap_or(0))
        {
            model = Some(ModelRef::file(path));
            kind = match &sig.0 {
                b"LIGH" => BaseKind::LightMarker,
                b"SOUN" => BaseKind::SoundMarker,
                _ => BaseKind::Marker,
            };
        }
        Some(SceneBase {
            sig,
            edid: self.editor_id(g),
            kind,
            model,
            bounds: find(&fields, b"OBND").and_then(|f| bounds(&f.data)),
            water: find(&fields, b"WNAM")
                .filter(|_| &sig.0 == b"ACTI")
                .and_then(|f| u32_at(&f.data, 0))
                .filter(|id| *id != 0)
                .and_then(|id| self.water_look(self.set.to_global(p, FormId(id)))),
            light: light.and_then(|d| {
                let c = d.get(8..11)?;
                let flags = u32_at(d, 12).unwrap_or(0);
                let f = |at| u32_at(d, at).map_or(0.0, f32::from_bits);
                let swing = (flags & 0x1C8 != 0).then(|| Swing { flicker: flags & 0x48 != 0, slow: flags & 0x140 != 0, period: f(28), amount: f(32) });
                let fade = find(&fields, b"FNAM").and_then(|f| u32_at(&f.data, 0)).map_or(1.0, f32::from_bits);
                Some(Light { radius: u32_at(d, 4)? as f32, color: [c[0], c[1], c[2]], fade, swing })
            }),
        })
    }

    /// The landscape of a cell.
    pub fn landscape(&self, cell: GlobalId) -> Option<SceneLand> {
        self.scene_land(self.world()?.land_of(cell)?)
    }

    fn scene_land(&self, g: GlobalId) -> Option<SceneLand> {
        let (p, rec) = self.shown(g)?;
        if rec.header.flags.has(RecordFlags::DELETED) {
            return None;
        }
        self.scene_of(g, &Land::decode(&rec.fields().ok()?), |id| self.set.to_global(p, FormId(id)))
    }

    /// A parsed landscape for drawing; `global` turns the FormIDs of its layers into global ones.
    pub(crate) fn scene_of(&self, g: GlobalId, land: &Land, global: impl Fn(u32) -> GlobalId) -> Option<SceneLand> {
        let whole = |n: usize| n == POINTS;
        Some(SceneLand {
            form: g,
            heights: land.heights.as_ref()?.zs(),
            normals: land
                .normals
                .as_ref()
                .filter(|n| whole(n.len()))
                .map(|n| n.iter().map(|v| v.map(|c| c as i8)).collect()),
            colors: land.colors.clone().filter(|c| whole(c.len())),
            quadrants: std::array::from_fn(|q| self.land_layers(&global, land, q as u8)),
        })
    }

    fn land_layers(&self, global: &impl Fn(u32) -> GlobalId, land: &Land, quadrant: u8) -> Vec<LandLayer> {
        let default = || {
            let mut t: [String; 8] = Default::default();
            for (slot, path) in t.iter_mut().zip(DEFAULT_LAND) {
                *slot = path.into();
            }
            t
        };
        let textures = |id: u32| self.land_slots(global(id)).filter(|_| id != 0);
        let mut base = None;
        let mut over: Vec<(i16, LandLayer)> = Vec::new();
        for l in land.quadrant_layers(quadrant) {
            let texture = Some(l.header().texture).filter(|&id| id != 0).map(global);
            let textures = textures(l.header().texture).unwrap_or_else(default);
            match l {
                Layer::Base(_) => base = Some(LandLayer { texture, textures, opacity: None }),
                Layer::Alpha(h, points) => {
                    let mut opacity = vec![0.0; QUAD_SIDE * QUAD_SIDE];
                    for a in points.iter().flatten() {
                        if let Some(o) = opacity.get_mut(usize::from(a.position)) {
                            *o = a.opacity.clamp(0.0, 1.0);
                        }
                    }
                    over.push((h.layer, LandLayer { texture, textures, opacity: Some(opacity) }));
                }
            }
        }
        over.sort_by_key(|(n, _)| *n);
        let mut out = vec![base.unwrap_or_else(|| LandLayer { texture: None, textures: default(), opacity: None })];
        out.extend(over.into_iter().map(|(_, l)| l));
        out
    }

    /// The grass of a landscape: what the Render Window shows with «Grass» on. The same every time.
    pub fn scene_grass(&self, land: &SceneLand, water: Option<f32>) -> Vec<SceneGrass> {
        let mut known: HashMap<GlobalId, Vec<(GlobalId, Grass)>> = HashMap::new();
        for t in land.quadrants.iter().flatten().filter_map(|l| l.texture) {
            known.entry(t).or_insert_with(|| self.grasses_on(t));
        }
        let quadrants = std::array::from_fn(|q| {
            let layers = land.quadrants[q].iter();
            layers.map(|l| grass::Layer { opacity: l.opacity.as_deref(), grasses: l.texture.map_or(&[][..], |t| &known[&t]) }).collect()
        });
        let ground = grass::Ground { heights: &land.heights, colors: land.colors.as_deref(), water };
        let grown = grass::grow(&ground, &quadrants, u64::from(land.form.0));
        grown.into_iter().filter_map(|(form, tufts)| Some(SceneGrass { form, model: self.model_of(form)?, tufts })).collect()
    }

    /// The collision of the references of a cell, in the world's coordinates.
    pub fn scene_collision(&self, cell: GlobalId) -> crate::Result<Vec<[[f32; 3]; 3]>> {
        let Some(world) = &self.world else { return Ok(Vec::new()) };
        let (mut soup, mut report) = Default::default();
        openck_world::collision::Collider::new(&self.set, &self.fs, world).add_refs(cell, &mut soup, &mut report).map_err(openck_navgen::Error::from)?;
        Ok(soup.triangles)
    }

    /// `DATA` of a grass.
    pub fn grass_data(&self, g: GlobalId) -> Option<Grass> {
        Grass::decode(&find(&self.shown_fields(g)?.1, b"DATA")?.data)
    }

    /// The grass forms of an LTEX with their data.
    fn grasses_on(&self, texture: GlobalId) -> Vec<(GlobalId, Grass)> {
        let Some((p, fields)) = self.shown_fields(texture) else { return Vec::new() };
        let forms = fields.iter().filter(|f| f.sig.0 == *b"GNAM").filter_map(|f| u32_at(&f.data, 0)).filter(|id| *id != 0);
        forms
            .map(|id| self.set.to_global(p, FormId(id)))
            .filter_map(|g| Some((g, self.grass_data(g)?)))
            .collect()
    }

    /// The texture paths of an LTEX.
    pub(crate) fn land_slots(&self, ltex: GlobalId) -> Option<[String; 8]> {
        let (q, fields) = self.shown_fields(ltex)?;
        let set = find(&fields, b"TNAM").and_then(|f| u32_at(&f.data, 0)).filter(|&id| id != 0)?;
        self.texture_slots(self.set.to_global(q, FormId(set)))
    }

    /// The model drawn instead of one that cannot be read.
    pub fn error_model() -> ModelRef {
        ModelRef::file(ERROR_MODEL)
    }

    /// The cell a reference at `pos` belongs to, when it is put while `cell` is open: `cell` itself in an interior, by
    /// the coordinates in a world. `None` where the world has no cell.
    pub fn cell_for(&self, cell: GlobalId, pos: [f32; 3]) -> Option<GlobalId> {
        cell_for(self.world()?, cell, pos)
    }
}

pub(crate) fn cell_for(w: &World, cell: GlobalId, pos: [f32; 3]) -> Option<GlobalId> {
    match w.cells.get(&cell)?.kind {
        CellKind::Interior => Some(cell),
        CellKind::Exterior { world, .. } | CellKind::Persistent { world } => w.cell_at_pos(world, pos),
    }
}

pub(crate) fn put(fields: &mut Vec<Field>, sig: &[u8; 4], data: Vec<u8>) {
    match fields.iter_mut().find(|f| f.sig.0 == *sig) {
        Some(f) => f.data = data.into(),
        None => fields.push(Field::new(Sig(*sig), data)),
    }
}
