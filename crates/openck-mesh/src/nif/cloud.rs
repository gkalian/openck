//! Particles in motion, docs/formats/nif.md#как-движутся-частицы. The rules were read from the CK's code (2026-12-24): how many
//! are born, where and how fast, and what each modifier does to them in a step.

use std::collections::{HashMap, VecDeque};

use crate::nif::Nif;
use crate::nif::animation::{Channel, Controller, Part, Target, Value, part};
use crate::nif::blocks::{Ref, Transform};
use crate::nif::bolt::Flash;
use crate::nif::particles::{Action, Collider, Effect, Emitter, Modifier, Placed, Shape, effect, systems};
use crate::nif::scene::scene;

/// The longest step: forces are added up by steps.
const STEP: f32 = 1.0 / 30.0;
/// How much of the past is counted when a moment is jumped to.
const PAST: f32 = 12.0;
/// The engine has this in front of the strength of gravity, of its turbulence and of drag.
const GRAVITY: f32 = 1.6;
const TURBULENCE: f32 = 500.0;
const DRAG: f32 = 30.0;
/// A ribbon has as many points as it lives sixtieths of a second.
const KNOT: f32 = 1.0 / 60.0;
/// The distances of the file are in parts of so many units: the CK takes a third of the number and compares it with the
/// distance in 7200ths, over the multiplier of objects (`fLODFadeOutMultObjects`, 5 by itself).
const FAR: f32 = 2400.0 * 5.0;
/// What the Havok of the game pulls with: 9.81 m in units of 1/70 m.
const FALL: f32 = 686.7;

type V = [f32; 3];

fn add(a: V, b: V, k: f32) -> V {
    std::array::from_fn(|i| a[i] + b[i] * k)
}

fn dot(a: V, b: V) -> f32 {
    a.iter().zip(&b).map(|(x, y)| x * y).sum()
}

fn unit(a: V) -> V {
    let n = dot(a, a).sqrt();
    if n > 1e-6 { a.map(|x| x / n) } else { [0.0; 3] }
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn turned(t: &Transform, v: V) -> V {
    std::array::from_fn(|r| dot(t.rotation[r], v))
}

/// `b` as it is seen from `a`.
fn from(a: &Transform, b: &Transform) -> Transform {
    let back = std::array::from_fn(|r| std::array::from_fn(|c| a.rotation[c][r]));
    let scale = if a.scale.abs() > 1e-6 { 1.0 / a.scale } else { 0.0 };
    let inverse = Transform { translation: [0.0; 3], rotation: back, scale };
    let moved = Transform { translation: std::array::from_fn(|i| b.translation[i] - a.translation[i]), ..*b };
    inverse.then(&moved)
}

/// What a controller of particles changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Knob {
    /// Of an emitter: the births in a second, or whether it works.
    Birth,
    Active,
    Speed,
    Life,
    Radius,
    Declination,
    DeclinationVariation,
    Planar,
    PlanarVariation,
    Spin,
    Strength,
}

fn knob(kind: &str) -> Option<Knob> {
    Some(match kind {
        "NiPSysEmitterCtlr" | "BSPSysMultiTargetEmitterCtlr" => Knob::Birth,
        "NiPSysModifierActiveCtlr" => Knob::Active,
        "NiPSysEmitterSpeedCtlr" => Knob::Speed,
        "NiPSysEmitterLifeSpanCtlr" => Knob::Life,
        "NiPSysEmitterInitialRadiusCtlr" => Knob::Radius,
        "NiPSysEmitterDeclinationCtlr" => Knob::Declination,
        "NiPSysEmitterDeclinationVarCtlr" => Knob::DeclinationVariation,
        "NiPSysEmitterPlanarAngleCtlr" => Knob::Planar,
        "NiPSysEmitterPlanarAngleVarCtlr" => Knob::PlanarVariation,
        "NiPSysInitialRotSpeedCtlr" => Knob::Spin,
        "NiPSysGravityStrengthCtlr" => Knob::Strength,
        _ => return None,
    })
}

/// A curve that goes to a number of a modifier.
#[derive(Clone, Debug)]
pub(crate) struct Drive {
    system: usize,
    modifier: usize,
    knob: Knob,
    channel: Channel,
}

/// A mesh particles are born on, in its own space.
#[derive(Clone, Debug)]
struct Skin {
    points: Vec<V>,
    faces: Vec<[u16; 3]>,
}

/// The particle systems of a model.
#[derive(Clone, Debug, Default)]
pub struct Clouds {
    pub systems: Vec<Placed>,
    /// The names of the modifiers, in lowercase.
    names: Vec<Vec<Vec<u8>>>,
    skins: HashMap<usize, Skin>,
    /// Curves that go by themselves, without a sequence.
    free: Vec<(Controller, Drive)>,
    colliders: HashMap<Ref, Collider>,
}

/// A particle to draw, in the space of the model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub at: V,
    /// Half the side of its square.
    pub size: f32,
    pub angle: f32,
    pub color: [f32; 4],
    /// The frame of the texture: the corner and the size.
    pub frame: [f32; 4],
}

/// A point of a ribbon, in the space of the model: a ribbon is two bands that cross along its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rib {
    pub at: V,
    /// From the middle to the edges of the two bands; the other edges are opposite.
    pub sides: [V; 2],
    pub color: [f32; 4],
    /// The place along the texture: 0 is the tail.
    pub along: f32,
}

/// A place where a particle has been.
#[derive(Clone, Copy, Debug)]
struct Knot {
    at: V,
    born: f32,
    width: f32,
    color: [f32; 4],
    /// Where the ribbon goes here, and its two sides.
    way: V,
    sides: [V; 2],
}

impl Knot {
    /// The way and the sides by the points before and after it: the sides turn with the way and do not twist round it.
    fn bend(&mut self, before: Option<&Knot>, after: Option<V>) {
        let to = after.map(|a| add(a, self.at, -1.0));
        match (before, to) {
            (None, None) => {}
            (None, Some(to)) => {
                let side = unit(cross([0.0, 0.099_503_72, 0.995_037_2], to));
                (self.way, self.sides) = (unit(to), [side, unit(cross(side, to))]);
            }
            (Some(b), None) => (self.way, self.sides) = (b.way, b.sides),
            (Some(b), Some(to)) => {
                let way = unit(add(unit(to), b.way, 1.0));
                let (axis, cos) = (unit(cross(b.way, way)), dot(b.way, way).clamp(-1.0, 1.0));
                let sin = (1.0 - cos * cos).sqrt();
                let turn = |v: V| add(add(v.map(|x| x * cos), cross(axis, v), sin), axis, dot(axis, v) * (1.0 - cos));
                (self.way, self.sides) = (way, b.sides.map(turn));
            }
        }
    }
}

/// The way of a particle that leaves a ribbon, the oldest place first.
#[derive(Clone, Debug, Default)]
struct Trail {
    knots: VecDeque<Knot>,
    /// The most there were at once: the texture goes over so many.
    most: usize,
}

impl Trail {
    fn grow(&mut self, now: f32, at: V, width: f32, color: [f32; 4], max: usize) {
        // The head moves on until it is time for the next point.
        if self.knots.len() >= 2 && (self.knots.len() > max + 1 || self.knots.back().is_some_and(|k| now - k.born <= KNOT)) {
            self.knots.pop_back();
        }
        if let Some(mut last) = self.knots.pop_back() {
            last.bend(self.knots.back(), Some(at));
            self.knots.push_back(last);
        }
        let mut k = Knot { at, born: now, width, color, way: [0.0; 3], sides: [[0.0; 3]; 2] };
        k.bend(self.knots.back(), None);
        self.knots.push_back(k);
        self.most = self.most.max(self.knots.len());
    }

    /// What is older than `keep` is gone; the last point before that stays, the tail ends between it and the next.
    fn trim(&mut self, now: f32, keep: f32) {
        while self.knots.get(1).or(self.knots.front()).is_some_and(|k| now - k.born > keep) {
            self.knots.pop_front();
        }
    }

    fn ribs(&self, now: f32, keep: f32, space: &Transform) -> Vec<Rib> {
        let one = |(i, k): (usize, &Knot)| {
            let (mut at, mut sides) = (k.at, k.sides.map(|v| v.map(|x| x * k.width * 0.5)));
            if let Some(n) = self.knots.get(1).filter(|_| i == 0 && now - k.born > keep) {
                let x = ((now - keep - k.born) / (n.born - k.born).max(1e-6)).clamp(0.0, 1.0);
                let mix = |a: V, b: V| add(a, add(b, a, -1.0), x);
                at = mix(at, n.at);
                sides = std::array::from_fn(|j| mix(sides[j], n.sides[j].map(|v| v * n.width * 0.5)));
            }
            let sides = sides.map(|v| turned(space, v).map(|x| x * space.scale));
            Rib { at: space.apply(at), sides, color: k.color, along: i as f32 / (self.most.max(2) - 1) as f32 }
        };
        if self.knots.len() < 2 { Vec::new() } else { self.knots.iter().enumerate().map(one).collect() }
    }
}

#[derive(Clone, Debug)]
struct Grain {
    at: V,
    speed: V,
    age: f32,
    life: f32,
    radius: f32,
    angle: f32,
    spin: f32,
    color: [f32; 4],
    scale: f32,
    /// The frame of the texture, how many times it is to change and how many times it has.
    frame: f32,
    frames: f32,
    changed: f32,
    /// How long it moves in this step: the newborn less than the others.
    step: f32,
    trail: Trail,
}

/// A system at a moment.
#[derive(Clone, Debug, Default)]
struct State {
    grains: Vec<Grain>,
    /// The part of a particle each modifier that gives birth owes.
    owed: Vec<f32>,
    /// Where the things were whose speed the newborn take.
    was: HashMap<Ref, V>,
}

/// The particles of a model as they are now.
#[derive(Clone, Debug)]
pub struct Live {
    act: Option<usize>,
    /// The time of the sequence, and how long all goes.
    time: f32,
    pub(crate) age: f32,
    states: Vec<State>,
    pub(crate) flashes: Vec<Flash>,
    seed: u32,
    /// How far the camera is: far away fewer and other particles are seen.
    pub distance: f32,
}

/// How many of the particles are born at a distance and how large they are, by the modifier of the system: whole up to the
/// first distance, the numbers of the file from the second on, evenly between.
fn far(modifiers: &[Modifier], distance: f32) -> [f32; 2] {
    let lod = modifiers.iter().find_map(|m| if let Action::Lod(x) = m.action { m.active.then_some(x) } else { None });
    let Some([begin, end, births, size]) = lod.map(|[a, b, c, d]| [a * FAR, b * FAR, c, d]).filter(|x| distance > x[0]) else { return [1.0; 2] };
    let k = if distance <= end { (distance - begin) / (end - begin) } else { 1.0 };
    [births, size].map(|x| 1.0 + (x - 1.0) * k)
}

impl Default for Live {
    fn default() -> Self {
        Live { act: None, time: 0.0, age: 0.0, states: Vec::new(), flashes: Vec::new(), seed: 0x9E37_79B9, distance: 0.0 }
    }
}

impl Live {
    /// 0…1. The same every time: a moment looks the same whenever it is come to from the start.
    pub(crate) fn chance(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / 16_777_216.0
    }

    /// −1…1.
    pub(crate) fn both(&mut self) -> f32 {
        self.chance() * 2.0 - 1.0
    }

    /// The steps from the last moment to this one: the time of the sequence and the length of each. What goes round goes on
    /// over its end; a step back in what is played once begins it anew.
    pub(crate) fn steps(&mut self, act: Option<usize>, time: f32, whole: f32, once: bool) -> Vec<(f32, f32)> {
        let mut way = time - self.time;
        if way < 0.0 && !once {
            way += whole;
        }
        if act != self.act || !(0.0..=PAST).contains(&way) {
            let start = if once { (time - PAST).max(0.0) } else { time - PAST.min(self.age.max(time)) };
            way = time - start;
            *self = Live { act, age: start, ..Live::default() };
        }
        self.time = time;
        let n = (way / STEP).ceil().max(0.0) as usize;
        let h = way / n.max(1) as f32;
        let round = |t: f32| if once || whole <= 0.0 { t } else { t.rem_euclid(whole) };
        (1..=n).map(|i| (round(time - way + h * i as f32), h)).collect()
    }
}

/// Where the nodes are: by the number of the block, in the model and in the parent.
pub(crate) struct Places<'a> {
    pub world: &'a HashMap<usize, Transform>,
    pub own: &'a HashMap<usize, Transform>,
}

impl Clouds {
    pub(crate) fn read(nif: &Nif) -> Clouds {
        let systems = systems(nif).unwrap_or_default();
        if systems.is_empty() {
            return Clouds::default();
        }
        let named = |m: &Modifier| nif.string(m.name).unwrap_or_default().to_ascii_lowercase();
        let names = systems.iter().map(|s| s.modifiers.iter().map(named).collect()).collect();
        let mut out = Clouds { systems, names, ..Default::default() };
        let colliders = nif.blocks.iter().enumerate().filter(|(_, b)| b.type_name.ends_with("Collider"));
        out.colliders = colliders.filter_map(|(i, b)| if let Ok(Some(Effect::Collider(c))) = effect(b) { Some((i as Ref, c)) } else { None }).collect();
        let emitters = out.systems.iter().flat_map(|s| &s.modifiers).filter_map(|m| if let Action::Emit(e) = &m.action { Some(e) } else { None });
        let wanted: Vec<usize> = emitters.filter_map(|e| if let Shape::Mesh { meshes, .. } = &e.shape { Some(meshes) } else { None }).flatten().filter_map(|&r| usize::try_from(r).ok()).collect();
        if !wanted.is_empty() {
            for m in scene(nif).unwrap_or_default().meshes.into_iter().filter(|m| wanted.contains(&m.block) && m.has_geometry()) {
                let points = m.shape.vertices.positions;
                let faces: Vec<_> = m.shape.triangles.into_iter().filter(|t| t.iter().all(|&i| usize::from(i) < points.len())).collect();
                if !faces.is_empty() {
                    out.skins.insert(m.block, Skin { points, faces });
                }
            }
        }
        for b in &nif.blocks {
            let Ok(Some(Part::Controller(c))) = part(b) else { continue };
            let Target::Particles { modifier, visibility } = c.what else { continue };
            let Some(system) = usize::try_from(c.target).ok().and_then(|t| out.systems.iter().position(|s| s.block == t)) else { continue };
            if !c.active() {
                continue;
            }
            for i in [Some(c.interpolator), visibility].into_iter().flatten() {
                if let Some(d) = out.drive(nif, system, modifier, &b.type_name, i) {
                    out.free.push((c.clone(), d));
                }
            }
        }
        out
    }

    /// A curve of a sequence or of a controller; `None` if it changes nothing that is counted here.
    pub(crate) fn drive(&self, nif: &Nif, system: usize, modifier: Ref, kind: &str, interpolator: Ref) -> Option<Drive> {
        let name = nif.string(modifier)?.to_ascii_lowercase();
        let modifier = self.names.get(system)?.iter().position(|n| *n == name)?;
        let channel = Channel::read(nif, interpolator).filter(|c| !c.blends())?;
        Some(Drive { system, modifier, knob: knob(kind)?, channel })
    }

    /// Whether anything is born without a sequence.
    pub fn free(&self) -> bool {
        self.free.iter().any(|(_, d)| d.knob == Knob::Birth)
    }

    /// The curves that go by themselves.
    pub(crate) fn curves(&self) -> impl Iterator<Item = &Controller> {
        self.free.iter().map(|x| &x.0)
    }

    /// The modifiers as the curves have them now, with the births in a second of each.
    fn now(&self, system: usize, time: f32, age: f32, drives: &[Drive]) -> Vec<(Modifier, f32)> {
        let mut all: Vec<_> = self.systems[system].modifiers.iter().map(|m| (m.clone(), 0.0f32, true)).collect();
        let free = self.free.iter().map(|(c, d)| (d, c.time(age)));
        for (d, t) in free.chain(drives.iter().map(|d| (d, time))).filter(|(d, _)| d.system == system) {
            let (m, rate, works) = &mut all[d.modifier];
            let x = match d.channel.at(t) {
                Some(Value::Bool(on)) => {
                    if d.knob == Knob::Birth { *works = on } else if d.knob == Knob::Active { m.active = on }
                    continue;
                }
                Some(Value::Float(x)) => x,
                _ => continue,
            };
            match (d.knob, &mut m.action) {
                (Knob::Birth, _) => *rate = x,
                (Knob::Speed, Action::Emit(e)) => e.speed[0] = x,
                (Knob::Life, Action::Emit(e)) => e.life[0] = x,
                (Knob::Radius, Action::Emit(e)) => e.radius[0] = x,
                (Knob::Declination, Action::Emit(e)) => e.declination[0] = x,
                (Knob::DeclinationVariation, Action::Emit(e)) => e.declination[1] = x,
                (Knob::Planar, Action::Emit(e)) => e.planar[0] = x,
                (Knob::PlanarVariation, Action::Emit(e)) => e.planar[1] = x,
                (Knob::Spin, Action::Rotation { speed, .. }) => speed[0] = x,
                (Knob::Strength, Action::Gravity { strength, .. }) => *strength = x,
                _ => {}
            }
        }
        all.into_iter().map(|(m, rate, works)| (m, if works && rate.is_finite() { rate.max(0.0) } else { 0.0 })).collect()
    }

    /// Go on by a step.
    pub(crate) fn step(&self, live: &mut Live, time: f32, h: f32, drives: &[Drive], places: &Places) {
        live.states.resize_with(self.systems.len(), State::default);
        for (n, s) in self.systems.iter().enumerate() {
            let mut state = std::mem::take(&mut live.states[n]);
            let modifiers = self.now(n, time, live.age, drives);
            let space = self.space(s, places);
            let seen = |r: Ref| usize::try_from(r).ok().and_then(|i| places.world.get(&i)).map_or(Transform::IDENTITY, |t| from(&space, t));
            state.owed.resize(modifiers.len(), 0.0);
            // How fast the things go whose speed the newborn take.
            let mut going = Vec::new();
            for (m, _) in modifiers.iter().filter(|(m, _)| m.active) {
                let Action::InheritVelocity { object, chance, multiplier, variation } = m.action else { continue };
                let Some(at) = usize::try_from(object).ok().and_then(|i| places.world.get(&i)).map(|t| t.translation) else { continue };
                let way = state.was.insert(object, at).filter(|_| h > 0.0).map_or([0.0; 3], |was| add(at, was, -1.0).map(|x| x / h));
                going.push((way, chance, [(multiplier - multiplier * variation).max(0.0), multiplier + multiplier * variation]));
            }
            state.grains.iter_mut().for_each(|g| {
                g.step = h;
                g.age += h;
            });
            // Who has died gives its place to the newborn, but not before its ribbon has run out.
            state.grains.retain(|g| g.age < g.life || g.trail.knots.len() > 1);
            let max = s.data.as_ref().map_or(0, |d| usize::from(d.max));
            let less = far(&s.modifiers, live.distance)[0];
            for (i, (m, rate)) in modifiers.iter().enumerate() {
                let Action::Emit(e) = &m.action else { continue };
                if !m.active {
                    continue;
                }
                let rate = &(rate * less);
                state.owed[i] += rate * h;
                let births = state.owed[i].floor();
                state.owed[i] -= births;
                for k in 0..births as usize {
                    let age = (k as f32 / rate).min(h);
                    if let Some(mut g) = self.born(live, s, e, age, &seen)
                        && state.grains.len() < max
                    {
                        for (way, chance, [least, most]) in &going {
                            if live.chance() * 100.0 < *chance {
                                g.speed = add(g.speed, *way, least + (most - least) * live.chance());
                            }
                        }
                        state.grains.push(g);
                    }
                }
            }
            for (m, _) in modifiers.iter().filter(|(m, _)| m.active) {
                let own = |r: Ref| usize::try_from(r).ok().and_then(|i| places.own.get(&i)).copied().unwrap_or(Transform::IDENTITY);
                if let Action::Colliders(first) = m.action {
                    let chain = self.chain(first);
                    state.grains.iter_mut().filter(|g| g.age < g.life).for_each(|g| hit(&chain, g, &seen));
                    continue;
                }
                state.grains.iter_mut().filter(|g| g.age < g.life).for_each(|g| act(live, &m.action, g, &seen, &own));
            }
            if let Some((points, _, _)) = s.data.as_ref().and_then(|d| d.strip) {
                for g in &mut state.grains {
                    if g.age < g.life {
                        g.trail.grow(live.age, g.at, g.radius * g.scale, g.color, usize::from(points));
                    }
                    g.trail.trim(live.age, f32::from(points) * KNOT);
                }
            }
            live.states[n] = state;
        }
    }

    /// The colliders of a system, one after another.
    fn chain(&self, first: Ref) -> Vec<&Collider> {
        let mut out: Vec<&Collider> = Vec::new();
        let mut next = first;
        while let Some(c) = self.colliders.get(&next).filter(|_| out.len() < 64) {
            out.push(c);
            next = c.next;
        }
        out
    }

    /// The space the particles of a system live in.
    fn space(&self, s: &Placed, places: &Places) -> Transform {
        if s.system.world_space { Transform::IDENTITY } else { places.world.get(&s.block).copied().unwrap_or(s.world) }
    }

    fn born(&self, live: &mut Live, s: &Placed, e: &Emitter, age: f32, seen: &dyn Fn(Ref) -> Transform) -> Option<Grain> {
        // Of the speed and of the life the variation is the whole spread, of the others it is to both sides.
        let life = (e.life[0] + e.life[1] * (live.chance() - 0.5)).max(1e-6);
        if age > life {
            return None;
        }
        let speed = e.speed[0] + e.speed[1] * (live.chance() - 0.5);
        let down = e.declination[0] + e.declination[1] * live.both();
        let round = e.planar[0] + e.planar[1] * live.both();
        let way = [down.sin() * round.cos(), down.sin() * round.sin(), down.cos()];
        let (at, way, place) = match &e.shape {
            Shape::Box { object, size } => (size.map(|x| x * (live.chance() - 0.5)), way, seen(*object)),
            Shape::Cylinder { object, radius, height } => {
                // Thicker in the middle: the distance is even, not the area.
                let (r, a) = (radius * live.chance(), live.chance() * std::f32::consts::TAU);
                ([r * a.cos(), r * a.sin(), height * (live.chance() - 0.5)], way, seen(*object))
            }
            Shape::Sphere { object, radius } => {
                // The same, and thicker to the poles: both angles are even.
                let (r, a) = (radius * live.chance(), live.chance() * std::f32::consts::TAU);
                let (flat, z) = (live.chance() * std::f32::consts::TAU).sin_cos();
                ([r * flat * a.cos(), r * flat * a.sin(), r * z], way, seen(*object))
            }
            Shape::Mesh { meshes, velocity, axis, .. } => {
                let on: Vec<usize> = meshes.iter().filter_map(|&r| usize::try_from(r).ok()).filter(|m| self.skins.contains_key(m)).collect();
                let pick = |n: usize, x: f32| ((n as f32 * x) as usize).min(n.saturating_sub(1));
                let block = *on.get(pick(on.len(), live.chance()))?;
                let skin = &self.skins[&block];
                let [a, b, c] = skin.faces[pick(skin.faces.len(), live.chance())].map(|i| skin.points[usize::from(i)]);
                let (mut u, mut v) = (live.chance(), live.chance());
                if u + v > 1.0 {
                    (u, v) = (1.0 - u, 1.0 - v);
                }
                let (ab, ac) = (add(b, a, -1.0), add(c, a, -1.0));
                // 0 is along the normal, 1 anywhere, 2 along the axis.
                let way = match velocity {
                    0 => unit(cross(ab, ac)),
                    1 => unit([live.both(), live.both(), live.both()]),
                    _ => unit(*axis),
                };
                (add(add(a, ab, u), ac, v), way, seen(block as Ref))
            }
        };
        let frames = s.data.as_ref().map_or(0, |d| d.frames.len());
        let mut g = Grain {
            at: place.apply(at),
            speed: turned(&place, way).map(|x| x * speed),
            age,
            life,
            radius: (e.radius[0] + e.radius[1] * live.both()).max(0.0),
            angle: 0.0,
            spin: 0.0,
            color: e.color,
            scale: 1.0,
            frame: (frames as f32 * live.chance()).floor(),
            frames: -1.0,
            changed: 0.0,
            step: age,
            trail: Trail::default(),
        };
        for m in s.modifiers.iter().filter(|m| m.active) {
            if let Action::Rotation { speed, angle, random_sign, .. } = &m.action {
                g.angle = angle[0] + angle[1] * live.both();
                g.spin = speed[0] + speed[1] * live.both();
                if *random_sign && live.chance() < 0.5 {
                    g.spin = -g.spin;
                }
            }
        }
        let good = g.at.iter().chain(&g.speed).all(|x| x.is_finite());
        good.then_some(g)
    }

    /// The particles of the systems, by the number of the block of each.
    pub(crate) fn dots(&self, live: &Live, places: &Places) -> Vec<(usize, Vec<Dot>)> {
        let one = |(s, state): (&Placed, &State)| {
            let space = self.space(s, places);
            let frames = s.data.as_ref().map_or(&[][..], |d| &d.frames);
            let small = far(&s.modifiers, live.distance)[1];
            let dot = |g: &Grain| Dot {
                at: space.apply(g.at),
                size: g.radius * g.scale * space.scale * small,
                angle: g.angle,
                color: g.color,
                // In the file: the offset and the size along U, then along V.
                frame: frames.get((g.frame.max(0.0) as usize).min(frames.len().saturating_sub(1))).map_or([0.0, 0.0, 1.0, 1.0], |&[u, w, v, h]| [u, v, w, h]),
            };
            (s.block, state.grains.iter().map(dot).collect())
        };
        self.systems.iter().zip(&live.states).filter(|(s, _)| s.data.as_ref().is_none_or(|d| d.strip.is_none())).map(one).collect()
    }

    /// The ribbons of the systems that have them, by the number of the block of each.
    pub(crate) fn ribbons(&self, live: &Live, places: &Places) -> Vec<(usize, Vec<Vec<Rib>>)> {
        let one = |(s, state): (&Placed, &State)| {
            let (points, _, _) = s.data.as_ref()?.strip?;
            let (space, keep) = (self.space(s, places), f32::from(points) * KNOT);
            Some((s.block, state.grains.iter().map(|g| g.trail.ribs(live.age, keep, &space)).filter(|r| r.len() > 1).collect()))
        };
        self.systems.iter().zip(&live.states).filter_map(one).collect()
    }
}

/// The first of the colliders in the way throws the particle back; the rest of its step goes on from there.
fn hit(chain: &[&Collider], g: &mut Grain, seen: &dyn Fn(Ref) -> Transform) {
    const NEAR: f32 = 1e-3;
    // When, the way out, the collider.
    let mut first: Option<(f32, V, &Collider)> = None;
    let mut left = g.step;
    for c in chain {
        let place = seen(c.object);
        let off = add(g.at, place.translation, -1.0);
        let when = if let Some(([width, height], x, y)) = c.plane {
            let (x, y) = (unit(turned(&place, x)), unit(turned(&place, y)));
            let n = unit(cross(x, y));
            let (far, fall) = (dot(off, n), dot(g.speed, n));
            let t = if far.abs() < NEAR {
                0.0
            } else {
                let there = far + fall * left;
                if there.abs() < NEAR || there * far >= 0.0 {
                    continue;
                }
                -far / fall
            };
            let at = add(off, g.speed, t);
            let half = place.scale * 0.5;
            if dot(at, x).abs() >= width * half || dot(at, y).abs() >= height * half {
                continue;
            }
            (t, n)
        } else {
            let radius = c.radius * place.scale;
            let deep = dot(off, off) - radius * radius;
            let (inside, speed) = (deep < -NEAR, dot(g.speed, g.speed));
            let near = -dot(off, g.speed) / speed;
            if deep.abs() <= NEAR || speed <= 0.0 || !inside && near <= 0.0 {
                continue;
            }
            let closest = add(off, g.speed, near);
            let chord = radius * radius - dot(closest, closest);
            if !inside && chord <= 0.0 {
                continue;
            }
            let k = (chord.max(0.0) / speed).sqrt();
            let t = if inside { near + k } else { near - k };
            if t >= left {
                continue;
            }
            (t, unit(add(off, g.speed, t)))
        };
        left = when.0;
        first = Some((when.0, when.1, c));
    }
    let Some((t, n, c)) = first else { return };
    g.at = add(g.at, g.speed, t);
    g.speed = add(g.speed, n, -2.0 * dot(g.speed, n)).map(|x| x * c.bounce);
    g.step -= t;
    // What is born then is born nowhere: in the CK this does nothing, and so at a death of old age.
    if c.die {
        g.age = g.life;
    }
}

/// What a modifier does to a particle in its step.
fn act(live: &mut Live, a: &Action, g: &mut Grain, seen: &dyn Fn(Ref) -> Transform, own: &dyn Fn(Ref) -> Transform) {
    let (h, t) = (g.step, g.age / g.life);
    match a {
        Action::Position => g.at = add(g.at, g.speed, h),
        // A box round the node: who leaves it by one side comes in by the other.
        Action::RecycleBound { offset, extent, object } => {
            if *object < 0 {
                return;
            }
            let place = seen(*object);
            let corner = place.apply(*offset);
            let in_box = from(&Transform { translation: corner, ..place }, &Transform { translation: g.at, ..Transform::IDENTITY }).translation;
            let back: V = std::array::from_fn(|i| if extent[i] > 0.0 { in_box[i].rem_euclid(extent[i]) } else { in_box[i] });
            g.at = Transform { translation: corner, ..place }.apply(back);
        }
        // ⚠ A stone falls as Havok lets it, but hits nothing: there is no physics here.
        Action::HavokUpdate { .. } => {
            g.speed[2] -= FALL * h;
            g.at = add(g.at, g.speed, h);
        }
        Action::Rotation { .. } => g.angle = (g.angle + g.spin * h) % std::f32::consts::TAU,
        Action::Gravity { object, axis, decay, strength, force, turbulence, world_aligned } => {
            // Without an object the engine leaves the particles alone.
            if *object < 0 {
                return;
            }
            let place = seen(*object);
            let to = add(place.translation, g.at, -1.0);
            let (way, far) = match force {
                0 => {
                    let way = unit(turned(&if *world_aligned { own(*object) } else { place }, *axis));
                    (way, dot(to, way).abs())
                }
                1 => (unit(to), dot(to, to).sqrt()),
                _ => return,
            };
            let fade = if *decay != 0.0 { (-decay * far).exp() } else { 1.0 };
            let mut push = way.map(|x| x * strength * GRAVITY * fade);
            if turbulence[0] != 0.0 {
                push = push.map(|x| x + live.both() * turbulence[0] * turbulence[1] * TURBULENCE);
            }
            g.speed = add(g.speed, push, h);
        }
        Action::Drag { object, axis, percent, range, falloff } => {
            if *object < 0 {
                return;
            }
            let place = seen(*object);
            let to = add(place.translation, g.at, -1.0);
            let far = dot(to, to).sqrt();
            let k = match far {
                _ if far <= *range => 1.0,
                _ if far < *falloff => 1.0 - (far - range) / (falloff - range),
                _ => return,
            };
            let way = unit(turned(&place, *axis));
            g.speed = add(g.speed, way, -dot(g.speed, way) * (percent * k * h * DRAG).min(1.0));
        }
        Action::Bomb { object, axis, decay, delta, decay_type, symmetry } => {
            if *object < 0 {
                return;
            }
            let place = seen(*object);
            let off = add(g.at, place.translation, -1.0);
            let axis = unit(turned(&place, *axis));
            let along = dot(off, axis);
            // Round a point, round the axis, to both sides of a plane.
            let (way, far) = match symmetry {
                0 => (unit(off), dot(off, off).sqrt()),
                1 => {
                    let flat = add(off, axis, -along);
                    (unit(flat), dot(flat, flat).sqrt())
                }
                _ => (axis.map(|x| x * along.signum()), along.abs()),
            };
            let k = match decay_type {
                1 if far > *decay => return,
                1 => (decay - far) / decay,
                2 => (-far / decay).exp(),
                _ => 1.0,
            };
            if k.is_finite() {
                g.speed = add(g.speed, way, k * delta * h);
            }
        }
        Action::Color { fade: [fade_in, fade_out], bounds: [end1, start2, end2, start3], colors: [one, two, three] } => {
            let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
            let rgb: V = std::array::from_fn(|i| {
                if start2 != end1 && t < *start2 {
                    if t < *end1 { one[i] } else { mix(one[i], two[i], (t - end1) / (start2 - end1)) }
                } else if start3 != end2 && t > *end2 {
                    if t > *start3 { three[i] } else { mix(two[i], three[i], (t - end2) / (start3 - end2)) }
                } else {
                    two[i]
                }
            });
            let alpha = if *fade_out != 0.0 && t > *fade_out {
                mix(two[3], three[3], ((t - fade_out) / (1.0 - fade_out)).min(1.0))
            } else if *fade_in != 0.0 && t < *fade_in {
                mix(one[3], two[3], t / fade_in)
            } else {
                two[3]
            };
            g.color = [rgb[0], rgb[1], rgb[2], alpha];
        }
        Action::Scale(all) => {
            let at = t.clamp(0.0, 1.0) * all.len().saturating_sub(1) as f32;
            if let Some(&a) = all.get(at as usize) {
                g.scale = a + (all.get(at as usize + 1).unwrap_or(&a) - a) * at.fract();
            }
        }
        Action::SubTex { values: [start, start_more, end, again, again_more, count, count_more] } => {
            if g.frames < 0.0 {
                g.frames = (count + count_more * live.chance()).floor().max(0.0);
                g.frame = (start + start_more * live.chance()).floor();
            }
            let due = (t * g.frames).floor();
            while g.changed < due {
                g.changed += 1.0;
                g.frame += 1.0;
                if g.frame > *end {
                    g.frame = (again + again_more * live.chance()).floor();
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nif::Play;

    fn smoke() -> Play {
        Play::read(&Nif::parse(&openck_testdata::smoke()).unwrap()).unwrap()
    }

    /// The square chimney gives 10 particles a second, each lives for 2 seconds and goes up at 5 units a second; the
    /// gravity takes 1.6 units of the speed a second.
    #[test]
    fn smoke_goes_up() {
        let p = smoke();
        assert!(p.alive() && p.acts.is_empty());
        let mut live = Live::default();
        let dots = |live: &mut Live, t: f32| p.run(live, None, t).dots[0].1.clone();
        let one = dots(&mut live, 1.0);
        assert!((9..=10).contains(&one.len()), "{}", one.len());
        let many = dots(&mut live, 5.0);
        assert!((19..=21).contains(&many.len()), "{}", many.len());
        for d in &many {
            assert!(d.at[0].abs() <= 1.0 + 1e-3 && d.at[1].abs() <= 1.0 + 1e-3, "{d:?}");
            // From the chimney at 10 up to 5·2 − 1.6·2²/2.
            assert!(d.at[2] >= 10.0 - 1e-3 && d.at[2] < 17.0, "{d:?}");
        }
        let top = many.iter().map(|d| d.at[2]).fold(0.0, f32::max);
        assert!(top > 16.0, "{top}");
        // It fades and grows with its age.
        let (young, old) = (many.last().unwrap(), &many[0]);
        assert!(young.size < old.size && young.color[3] > old.color[3], "{young:?} {old:?}");
        // The same moment from the start gives the same picture.
        assert_eq!(dots(&mut Live::default(), 1.0), one);
    }

    #[test]
    fn far_smoke_is_thinner() {
        let lod = |active| Modifier { name: -1, order: 9000, target: -1, active, action: Action::Lod([0.1, 0.3, 0.5, 2.0]) };
        let at = |d: f32| far(&[lod(true)], d * FAR);
        assert_eq!([at(0.0), at(0.1), at(0.3), at(9.0)], [[1.0; 2], [1.0; 2], [0.5, 2.0], [0.5, 2.0]]);
        let [births, size] = at(0.2);
        assert!((births - 0.75).abs() < 1e-3 && (size - 1.5).abs() < 1e-3);
        assert_eq!(far(&[lod(false)], 1e9), [1.0; 2]);
        let mut p = smoke();
        p.clouds.systems[0].modifiers.push(lod(true));
        let seen = |distance: f32| p.run(&mut Live { distance, ..Live::default() }, None, 5.0).dots[0].1.len();
        assert!((9..=11).contains(&seen(FAR)) && (19..=21).contains(&seen(0.0)), "{} {}", seen(FAR), seen(0.0));
    }

    /// The same smoke whose particles leave ribbons of 30 points, half a second long.
    #[test]
    fn ribbons_follow() {
        let p = Play::read(&Nif::parse(&openck_testdata::comets()).unwrap()).unwrap();
        let mut live = Live::default();
        let f = p.run(&mut live, None, 1.0);
        assert!(f.dots.is_empty());
        let all = &f.ribbons[0].1;
        // The youngest has only one point as yet.
        assert!((8..=10).contains(&all.len()), "{}", all.len());
        let old = &all[0];
        assert!(old.is_sorted_by(|a, b| a.at[2] < b.at[2] && a.along < b.along) && old[0].along == 0.0 && old.len() <= 32);
        // Half a second at about 4 units a second; the bands are across the way and across each other.
        let long = old[old.len() - 1].at[2] - old[0].at[2];
        assert!((1.3..2.5).contains(&long), "{long}");
        for r in old {
            let [a, b] = r.sides;
            assert!(dot(a, b).abs() < 1e-4 && a[2].abs() < 1e-3 && b[2].abs() < 1e-3 && dot(a, a) > 0.2, "{r:?}");
            assert!((dot(a, a) - dot(b, b)).abs() < 1e-3);
        }
        // The particles die at 2 seconds, their ribbons half a second later.
        let many = p.run(&mut live, None, 5.0).ribbons[0].1.len();
        assert!((23..=26).contains(&many), "{many}");
    }

    #[test]
    fn a_ribbon_turns_and_runs_out() {
        let mut t = Trail::default();
        for i in 0..20 {
            let x = i as f32;
            // Along X, then up.
            let at = if i < 10 { [x, 0.0, 0.0] } else { [9.0, 0.0, x - 9.0] };
            t.grow(x * 0.1, at, 2.0, [1.0; 4], 100);
        }
        assert_eq!((t.knots.len(), t.most), (20, 20));
        for k in &t.knots {
            assert!(k.sides.iter().all(|s| dot(*s, k.way).abs() < 1e-4 && (dot(*s, *s) - 1.0).abs() < 1e-4), "{k:?}");
        }
        // A step shorter than a sixtieth moves the head, no more.
        t.grow(1.91, [9.0, 0.0, 10.5], 2.0, [1.0; 4], 100);
        assert_eq!((t.knots.len(), t.knots[19].at[2]), (20, 10.5));
        t.trim(1.95, 1.0);
        let ribs = t.ribs(1.95, 1.0, &Transform::IDENTITY);
        assert!((ribs[0].at[2] - 0.5).abs() < 1e-3 && ribs.len() == 11, "{} {:?}", ribs.len(), ribs[0]);
        t.trim(5.0, 1.0);
        assert!(t.knots.is_empty() && t.ribs(5.0, 1.0, &Transform::IDENTITY).is_empty());
    }

    #[test]
    fn stones_fall() {
        let g = done(Action::HavokUpdate { nodes: vec![], modifier: -1 });
        assert!((g.speed[2] - (1.0 - 68.67)).abs() < 1e-3 && g.at[2] < 4.0);
    }

    #[test]
    fn steps_of_time() {
        let mut l = Live::default();
        let sum = |s: &[(f32, f32)]| s.iter().map(|x| x.1).sum::<f32>();
        let s = l.steps(Some(0), 0.5, 1.0, false);
        assert!(s.len() >= 15 && (sum(&s) - 0.5).abs() < 1e-4 && (s.last().unwrap().0 - 0.5).abs() < 1e-4);
        // Over the end and on.
        let s = l.steps(Some(0), 0.1, 1.0, false);
        assert!((sum(&s) - 0.6).abs() < 1e-4 && s.iter().all(|x| (0.0..1.0).contains(&x.0)), "{s:?}");
        assert!(l.steps(Some(0), 0.1, 1.0, false).is_empty(), "a pause");
        // Back in what is played once: from the start.
        l.steps(Some(1), 3.0, 4.0, true);
        l.states.push(State::default());
        assert!((sum(&l.steps(Some(1), 1.0, 4.0, true)) - 1.0).abs() < 1e-4 && l.states.is_empty());
    }

    fn grain() -> Grain {
        Grain { at: [3.0, 0.0, 4.0], speed: [1.0, 0.0, 1.0], age: 0.5, life: 1.0, radius: 1.0, angle: 0.0, spin: 0.0, color: [1.0; 4], scale: 1.0, frame: 0.0, frames: -1.0, changed: 0.0, step: 0.1, trail: Trail::default() }
    }

    fn done(a: Action) -> Grain {
        let mut g = grain();
        act(&mut Live::default(), &a, &mut g, &|_| Transform::IDENTITY, &|_| Transform::IDENTITY);
        g
    }

    #[test]
    fn forces() {
        let near = |a: V, b: V| assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4), "{a:?} {b:?}");
        let z = [0.0, 0.0, 1.0];
        let gravity = |force, decay| Action::Gravity { object: 0, axis: z, decay, strength: 10.0, force, turbulence: [0.0, 1.0], world_aligned: false };
        near(done(gravity(0, 0.0)).speed, [1.0, 0.0, 2.6]);
        near(done(gravity(0, 0.25)).speed, [1.0, 0.0, 1.0 + 1.6 * (-1.0f32).exp()]);
        near(done(gravity(1, 0.0)).speed, [1.0 - 0.96, 0.0, 1.0 - 1.28]);
        let drag = |range, falloff| Action::Drag { object: 0, axis: z, percent: 0.1, range, falloff };
        near(done(drag(9.0, 9.0)).speed, [1.0, 0.0, 0.7]);
        near(done(drag(4.0, 6.0)).speed, [1.0, 0.0, 0.85]);
        near(done(drag(1.0, 2.0)).speed, [1.0, 0.0, 1.0]);
        let bomb = |symmetry, decay_type| Action::Bomb { object: 0, axis: z, decay: 10.0, delta: 10.0, decay_type, symmetry };
        near(done(bomb(0, 0)).speed, [1.6, 0.0, 1.8]);
        near(done(bomb(0, 1)).speed, [1.3, 0.0, 1.4]);
        near(done(bomb(1, 0)).speed, [2.0, 0.0, 1.0]);
        near(done(bomb(2, 0)).speed, [1.0, 0.0, 2.0]);
        near(done(Action::Position).at, [3.1, 0.0, 4.1]);
        // From 3, 4 into the box from 0 to 2: 3 is 1, 4 is 0.
        near(done(Action::RecycleBound { offset: [0.0; 3], extent: [2.0, 2.0, 2.0], object: 0 }).at, [1.0, 0.0, 0.0]);
        near(done(Action::RecycleBound { offset: [-1.0; 3], extent: [2.0, 2.0, 2.0], object: 0 }).at, [-1.0, 0.0, 0.0]);
    }

    /// The speed is 1, 0, 1 from the point 3, 0, 4.
    #[test]
    fn colliders() {
        let near = |a: V, b: V| assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4), "{a:?} {b:?}");
        let wall = |x: f32, size: f32, bounce: f32, die: bool| Collider {
            bounce,
            spawn: false,
            die,
            spawn_modifier: -1,
            manager: -1,
            next: -1,
            object: x as Ref,
            plane: Some(([size; 2], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0])),
            radius: 0.0,
        };
        let ball = |x: f32, radius: f32| Collider { plane: None, radius, ..wall(x, 0.0, 0.5, false) };
        // The number of the node is where it is along X.
        let seen = |r: Ref| Transform { translation: [r as f32, 0.0, 4.0], ..Transform::IDENTITY };
        let after = |all: &[Collider], step: f32| {
            let mut g = Grain { step, ..grain() };
            hit(&all.iter().collect::<Vec<_>>(), &mut g, &seen);
            g
        };
        // A wall at 5: after 2 seconds of 3 the particle is thrown back at half the speed.
        let g = after(&[wall(5.0, 10.0, 0.5, false)], 3.0);
        near(g.at, [5.0, 0.0, 6.0]);
        near(g.speed, [-0.5, 0.0, 0.5]);
        assert!((g.step - 1.0).abs() < 1e-5 && g.age < g.life);
        assert_eq!(after(&[wall(5.0, 10.0, 0.5, false)], 1.0).at, grain().at, "it does not reach the wall");
        assert_eq!(after(&[wall(5.0, 3.0, 0.5, false)], 3.0).at, grain().at, "it flies over the wall");
        let g = after(&[wall(5.0, 10.0, 1.0, false), wall(4.0, 10.0, 1.0, true)], 3.0);
        near(g.at, [4.0, 0.0, 5.0]);
        assert!(g.age >= g.life, "the nearer one kills");
        // Within a ball round 3, 4 of the radius 2, and into one from outside.
        let g = after(&[ball(3.0, 2.0f32)], 3.0);
        near(g.speed, [-0.5, 0.0, -0.5]);
        assert!((dot(add(g.at, [3.0, 0.0, 4.0], -1.0), add(g.at, [3.0, 0.0, 4.0], -1.0)) - 4.0).abs() < 1e-3);
        near(after(&[ball(5.0, 2.0)], 3.0).speed, grain().speed);
        near(after(&[ball(5.0, 1.9)], 3.0).speed, after(&[ball(5.0, 1.9)], 9.0).speed);
        assert!(after(&[ball(5.0, 1.9)], 3.0).step < 3.0);
    }

    /// The middle of a round chimney is thicker than its edge.
    #[test]
    fn round_places() {
        let mut live = Live::default();
        let shape = [Shape::Cylinder { object: -1, radius: 10.0, height: 4.0 }, Shape::Sphere { object: -1, radius: 10.0 }];
        for shape in shape {
            let e = Emitter { shape, speed: [0.0; 2], declination: [0.0; 2], planar: [0.0; 2], color: [1.0; 4], radius: [1.0, 0.0], life: [1.0, 0.0] };
            let c = smoke().clouds;
            let far: Vec<f32> = (0..2000)
                .map(|_| {
                    let at = c.born(&mut live, &c.systems[0], &e, 0.0, &|_| Transform::IDENTITY).unwrap().at;
                    if matches!(e.shape, Shape::Sphere { .. }) { dot(at, at).sqrt() } else { at[0].hypot(at[1]) }
                })
                .collect();
            let half = far.iter().filter(|r| **r < 5.0).count();
            assert!(far.iter().all(|r| *r <= 10.001) && (900..1100).contains(&half), "{half}");
        }
    }

    #[test]
    fn looks() {
        let colors = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]];
        let color = |fade, bounds| done(Action::Color { fade, bounds, colors }).color;
        assert_eq!(color([0.0, 0.0], [0.0; 4]), colors[1]);
        assert_eq!(color([1.0, 0.0], [0.0, 1.0, 1.0, 1.0]), [0.5, 0.5, 0.0, 0.5]);
        assert_eq!(color([0.1, 0.0], [0.0, 0.0, 0.0, 1.0]), [0.0, 0.5, 0.5, 1.0]);
        assert_eq!(color([0.0, 0.25], [0.0, 0.1, 0.1, 0.2])[..3], colors[2][..3]);
        assert_eq!(done(Action::Scale(vec![0.0, 1.0, 5.0])).scale, 1.0);
        assert_eq!(done(Action::Scale(vec![0.0, 1.0])).scale, 0.5);
        // Eight changes in the life, four of them by its half: 0, 1, 2, then again from 1.
        assert_eq!(done(Action::SubTex { values: [0.0, 0.0, 2.0, 1.0, 0.0, 8.0, 0.0] }).frame, 2.0);
    }
}
