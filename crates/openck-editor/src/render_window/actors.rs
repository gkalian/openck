//! The bodies of actors: the skin, the outfit and the head in the pose of the skeleton, as in the window of the actor
//! (docs/ck/render-window.md). Until a body is made, and without one, an actor is a box.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use glam::{Mat4, Vec3};
use openck_plugins::GlobalId;
use openck_session::Session;

use super::{Item, RenderWindow};
use crate::render::pick::Ray;
use crate::render::{ModelId, ModelState, Renderer};

/// How long a frame may make bodies: one is made anyway.
const TIME: Duration = Duration::from_millis(12);
/// The made files of the scene are apart from those of the windows of actors.
const OWN: u64 = 1 << 63;

pub(super) struct Body {
    /// The count of the session it was made at.
    looks: u64,
    pub parts: Vec<ModelId>,
    pub tall: f32,
}

impl Body {
    pub fn world(&self, it: &Item) -> Mat4 {
        it.world * Mat4::from_scale(Vec3::splat(self.tall))
    }

    pub fn hit(&self, it: &Item, r: &Renderer, ray: &Ray) -> Option<f32> {
        let world = self.world(it);
        self.parts.iter().filter_map(|m| r.hit(*m, &world, ray)).min_by(f32::total_cmp)
    }

    /// The box in the axes of the reference; `None` until something is loaded.
    pub fn bounds(&self, r: &mut Renderer) -> Option<(Vec3, Vec3)> {
        let of = |m: &ModelId| match r.state(*m) {
            ModelState::Ready { bounds, .. } => bounds,
            _ => None,
        };
        let (lo, hi) = self.parts.iter().filter_map(of).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        Some((lo * self.tall, hi * self.tall))
    }
}

#[derive(Default)]
pub(super) struct Actors {
    bodies: HashMap<GlobalId, Body>,
    /// All of the scene are made.
    done: bool,
}

fn actor(it: &Item) -> Option<GlobalId> {
    it.base.filter(|_| it.sig.is_some_and(|s| s.0 == *b"NPC_"))
}

impl RenderWindow {
    pub(super) fn body_of(&self, it: &Item) -> Option<&Body> {
        let b = self.actors.bodies.get(&actor(it)?)?;
        (self.show.bodies && !b.parts.is_empty()).then_some(b)
    }

    pub(super) fn read_actors(&mut self, s: &Session, r: &mut Renderer) {
        self.actors.done = true;
        if !self.show.bodies || self.read.is_none() {
            return;
        }
        let looks = s.looks();
        let start = Instant::now();
        let mut seen = HashSet::new();
        let all: Vec<GlobalId> = self.items.iter().filter(|i| actor(i).is_some() && self.visible(i)).filter_map(actor).filter(|n| seen.insert(*n)).collect();
        for npc in all {
            let old = self.actors.bodies.get(&npc).map(|b| b.looks);
            if old == Some(looks) {
                continue;
            }
            if start.elapsed() > TIME {
                self.actors.done = false;
                break;
            }
            let mut parts = Vec::new();
            // Without a look, as with an unknown race, the box stays.
            if let Ok(look) = s.actor_look(npc, looks | OWN) {
                let before = old.map_or_else(|| "made/none/".into(), |o| format!("made/{:08x}/{}/", npc.0, o | OWN));
                r.put(&before, look.files);
                parts = look.body.iter().map(|m| r.model(m)).collect();
            }
            self.actors.bodies.insert(npc, Body { looks, parts, tall: s.actor_height(npc) });
        }
    }

    pub(super) fn actors_busy(&self) -> bool {
        !self.actors.done
    }
}
