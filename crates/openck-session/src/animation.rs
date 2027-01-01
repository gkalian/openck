//! What a race can play: the files of animations its project names, the events of its behavior, and the table of its
//! attacks (docs/ck/animations.md).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use openck_facegen::head;
use openck_facegen::morph::Parts;
use openck_facegen::tri::Tri;
use openck_lang::{pick, tr};
use openck_mesh::hkx::anim::{Animation, Transform as Pose};
use openck_mesh::hkx::graph::{Graph, Kind};
use openck_mesh::hkx::tables::{self, CLIPS, Clips, Movement, SETS, clips_of, sets_of};
use openck_mesh::hkx::{Behavior, Hkx, Skeleton, animations, behaviors, bindings, characters, projects, skeletons};
use openck_mesh::nif::blocks::Transform;
use openck_plugins::GlobalId;

use crate::actor::USE_TRAITS;
use crate::folders::{find, u32_at};
use crate::hands::hands_of;
use crate::model::ModelRef;
use crate::{Form, Result, Session, other};

/// The project of a race: what its character is made of.
#[derive(Clone, Debug, Default)]
pub struct Project {
    /// `meshes/actors/canine/wolfproject.hkx`
    pub path: String,
    pub skeleton: String,
    pub behavior: String,
    /// Files of animations: the name as the CK lists it, and the path.
    pub animations: Vec<(String, String)>,
}

/// An animation with the bones it moves.
#[derive(Clone, Debug)]
pub struct Clip {
    pub animation: Animation,
    skeleton: Skeleton,
    /// The bone of each track.
    tracks: Vec<usize>,
    /// It is added to a pose instead of being one.
    pub additive: bool,
}

/// What the behavior of a race knows of its animations: which clips play a file, their events and how they move the
/// actor.
#[derive(Clone, Debug, Default)]
pub struct ClipTable {
    /// The names of the clips by the path of the file.
    files: HashMap<String, Vec<String>>,
    clips: Clips,
    /// The triggers of the clips of the graph by the path of the file.
    triggers: HashMap<String, Vec<Triggers>>,
    /// The events the behavior understands, in the order of the alphabet.
    pub events: Vec<String>,
}

/// The triggers of a clip: how fast it goes, and the events with their times, which may be counted from the end.
#[derive(Clone, Debug, Default, PartialEq)]
struct Triggers {
    speed: f32,
    events: Vec<(String, f32, bool)>,
}

impl ClipTable {
    /// The events of the clip that plays a file: by the table of clips or, as models are not in it, by the triggers of
    /// the graph. Of several clips one that goes forward is taken, then the one with the most triggers.
    pub fn events_of(&self, path: &str, duration: f32) -> Vec<(String, f32)> {
        if let Some((c, _)) = self.find(path, duration).filter(|x| !x.0.events.is_empty()) {
            return c.events.clone();
        }
        let best = self.triggers.get(path).and_then(|all| all.iter().max_by_key(|t| (t.speed > 0.0, t.events.len())));
        let time = |t: f32, from_end: bool| (if from_end { duration + t } else { t }).clamp(0.0, duration);
        best.map(|t| t.events.iter().map(|(n, x, end)| (n.clone(), time(*x, *end))).collect()).unwrap_or_default()
    }

    /// The clip that plays a file, and its movement. Of several the one that moves as long as the animation lasts is
    /// taken, then any that moves: a few of the game's have numbers of an older animation.
    pub fn find(&self, path: &str, duration: f32) -> Option<(&tables::Clip, Option<&Movement>)> {
        let all = self.files.get(path)?.iter().filter_map(|n| self.clips.find(n));
        all.min_by_key(|(_, m)| m.map_or(2, |m| i32::from((m.duration - duration).abs() > 0.02)))
    }

    fn add(&mut self, file: String, clip: &str) {
        let all = self.files.entry(file).or_default();
        if !all.iter().any(|c| c == clip) {
            all.push(clip.to_string());
        }
    }
}

/// The movable forms of a face, by the shape of the head they are for.
#[derive(Clone, Debug, Default)]
pub struct FaceMorphs(HashMap<String, Arc<Tri>>);

impl FaceMorphs {
    /// How far the vertices of the shapes go with these weights of forms.
    pub fn moved(&self, weights: &[(&str, f32)]) -> HashMap<String, Vec<[f32; 3]>> {
        let mut out = HashMap::new();
        for (shape, t) in &self.0 {
            let on: Vec<_> = weights.iter().filter(|w| w.1 != 0.0).filter_map(|w| Some((t.morph(w.0)?, w.1))).collect();
            if on.is_empty() {
                continue;
            }
            let at = |i: usize| on.iter().fold([0.0; 3], |s, (m, w)| {
                let d = m.delta(i);
                std::array::from_fn(|k| s[k] + d[k] * w)
            });
            out.insert(shape.clone(), (0..t.vertices.len()).map(at).collect());
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A row of Event Data.
#[derive(Clone, Debug, PartialEq)]
pub enum EventRow {
    /// A race that has the attack, but no set of things in the hands plays it.
    Missing(String),
    Event(String),
    Clip {
        name: String,
        /// Numbers of the sets.
        sets: Vec<usize>,
        mark: Mark,
        hit: f32,
        to_hit: [f32; 3],
        whole: [f32; 3],
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    None,
    Mirrored,
    /// Another clip of the same event is for the same set.
    Twice,
}

/// Event Data of a race.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventData {
    pub sets: Vec<String>,
    pub rows: Vec<EventRow>,
    /// Clips without data or without a hit; the CK writes them as warnings.
    pub warnings: Vec<String>,
}

/// The beginnings of events that are attacks: whether they are powerful and whether they are bashes.
const ATTACKS: [(&str, bool, bool); 4] = [("attackStart", false, false), ("attackPowerStart", true, false), ("bashStart", false, true), ("bashPowerStart", true, true)];
const HIT: &str = "HitFrame";

/// A path next to a file's folder, with `..` taken away.
fn beside(file: &str, path: &str) -> String {
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop();
    let path = path.to_lowercase().replace('\\', "/");
    for p in path.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if p == ".." {
            parts.pop();
        } else {
            parts.push(p);
        }
    }
    parts.join("/")
}

/// Where the project of a behavior is: the folder over that of the graph.
fn home_of(behavior: &str) -> String {
    let mut parts: Vec<&str> = behavior.split('/').collect();
    parts.pop();
    parts.join("/")
}

/// The clips of an event: its name, whether they are mirrored, a clip and its sets.
type Played = (String, bool, BTreeMap<String, Vec<usize>>);

fn placed(t: &Pose) -> Transform {
    let [x, y, z, w] = t.rot;
    let rotation = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    Transform { translation: t.pos, rotation, scale: t.scale[0] }
}

/// What takes the bones, by their lowercase names, from the skeleton to a model at rest.
fn shifts(sk: &Skeleton, rest: &HashMap<Vec<u8>, Transform>) -> Vec<(Vec<u8>, Transform)> {
    let name = |i: usize| sk.bones[i].to_ascii_lowercase().into_bytes();
    let mut by: Vec<Option<Transform>> = Vec::with_capacity(sk.bones.len());
    for i in 0..sk.bones.len() {
        let up = sk.parents.get(i).and_then(|p| usize::try_from(*p).ok()).filter(|p| *p < i);
        by.push(match up {
            Some(p) => by[p],
            None => rest.get(&name(i)).zip(sk.pose.get(i)).map(|(r, own)| r.then(&placed(own).inverse())),
        });
    }
    by.into_iter().enumerate().filter_map(|(i, t)| Some((name(i), t?))).collect()
}

impl Clip {
    /// Where the bones are at a point in time, by their lowercase names.
    pub fn pose(&self, time: f32) -> HashMap<Vec<u8>, Transform> {
        let mut local = self.skeleton.pose.clone();
        for (bone, t) in self.tracks.iter().zip(self.animation.sample(time)) {
            if let Some(l) = local.get_mut(*bone) {
                *l = if self.additive { l.mul(&t) } else { t };
            }
        }
        self.skeleton.bones.iter().map(|b| b.to_ascii_lowercase().into_bytes()).zip(self.skeleton.world(&local).iter().map(placed)).collect()
    }

    /// The same for a model whose nodes are at rest at `rest`. The skeleton of a model may begin at zero wherever its
    /// node is, so each root goes where the model has it.
    pub fn pose_in(&self, time: f32, rest: &HashMap<Vec<u8>, Transform>) -> HashMap<Vec<u8>, Transform> {
        let mut pose = self.pose(time);
        for (name, by) in shifts(&self.skeleton, rest) {
            if let Some(t) = pose.get_mut(&name) {
                *t = by.then(t);
            }
        }
        pose
    }

    /// Notes of the animation: time and text.
    pub fn notes(&self) -> Vec<(f32, String)> {
        let mut all: Vec<_> = self.animation.annotations.iter().flat_map(|a| &a.1).map(|a| (a.time, a.text.clone())).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    }
}

impl Session {
    fn hkx(&self, path: &str) -> Result<Hkx> {
        let Some(b) = self.fs.read(path)? else { return other(tr!("no file {path}", "нет файла {path}")) };
        Hkx::parse(&b).or_else(|e| other(format!("{path}: {e}")))
    }

    /// The behavior graph of a race for a sex: `NAM3`, then a file under `MNAM` and one under `FNAM`.
    pub fn graph_of(&self, race: GlobalId, female: bool) -> Option<String> {
        let (_, f) = self.shown_fields(race)?;
        let from = f.iter().position(|x| x.sig.0 == *b"NAM3")?;
        let (mut woman, mut files) = (false, [None, None]);
        for x in &f[from + 1..] {
            match &x.sig.0 {
                b"MNAM" => woman = false,
                b"FNAM" => woman = true,
                b"MODL" => files[usize::from(woman)] = files[usize::from(woman)].take().or(Some(ModelRef::file(&self.encoding.decode(&x.data)).path)),
                b"MODT" | b"MODS" => {}
                _ => break,
            }
        }
        let [man, own] = files;
        if female { own.or(man) } else { man }.filter(|p| !p.is_empty())
    }

    /// The base object of a reference as its record has it: the world need not be read.
    pub fn base_object(&self, reference: GlobalId) -> Option<GlobalId> {
        let (p, f) = self.shown_fields(reference)?;
        u32_at(&find(&f, b"NAME")?.data, 0).map(|x| self.set.to_global(p, openck_esp::FormId(x)))
    }

    pub fn actor_race(&self, npc: GlobalId) -> Option<GlobalId> {
        let traits = self.template_for(npc, USE_TRAITS);
        let (p, f) = self.shown_fields(traits)?;
        u32_at(&find(&f, b"RNAM")?.data, 0).map(|x| self.set.to_global(p, openck_esp::FormId(x)))
    }

    /// The project of a race. As in the CK: the animations the character names, then those that only lie in its folder.
    pub fn project_of(&self, race: GlobalId, female: bool) -> Result<Project> {
        let Some(path) = self.graph_of(race, female) else { return other(pick("the race has no behavior graph",
            "у расы нет графа поведения")) };
        self.project_at(path)
    }

    /// The events and the clips of the behavior of a model, by its project as the NIF names it (under `Meshes`).
    pub fn behavior_table(&self, project: &str) -> Result<ClipTable> {
        self.clip_table(&self.model_project(project)?)
    }

    /// The project of the behavior of a model, as the NIF names it (under `Meshes`).
    pub fn model_project(&self, project: &str) -> Result<Project> {
        self.project_at(ModelRef::file(project).path)
    }

    fn project_at(&self, path: String) -> Result<Project> {
        let bad = |e: openck_mesh::hkx::Error| crate::Error::Other(format!("{path}: {e}"));
        let names = projects(&self.hkx(&path)?).map_err(bad)?;
        let Some(file) = names.first().map(|n| beside(&path, n)) else { return other(tr!("{path}: a project without a character",
            "{path}: проект без персонажа")) };
        let Some(c) = characters(&self.hkx(&file)?).map_err(bad)?.into_iter().next() else { return other(tr!("{file}: no character",
            "{file}: нет персонажа")) };
        let short = |p: &str| p.rsplit(['\\', '/']).next().unwrap_or(p).to_string();
        let mut animations: Vec<(String, String)> = c.animations.iter().map(|a| (short(a), beside(&path, a))).collect();
        let seen: BTreeSet<String> = animations.iter().map(|a| a.0.to_lowercase()).collect();
        let folder = beside(&path, "animations");
        if let Ok(dir) = std::fs::read_dir(self.game.join("Data").join(&folder)) {
            let mut more: Vec<String> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            more.retain(|n| n.to_lowercase().ends_with(".hkx") && !seen.contains(&n.to_lowercase()));
            more.sort_by_key(|n| n.to_lowercase());
            animations.extend(more.into_iter().map(|n| (n.clone(), format!("{folder}/{}", n.to_lowercase()))));
        }
        Ok(Project { skeleton: beside(&path, &c.skeleton), behavior: beside(&path, &c.behavior), path, animations })
    }

    pub fn clip(&self, project: &Project, path: &str) -> Result<Clip> {
        let bad = |e: openck_mesh::hkx::Error| crate::Error::Other(format!("{path}: {e}"));
        let h = self.hkx(path)?;
        let Some(animation) = animations(&h).map_err(bad)?.into_iter().next() else { return other(tr!("{path}: no animation",
            "{path}: нет анимации")) };
        let b = bindings(&h).map_err(bad)?.into_iter().next().unwrap_or_default();
        // The first skeleton is that of the body, the second one that of the ragdoll.
        let Some(skeleton) = skeletons(&self.hkx(&project.skeleton)?).map_err(bad)?.into_iter().next() else { return other(tr!("{}: no skeleton",
            "{}: нет скелета", project.skeleton)) };
        let tracks = if b.bones.is_empty() { (0..animation.tracks).collect() } else { b.bones.iter().map(|x| usize::try_from(*x).unwrap_or(usize::MAX)).collect() };
        Ok(Clip { animation, skeleton, tracks, additive: b.blend != 0 })
    }

    /// The graphs of a project: that of its behavior and those of the behaviors it names.
    fn each_graph(&self, project: &Project, f: impl FnMut(&Graph)) -> Result<()> {
        self.graphs_from(&project.path, project.behavior.clone(), f)
    }

    /// A graph and those it names, by their paths from the file `base`.
    fn graphs_from(&self, base: &str, first: String, mut f: impl FnMut(&Graph)) -> Result<()> {
        let (mut todo, mut seen) = (vec![first], BTreeSet::new());
        while let Some(file) = todo.pop() {
            if !seen.insert(file.clone()) || self.fs.read(&file)?.is_none() {
                continue;
            }
            let Some(g) = Graph::read(&self.hkx(&file)?).or_else(|e| other(format!("{file}: {e}")))? else { continue };
            for n in g.nodes.values() {
                if let Kind::Reference { behavior } = &n.kind {
                    todo.push(beside(base, behavior));
                }
            }
            f(&g);
        }
        Ok(())
    }

    /// The events a behavior understands, in the order of the alphabet. `file` is what an IDLE names: the main graph of a
    /// project, not the project.
    pub fn behavior_events(&self, file: &str) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        let path = ModelRef::file(file).path;
        self.graphs_from(&home_of(&path), path.clone(), |g| out.extend(g.events.iter().cloned()))?;
        out.sort_by_key(|e| e.to_lowercase());
        out.dedup();
        Ok(out)
    }

    /// The clips of a project: those of its behavior and of the behaviors it names, with what the table of clips says of
    /// them.
    pub fn clip_table(&self, project: &Project) -> Result<ClipTable> {
        let mut out = ClipTable::default();
        self.each_graph(project, |g| {
            for n in g.nodes.values() {
                if let Kind::Clip { animation, speed, triggers, .. } = &n.kind {
                    let file = beside(&project.path, animation);
                    let events = triggers.iter().filter_map(|t| Some((g.events.get(t.event)?.clone(), t.time, t.from_end))).collect();
                    out.triggers.entry(file.clone()).or_default().push(Triggers { speed: *speed, events });
                    out.add(file, &n.name);
                }
            }
            out.events.extend(g.events.iter().cloned());
        })?;
        out.events.sort_by_key(|e| e.to_lowercase());
        out.events.dedup();
        if let Some(b) = self.fs.read(CLIPS)? {
            let clips = clips_of(&String::from_utf8_lossy(&b), &project.path).or_else(|e| other(format!("{CLIPS}: {e}")))?;
            out.clips = clips.unwrap_or_default();
        }
        Ok(out)
    }

    /// The movable forms of the face of an actor.
    pub fn face_morphs(&self, npc: GlobalId) -> FaceMorphs {
        let mut out = FaceMorphs::default();
        let Some((p, rec)) = self.set.winner(self.template_for(npc, USE_TRAITS)) else { return out };
        let Ok(n) = head::NpcHead::read(&self.set, p, rec) else { return out };
        let Some(race) = n.race.and_then(|r| head::RaceHead::load(&self.set, r)) else { return out };
        let mut parts = Parts::new(&self.fs);
        for part in head::head_of(&self.set, &n, &race).parts {
            if let Some((_, t)) = parts.get(&part).tris.iter().find(|t| t.0 == head::tri_kind::EXPRESSIONS) {
                out.0.insert(part.edid.clone(), t.clone());
            }
        }
        out
    }

    /// The events the behavior of a race understands that are attacks: their names, whether powerful, whether a bash.
    pub fn attack_events(&self, race: GlobalId) -> Result<Vec<(String, bool, bool)>> {
        let p = self.project_of(race, false)?;
        let all: Vec<Behavior> = behaviors(&self.hkx(&p.behavior)?).or_else(|e| other(format!("{}: {e}", p.behavior)))?;
        let kind = |e: &String| {
            let (_, power, bash) = ATTACKS.iter().find(|a| e.get(..a.0.len()).is_some_and(|x| x.eq_ignore_ascii_case(a.0)))?;
            Some((e.clone(), *power, *bash))
        };
        Ok(all.iter().flat_map(|b| &b.events).filter_map(kind).collect())
    }

    /// Update Events: the attacks become those of the behavior. New ones come with the CK's values, those it does not
    /// know go. Returns how many came and went.
    pub fn update_attacks(&mut self, form: &mut Form) -> Result<(usize, usize)> {
        let events = self.attack_events(form.form)?;
        let strong = self.game_setting("fPowerAttackDefaultBonus").unwrap_or(3.0);
        let angle = self.game_setting("fCombatHitConeAngle").unwrap_or(35.0);
        let list = match form.list("Attacks") {
            Some(l) => l,
            None => return other(pick("the race has no place for attacks", "у расы нет места для атак")),
        };
        let mut all = form.elements_at(&list);
        let name = |el: &[(openck_model::Path, Vec<u8>)]| el.iter().find(|x| x.0 == [1]).map(|x| self.encoding.decode(&x.1).trim_end_matches('\0').to_string()).unwrap_or_default();
        let before = all.len();
        all.retain(|el| events.iter().any(|e| e.0.eq_ignore_ascii_case(&name(el))));
        let gone = before - all.len();
        let mut came = 0;
        for (e, power, bash) in events {
            if all.iter().any(|el| name(el).eq_ignore_ascii_case(&e)) {
                continue;
            }
            let damage: f32 = if power { strong } else { 1.0 };
            let flags = u32::from(bash) << 1 | u32::from(power) << 2;
            // Damage, chance, spell, flags, attack and strike angle, stagger, type, knockdown, recovery, stamina.
            let n = [damage.to_bits(), 1f32.to_bits(), 0, flags, 0, angle.to_bits(), 0, 0, 0, 0, 1f32.to_bits()];
            let text = self.encoding.encode(&e).or_else(|_| other(tr!("{e}: the name is not in the encoding of the plugin",
                "{e}: имя не в кодировке плагина")))?;
            all.push(vec![(vec![0], n.iter().flat_map(|x| x.to_le_bytes()).collect()), (vec![1], [text, vec![0]].concat())]);
            came += 1;
        }
        if came + gone > 0 {
            form.set_elements_at(&list, &all)?;
        }
        Ok((came, gone))
    }

    /// The table of Event Data. `events` are those of the race with their chance; `only` leaves the clips of these sets.
    pub fn event_data(&self, race: GlobalId, events: &[(String, f32)], only: &[usize]) -> Result<EventData> {
        let Some(path) = self.graph_of(race, false) else { return other(pick("the race has no behavior graph",
            "у расы нет графа поведения")) };
        let text = |p: &str| -> Result<String> { self.fs.read(p)?.map_or_else(|| other(tr!("no file {p}",
            "нет файла {p}")), |b| Ok(String::from_utf8_lossy(&b).into_owned())) };
        let bad = |e: openck_mesh::hkx::Error| crate::Error::Other(e.to_string());
        let sets = sets_of(&text(SETS)?, &path).map_err(bad)?;
        let flags = self.open_form(race)?.bytes(b"VNAM").and_then(|b| u32_at(&b, 0)).unwrap_or(u32::MAX);
        let hands = hands_of(&sets, flags);
        let clips = clips_of(&text(CLIPS)?, &path).map_err(bad)?.unwrap_or_default();
        let mut out = EventData { sets: hands.iter().map(|h| h.name.clone()).collect(), ..Default::default() };
        let mut all: BTreeMap<String, Played> = BTreeMap::new();
        for (i, h) in hands.iter().enumerate() {
            for a in sets[h.set].attacks.iter().filter(|a| !a.clips.is_empty() && events.iter().any(|e| e.0.eq_ignore_ascii_case(&a.event))) {
                let e = all.entry(a.event.to_lowercase()).or_insert_with(|| (a.event.clone(), a.mirrored, BTreeMap::new()));
                for c in &a.clips {
                    e.2.entry(c.clone()).or_default().push(i);
                }
            }
        }
        let played: BTreeSet<String> = all.keys().cloned().collect();
        for (event, mirrored, by_clip) in all.into_values() {
            let mut rows = Vec::new();
            let mut taken = BTreeSet::new();
            // The CK sorts without letter case.
            let mut by_clip: Vec<_> = by_clip.into_iter().collect();
            by_clip.sort_by_key(|c| c.0.to_lowercase());
            for (name, sets) in by_clip {
                if !only.is_empty() && !sets.iter().any(|i| only.contains(i)) {
                    continue;
                }
                let Some((c, moves)) = clips.find(&name) else {
                    out.warnings.push(tr!("{name}: the clip is not in {CLIPS}", "{name}: клипа нет в {CLIPS}"));
                    continue;
                };
                let Some(hit) = c.event(HIT) else {
                    out.warnings.push(tr!("{name}: the clip has no {HIT}", "{name}: у клипа нет {HIT}"));
                    continue;
                };
                let mark = match mirrored {
                    true => Mark::Mirrored,
                    false if sets.iter().any(|i| taken.contains(i)) => Mark::Twice,
                    false => Mark::None,
                };
                taken.extend(sets.iter().copied());
                let (to_hit, whole) = moves.map_or(([0.0; 3], [0.0; 3]), |m| (m.at(hit), m.whole()));
                rows.push(EventRow::Clip { name, sets, mark, hit, to_hit, whole });
            }
            if only.is_empty() || !rows.is_empty() {
                out.rows.push(EventRow::Event(event));
                out.rows.append(&mut rows);
            }
        }
        if only.is_empty() {
            let missing = events.iter().filter(|e| e.1 > 0.0 && !played.contains(&e.0.to_lowercase()));
            out.rows.extend(missing.map(|e| EventRow::Missing(e.0.clone())));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An IDLE names the main graph of a project, and a graph names others from the folder of the project.
    #[test]
    fn graphs_of_an_idle() {
        let file = ModelRef::file("Actors\\Canine\\Behaviors Wolf\\WolfBehavior.hkx").path;
        assert_eq!(beside(&home_of(&file), "Behaviors Wolf\\Attack.hkx"), "meshes/actors/canine/behaviors wolf/attack.hkx");
    }

    /// Of the clips that play a file the one with the numbers of this animation is taken.
    #[test]
    fn clip_of_a_file() {
        let clip = |name: &str, id: u32| tables::Clip { name: name.into(), id, events: Vec::new() };
        let moves = |id: u32, duration: f32| Movement { id, duration, ..Default::default() };
        let clips = Clips { clips: vec![clip("Stand", 1), clip("Old", 2), clip("Walk", 3)], movements: vec![moves(2, 1.7), moves(3, 1.2)] };
        let mut t = ClipTable { clips, ..Default::default() };
        for c in ["Stand", "Old", "Walk", "Walk", "Unknown"] {
            t.add("a/walk.hkx".into(), c);
        }
        t.add("a/stand.hkx".into(), "stand");
        t.add("a/none.hkx".into(), "Unknown");
        assert_eq!(t.files["a/walk.hkx"].len(), 4);
        let name = |path: &str, duration: f32| t.find(path, duration).map(|(c, m)| (c.name.as_str(), m.map(|m| m.id)));
        assert_eq!(name("a/walk.hkx", 1.21), Some(("Walk", Some(3))));
        assert_eq!(name("a/walk.hkx", 1.7), Some(("Old", Some(2))));
        assert_eq!(name("a/walk.hkx", 5.0), Some(("Old", Some(2))), "any that moves");
        assert_eq!(name("a/stand.hkx", 1.0), Some(("Stand", None)));
        assert_eq!(name("a/none.hkx", 1.0), None);
        assert_eq!(name("a/other.hkx", 1.0), None);
    }

    /// A model has no table of clips: the triggers of its graph say when something happens.
    #[test]
    fn triggers_of_a_lever() {
        let one = |speed, events: &[(&str, f32, bool)]| Triggers { speed, events: events.iter().map(|e| (e.0.to_string(), e.1, e.2)).collect() };
        let all = vec![one(1.0, &[]), one(1.0, &[("SoundPlay.Pull", 0.5, false), ("Done", -0.25, true)]), one(-1.0, &[("A", 0.0, false), ("B", 0.0, false), ("C", 0.0, false)])];
        let t = ClipTable { triggers: [("a/pull.hkx".to_string(), all)].into(), ..ClipTable::default() };
        assert_eq!(t.events_of("a/pull.hkx", 2.0), [("SoundPlay.Pull".to_string(), 0.5), ("Done".to_string(), 1.75)]);
        assert!(t.events_of("a/push.hkx", 2.0).is_empty());
    }

    /// The skeleton of a chain begins at zero, the chain itself hangs high: the bones go up with their root.
    #[test]
    fn a_skeleton_goes_to_its_model() {
        let at = |pos| Pose { pos, rot: [0.0, 0.0, 0.0, 1.0], scale: [1.0; 3] };
        let sk = Skeleton { bones: vec!["Base".into(), "Chain".into(), "Loose".into()], parents: vec![-1, 0, -1], pose: vec![at([0.0, 1.0, 0.0]), at([0.0, 0.0, 2.0]), at([5.0; 3])], ..Skeleton::default() };
        // The node is turned by a quarter about Z.
        let base = Transform { translation: [0.0, 0.0, 175.0], rotation: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], scale: 1.0 };
        let by: HashMap<_, _> = shifts(&sk, &HashMap::from([(b"base".to_vec(), base)])).into_iter().collect();
        assert_eq!(by[&b"base"[..]].apply([0.0, 1.0, 0.0]), [0.0, 0.0, 175.0]);
        assert_eq!(by[&b"chain"[..]].apply([0.0, 1.0, 2.0]), [0.0, 0.0, 177.0]);
        assert!(!by.contains_key(&b"loose"[..]), "the model has no such node");
    }
}
