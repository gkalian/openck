//! The sequences of a model (`Open`, `Close`…) at a moment of time: where its nodes are, what is hidden and what the
//! numbers of its shaders are, docs/formats/nif.md#анимация.

use std::collections::{HashMap, HashSet};

use crate::nif::animation::{Channel, Controller, Part, Sequence, Target, Value, part};
use crate::nif::blocks::{AvObject, Parsed, Ref, Transform, parse_block};
use crate::nif::bolt::{Bolts, Pull};
use crate::nif::cloud::{Clouds, Dot, Drive, Live, Places, Rib};
use crate::nif::{Nif, Result};

/// A node or a mesh of the model.
#[derive(Clone, Debug)]
struct Piece {
    block: usize,
    /// In lowercase.
    name: Vec<u8>,
    parent: Option<usize>,
    own: Transform,
    hidden: bool,
}

/// What a track changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Place,
    Visible,
    /// The threshold of the alpha test, 0…255.
    Threshold,
    /// A number or a colour of a shader, by the numbers of nif.xml.
    Shader { effect: bool, color: bool, variable: u32 },
}

#[derive(Clone, Debug)]
struct Track {
    piece: usize,
    what: What,
    channel: Channel,
}

/// One sequence.
#[derive(Clone, Debug)]
pub struct Act {
    pub name: String,
    /// It is played once; the others go round.
    pub once: bool,
    /// In seconds.
    pub duration: f32,
    /// The text keys, by time.
    pub notes: Vec<(f32, String)>,
    start: f32,
    frequency: f32,
    tracks: Vec<Track>,
    drives: Vec<Drive>,
    pulls: Vec<Pull>,
    /// Tracks of what is not shown here.
    pub passed: usize,
}

/// A model with its sequences.
#[derive(Clone, Debug, Default)]
pub struct Play {
    /// Parents first.
    pieces: Vec<Piece>,
    /// In the order of the manager.
    pub acts: Vec<Act>,
    /// What moves without a sequence.
    free: Vec<(Controller, Track)>,
    pub clouds: Clouds,
    pub bolts: Bolts,
}

/// The model at a moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// Places in the model by the number of the block, of nodes and of meshes.
    pub places: HashMap<usize, Transform>,
    /// The same of nodes by the lowercase name, for the bones of skins.
    pub names: HashMap<Vec<u8>, Transform>,
    pub hidden: HashSet<usize>,
    /// The block of a mesh, what of its material changes and the value; a number is the first of the three.
    pub knobs: Vec<(usize, What, [f32; 3])>,
    /// The particles by the block of their system.
    pub dots: Vec<(usize, Vec<Dot>)>,
    /// The ribbons of particles that leave them, the same way.
    pub ribbons: Vec<(usize, Vec<Vec<Rib>>)>,
    /// Lightning by the block of its controller: a ribbon for each line.
    pub bolts: Vec<(usize, Vec<Vec<Rib>>)>,
}

fn finite(t: Transform) -> Transform {
    let ok = t.scale.is_finite() && t.translation.iter().chain(t.rotation.iter().flatten()).all(|x| x.is_finite());
    if ok { t } else { Transform::IDENTITY }
}

/// The matrix of a rotation w, x, y, z.
fn matrix([w, x, y, z]: [f32; 4]) -> [[f32; 3]; 3] {
    let n = (w * w + x * x + y * y + z * z).sqrt();
    if n < 1e-6 {
        return Transform::IDENTITY.rotation;
    }
    let [w, x, y, z] = [w, x, y, z].map(|v| v / n);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

/// What a controller of this kind changes; the variable of a shader is in the controller itself.
fn what(kind: &[u8], controller: Option<&Part>) -> Option<What> {
    match (kind, controller) {
        (b"NiTransformController", _) => Some(What::Place),
        (b"NiVisController", _) => Some(What::Visible),
        (b"BSNiAlphaPropertyTestRefController", _) => Some(What::Threshold),
        (_, Some(Part::Controller(c))) => match c.what {
            Target::Shader { effect, color, variable } => Some(What::Shader { effect, color, variable }),
            _ => None,
        },
        _ => None,
    }
}

impl Play {
    /// The model with its sequences and with what moves without them. A broken sequence is left out.
    pub fn read(nif: &Nif) -> Result<Play> {
        let parts: Vec<Option<Part>> = nif.blocks.iter().map(|b| part(b).ok().flatten()).collect();
        let at = |r: Ref| usize::try_from(r).ok().and_then(|i| parts.get(i)?.as_ref());
        // One that has only a behavior is moved from outside.
        if !parts.iter().any(|p| matches!(p, Some(Part::Sequence(_) | Part::Controller(_)))) && behavior(nif).is_none() {
            return Ok(Play::default());
        }
        let bs = nif.header.bs_version;
        let parsed: Vec<Option<Parsed>> = nif.blocks.iter().map(|b| parse_block(b, bs)).collect::<Result<_>>()?;
        let (clouds, mut bolts) = (Clouds::read(nif), Bolts::read(nif));
        let pieces = pieces(nif, &parsed, &clouds);
        let mut names: HashMap<&[u8], usize> = HashMap::new();
        for (i, p) in pieces.iter().enumerate().filter(|(_, p)| !p.name.is_empty()) {
            names.entry(&p.name).or_insert(i);
        }
        let text = |r: Ref| nif.string(r).map(|b| String::from_utf8_lossy(b).trim().to_string()).unwrap_or_default();
        let act = |s: &Sequence| {
            let rate = if s.frequency.is_finite() && s.frequency > 0.0 { s.frequency } else { 1.0 };
            let length = (s.stop - s.start) / rate;
            let (mut tracks, mut drives, mut pulls, mut passed) = (Vec::new(), Vec::new(), Vec::new(), 0);
            for b in &s.blocks {
                let piece = nif.string(b.node).and_then(|n| names.get(&n.to_ascii_lowercase()[..]).copied());
                let kind = nif.string(b.kind).unwrap_or_default();
                if let Some(p) = bolts.pull(nif, b.controller, b.interpolator_id, b.interpolator) {
                    pulls.push(p);
                    continue;
                }
                let system = piece.and_then(|p| clouds.systems.iter().position(|s| s.block == pieces[p].block));
                if let Some(d) = system.and_then(|s| clouds.drive(nif, s, b.id, &String::from_utf8_lossy(kind), b.interpolator)) {
                    drives.push(d);
                    continue;
                }
                match (piece, what(kind, at(b.controller)), Channel::read(nif, b.interpolator)) {
                    (Some(piece), Some(what), Some(channel)) => tracks.push(Track { piece, what, channel }),
                    _ => passed += 1,
                }
            }
            let mut notes: Vec<(f32, String)> = match at(s.text_keys) {
                Some(Part::TextKeys { keys, .. }) => keys.iter().map(|(t, r)| ((t - s.start) / rate, text(*r))).collect(),
                _ => Vec::new(),
            };
            notes.sort_by(|a, b| a.0.total_cmp(&b.0));
            let duration = if length.is_finite() { length.max(0.0) } else { 0.0 };
            Act { name: text(s.name), once: s.cycle == 2, duration, notes, start: s.start, frequency: rate, tracks, drives, pulls, passed }
        };
        let listed = parts.iter().flatten().find_map(|p| match p {
            Part::Controller(c) => match &c.what {
                Target::Manager { sequences, .. } => Some(sequences.iter().filter_map(|&r| at(r)).collect::<Vec<_>>()),
                _ => None,
            },
            _ => None,
        });
        let all = listed.filter(|l| !l.is_empty()).unwrap_or_else(|| parts.iter().flatten().collect());
        let acts = all.into_iter().filter_map(|p| if let Part::Sequence(s) = p { Some(act(s)) } else { None }).collect();
        let acts: Vec<Act> = acts;
        if acts.iter().flat_map(|a| &a.pulls).any(Pull::grows) {
            bolts.grow();
        }
        // Controllers with curves of their own; those of the sequences have none.
        let mut free = Vec::new();
        for (i, p) in parts.iter().enumerate() {
            let Some(Part::Controller(c)) = p else { continue };
            let Some(what) = what(nif.blocks[i].type_name.as_bytes(), p.as_ref()).filter(|_| c.active()) else { continue };
            let Some(channel) = Channel::read(nif, c.interpolator).filter(|c| !c.blends()) else { continue };
            // The target is the node or a property of the mesh.
            let holds = |p: &Piece| {
                let (shader, alpha) = match &parsed[p.block] {
                    Some(Parsed::TriShape(s)) => (s.shader, s.alpha),
                    Some(Parsed::Geometry(g)) => (g.shader, g.alpha),
                    _ => clouds.systems.iter().find(|s| s.block == p.block).map_or((-1, -1), |s| (s.system.shader, s.system.alpha)),
                };
                c.target >= 0 && (p.block as Ref == c.target || shader == c.target || alpha == c.target)
            };
            free.extend(pieces.iter().enumerate().filter(|(_, p)| holds(p)).map(|(piece, _)| (c.clone(), Track { piece, what, channel: channel.clone() })));
        }
        Ok(Play { pieces, acts, free, clouds, bolts })
    }

    /// Whether anything moves here.
    pub fn alive(&self) -> bool {
        !self.acts.is_empty() || self.moves()
    }

    /// Whether anything moves without a sequence.
    pub fn moves(&self) -> bool {
        !self.free.is_empty() || self.clouds.free() || self.bolts.free()
    }

    /// How long to show what moves without a sequence before it begins again: what goes once ends, and the last of its
    /// particles goes out.
    pub fn span(&self) -> f32 {
        let all = || self.free.iter().map(|x| &x.0).chain(self.clouds.curves()).chain(self.bolts.curves());
        if !self.moves() || all().any(|c| c.flags >> 1 & 3 != 2) {
            return if self.moves() { 60.0 } else { 0.0 };
        }
        all().map(|c| c.stop).filter(|x| x.is_finite()).fold(1.0, f32::max) + 3.0
    }

    /// The model with its particles, which go on from where `live` left them.
    pub fn run(&self, live: &mut Live, act: Option<usize>, time: f32) -> Frame {
        self.run_on(live, act, time, &HashMap::new())
    }

    /// The same with some of the nodes put where an animation of a behavior has them, by their lowercase names; the
    /// others go with their parents.
    pub fn run_on(&self, live: &mut Live, act: Option<usize>, time: f32, put: &HashMap<Vec<u8>, Transform>) -> Frame {
        let (whole, once) = act.and_then(|i| self.acts.get(i)).map_or((self.span(), false), |a| (a.duration, a.once));
        for (t, h) in live.steps(act, time, whole, once) {
            live.age += h;
            let a = act.and_then(|i| self.acts.get(i));
            let at = a.map_or(t, |a| a.start + t * a.frequency);
            self.bolts.step(live, at, a.map_or(&[], |a| &a.pulls));
            if self.clouds.systems.is_empty() {
                continue;
            }
            let (f, own) = self.pose(act, t, live.age, put);
            self.clouds.step(live, at, h, a.map_or(&[], |a| &a.drives), &Places { world: &f.places, own: &own });
        }
        let (mut f, own) = self.pose(act, time, live.age, put);
        let places = Places { world: &f.places, own: &own };
        let bolts = self.bolts.bands(live, |node| f.places.get(&node).copied().filter(|_| !f.hidden.contains(&node)));
        (f.dots, f.ribbons) = (self.clouds.dots(live, &places), self.clouds.ribbons(live, &places));
        f.bolts = bolts;
        f
    }

    /// The model `time` seconds after the start of a sequence, or as the file has it without one. What the sequence does
    /// not touch is as in the file.
    pub fn at(&self, act: Option<usize>, time: f32) -> Frame {
        self.pose(act, time, time, &HashMap::new()).0
    }

    /// `age` is the time of what moves without a sequence. With the places of the nodes in their parents.
    fn pose(&self, act: Option<usize>, time: f32, age: f32, put: &HashMap<Vec<u8>, Transform>) -> (Frame, HashMap<usize, Transform>) {
        let mut own: Vec<(Transform, bool)> = self.pieces.iter().map(|p| (p.own, p.hidden)).collect();
        let mut out = Frame::default();
        {
            let a = act.and_then(|i| self.acts.get(i));
            let time = a.map_or(0.0, |a| a.start + time * a.frequency);
            let free = self.free.iter().map(|(c, t)| (t, c.time(age)));
            for (t, time) in free.chain(a.iter().flat_map(|a| &a.tracks).map(|t| (t, time))) {
                let (to, hidden) = &mut own[t.piece];
                match (t.what, t.channel.at(time)) {
                    (What::Place, Some(Value::Transform { translation, rotation, scale })) => {
                        to.translation = translation.unwrap_or(to.translation);
                        to.rotation = rotation.map_or(to.rotation, matrix);
                        to.scale = scale.unwrap_or(to.scale);
                    }
                    (What::Visible, Some(Value::Bool(on))) => *hidden = !on,
                    (What::Threshold | What::Shader { color: false, .. }, Some(Value::Float(x))) => out.knobs.push((self.pieces[t.piece].block, t.what, [x, 0.0, 0.0])),
                    (What::Shader { color: true, .. }, Some(Value::Point(c))) => out.knobs.push((self.pieces[t.piece].block, t.what, c)),
                    _ => {}
                }
            }
        }
        let alone = self.pieces.iter().zip(&own).map(|(p, o)| (p.block, o.0)).collect();
        for (i, p) in self.pieces.iter().enumerate() {
            if let Some(up) = p.parent {
                own[i] = (own[up].0.then(&own[i].0), own[up].1 || own[i].1);
            }
            if let Some(t) = put.get(&p.name) {
                own[i].0 = *t;
            }
            let (place, hidden) = own[i];
            out.places.insert(p.block, place);
            out.names.entry(p.name.clone()).or_insert(place);
            if hidden {
                out.hidden.insert(p.block);
            }
        }
        (out, alone)
    }

    /// Blocks that are hidden in the file and that some sequence shows.
    pub fn revealed(&self) -> HashSet<usize> {
        let mut on = vec![false; self.pieces.len()];
        for t in self.acts.iter().flat_map(|a| &a.tracks).chain(self.free.iter().map(|x| &x.1)).filter(|t| t.what == What::Visible) {
            on[t.piece] = true;
        }
        for (i, p) in self.pieces.iter().enumerate() {
            on[i] |= p.parent.is_some_and(|up| on[up]);
        }
        let hidden = self.at(None, 0.0).hidden;
        self.pieces.iter().zip(on).filter(|(p, on)| *on && hidden.contains(&p.block)).map(|(p, _)| p.block).collect()
    }
}

/// The project of the behavior a model names (BSBehaviorGraphExtraData), as it is written.
pub fn behavior(nif: &Nif) -> Option<String> {
    let b = nif.blocks.iter().find(|b| b.type_name == "BSBehaviorGraphExtraData")?;
    let index = i32::from_le_bytes(b.data.get(4..8)?.try_into().ok()?);
    nif.string(index).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned())
}

fn pieces(nif: &Nif, parsed: &[Option<Parsed>], clouds: &Clouds) -> Vec<Piece> {
    let (mut out, mut seen) = (Vec::<Piece>::new(), vec![false; parsed.len()]);
    let mut todo: Vec<(Ref, Option<usize>)> = nif.roots.iter().rev().map(|&r| (r, None)).collect();
    while let Some((r, parent)) = todo.pop() {
        let Some((block, p)) = usize::try_from(r).ok().and_then(|i| Some((i, parsed.get(i)?))) else { continue };
        let Some(p) = p else {
            let Some(s) = clouds.systems.iter().find(|s| s.block == block).filter(|_| !seen[block]) else { continue };
            seen[block] = true;
            let name = nif.string(s.system.name).unwrap_or_default().to_ascii_lowercase();
            out.push(Piece { block, name, parent, own: finite(s.system.transform), hidden: s.system.flags & 1 != 0 });
            continue;
        };
        let (av, children): (&AvObject, &[Ref]) = match p {
            Parsed::Node(n) => (&n.av, &n.children),
            Parsed::TriShape(s) => (&s.av, &[]),
            Parsed::Geometry(g) => (&g.av, &[]),
            _ => continue,
        };
        if std::mem::replace(&mut seen[block], true) {
            continue;
        }
        let name = nif.string(av.net.name).unwrap_or_default().to_ascii_lowercase();
        out.push(Piece { block, name, parent, own: finite(av.transform), hidden: av.hidden() });
        let me = Some(out.len() - 1);
        todo.extend(children.iter().rev().map(|&c| (c, me)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door() -> Play {
        Play::read(&Nif::parse(&openck_testdata::door()).unwrap()).unwrap()
    }

    fn near(a: [f32; 3], b: [f32; 3]) {
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4), "{a:?} {b:?}");
    }

    /// The leaf turns round its hinge and its mesh goes with it.
    #[test]
    fn opens() {
        let d = door();
        let names: Vec<_> = d.acts.iter().map(|a| (a.name.as_str(), a.once, a.duration, a.passed)).collect();
        assert_eq!(names, [("Open", true, 2.0, 1), ("Blink", false, 1.0, 0)]);
        assert_eq!(d.acts[0].notes, [(0.0, "start".into()), (1.5, "Sound: Creak".into()), (2.0, "end".into())]);
        let corner = |f: &Frame| f.places[&2].apply([20.0, 0.0, 0.0]);
        near(corner(&d.at(None, 1.0)), [30.0, 0.0, 0.0]);
        near(corner(&d.at(Some(0), 0.0)), [30.0, 0.0, 0.0]);
        near(corner(&d.at(Some(0), 2.0)), [10.0, 20.0, 0.0]);
        let half = 20.0 * std::f32::consts::FRAC_1_SQRT_2;
        near(corner(&d.at(Some(0), 1.0)), [10.0 + half, half, 0.0]);
        near(d.at(Some(0), 9.0).names[&b"leaf"[..]].translation, [10.0, 0.0, 0.0]);
        // What there is no such sequence for is as in the file.
        assert_eq!(d.at(Some(7), 1.0), d.at(None, 0.0));
    }

    #[test]
    fn shaders_and_visibility() {
        let d = door();
        let alpha = What::Shader { effect: true, color: false, variable: 5 };
        assert_eq!(d.at(Some(0), 1.0).knobs, [(2, alpha, [0.5, 0.0, 0.0])]);
        assert!(d.at(None, 0.0).knobs.is_empty());
        let hidden = |act, t| {
            let mut h: Vec<_> = d.at(act, t).hidden.into_iter().collect();
            h.sort();
            h
        };
        assert_eq!(hidden(None, 0.0), [3, 4]);
        assert_eq!(hidden(Some(1), 0.2), [] as [usize; 0], "the lamp is shown with its mesh");
        assert_eq!(hidden(Some(1), 0.7), [3, 4]);
        assert_eq!(d.revealed(), HashSet::from([3, 4]));
    }

    /// A path without a sequence: an even speed over legs of different length, and the look along it.
    #[test]
    fn flies() {
        let p = Play::read(&Nif::parse(&openck_testdata::bird()).unwrap()).unwrap();
        assert!(p.alive() && p.acts.is_empty() && p.span() == 60.0);
        let at = |t: f32| p.at(None, t).places[&1];
        near(at(0.5).translation, [5.0, 0.0, 0.0]);
        near(at(0.5).apply([1.0, 0.0, 0.0]), [6.0, 0.0, 0.0]);
        near(at(3.0).translation, [10.0, 20.0, 0.0]);
        near(at(3.0).apply([1.0, 0.0, 0.0]), [10.0, 21.0, 0.0]);
        near(at(3.0).apply([0.0, 0.0, 1.0]), [10.0, 20.0, 1.0]);
        near(at(4.5).translation, [5.0, 0.0, 0.0]);
        assert!(!Play::read(&Nif::parse(&openck_testdata::blade()).unwrap()).unwrap().alive());
    }

    /// A lever with a behavior and no sequences: an animation puts its node, the mesh under it goes along.
    #[test]
    fn put_from_outside() {
        let nif = Nif::parse(&openck_testdata::lever()).unwrap();
        assert_eq!(behavior(&nif).as_deref(), Some("Levers\\Lever.hkx"));
        let p = Play::read(&nif).unwrap();
        assert!(!p.alive() && p.acts.is_empty());
        let t = Transform { translation: [0.0, 0.0, 7.0], ..Transform::IDENTITY };
        let f = p.run_on(&mut Live::default(), None, 0.0, &HashMap::from([(b"handle".to_vec(), t)]));
        near(f.places[&1].translation, [0.0, 0.0, 7.0]);
        near(f.places[&2].translation, [0.0, 0.0, 7.0]);
        near(p.at(None, 0.0).places[&2].translation, [3.0, 0.0, 0.0]);
    }

    #[test]
    fn broken() {
        let mut n = Nif::parse(&openck_testdata::door()).unwrap();
        // A node met twice and a sequence cut short.
        let i = n.blocks.iter().position(|b| b.type_name == "NiControllerSequence").unwrap();
        n.blocks[i].data.truncate(30);
        n.roots.push(1);
        let d = Play::read(&n).unwrap();
        assert_eq!((d.acts.len(), d.pieces.len()), (1, 5));
        n.blocks.retain(|b| b.type_name != "NiControllerSequence");
        assert!(Play::read(&n).unwrap().acts.is_empty());
    }

    #[test]
    fn quarter() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let t = Transform { rotation: matrix([h, 0.0, 0.0, h]), ..Transform::IDENTITY };
        near(t.apply([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
        assert_eq!(matrix([0.0; 4]), Transform::IDENTITY.rotation);
    }
}
