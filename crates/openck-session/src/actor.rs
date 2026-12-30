//! What an actor looks like: the head made as the CK makes FaceGen, the skin, the armor and the weapons
//! (docs/ck/form-windows.md#актёр).

use openck_esp::{Field, FormId, Sig};
use openck_facegen::{geom, head, tint};
use openck_lang::tr;
use openck_plugins::GlobalId;

use crate::folders::{find, u32_at};
use crate::model::{AltTextures, BodyLook, ModelRef};
use crate::{Result, Session, other};

/// Template Flags of ACBS.
pub(crate) const USE_TRAITS: u16 = 1;
const USE_INVENTORY: u16 = 1 << 8;
const SHIELD: u32 = 1 << 9;
/// Templates and leveled lists deeper than this are a loop.
pub(crate) const DEPTH: usize = 16;
/// LVLF: every entry is given.
pub(crate) const USE_ALL: u8 = 4;

/// The models of an actor.
#[derive(Clone, Debug, Default)]
pub struct ActorLook {
    pub head: Vec<ModelRef>,
    pub body: Vec<ModelRef>,
    /// Files made for it, by the paths the models name them with.
    pub files: Vec<(String, Vec<u8>)>,
    /// Why there is no head, though there should be one.
    pub error: Option<String>,
    /// How much taller than the models it is.
    pub tall: f32,
}

/// Types a look is made of.
pub(crate) const LOOKS: [&[u8; 4]; 12] = [b"NPC_", b"RACE", b"ARMO", b"ARMA", b"OTFT", b"LVLI", b"LVLN", b"HDPT", b"TXST", b"CLFM", b"WEAP", b"AMMO"];

pub(crate) type Fields = (usize, Vec<Field>);

/// What the parts of the body are chosen by.
struct Who {
    race: GlobalId,
    /// The race whose armor it wears (RNAM of RACE).
    armor_race: Option<GlobalId>,
    /// The biped objects of the head and of the hair, from 0 for slot 30; -1 is none.
    objects: [i32; 2],
    female: bool,
    look: BodyLook,
}

pub(crate) fn slots(f: &[Field]) -> u32 {
    find(f, b"BOD2").or_else(|| find(f, b"BODT")).and_then(|f| u32_at(&f.data, 0)).unwrap_or(0)
}

pub(crate) fn byte(f: &[Field], sig: &[u8; 4], at: usize) -> u8 {
    find(f, sig).and_then(|f| f.data.get(at)).copied().unwrap_or(0)
}

/// The biped objects of the head and of the hair of a race: in its DATA they are after the size.
fn objects_of(race: &[Field]) -> [i32; 2] {
    [68, 72].map(|at| find(race, b"DATA").and_then(|d| u32_at(&d.data, at)).map_or(-1, |x| x as i32))
}

/// What the slots of the clothes cover, by the biped objects of the head and of the hair of the race: whether the head is
/// not drawn at all, and the slot whose part of the hair is not.
fn under(objects: [i32; 2], covered: u32) -> (bool, Option<u16>) {
    let [head, hair] = objects.map(|n| u16::try_from(n).ok().filter(|n| *n < 32 && covered & 1 << n != 0));
    (head.is_some(), hair.map(|n| n + 30))
}

impl Session {
    pub(crate) fn ref_in(&self, p: usize, b: &[u8], at: usize) -> Option<GlobalId> {
        u32_at(b, at).filter(|&id| id != 0).map(|id| self.set.to_global(p, FormId(id)))
    }

    fn link_in(&self, (p, f): &Fields, sig: &[u8; 4]) -> Option<GlobalId> {
        self.ref_in(*p, &find(f, sig)?.data, 0)
    }

    pub(crate) fn links_in(&self, (p, f): &Fields, sig: &[u8; 4], at: usize) -> Vec<GlobalId> {
        f.iter().filter(|f| f.sig.0 == *sig).filter_map(|f| self.ref_in(*p, &f.data, at)).collect()
    }

    /// Whether an armor addon is for a race, or for the race whose armor that one wears, as the CK's window of armor asks.
    pub fn addon_fits(&self, addon: GlobalId, race: GlobalId) -> bool {
        let race = self.shown_fields(race).and_then(|r| self.link_in(&r, b"RNAM")).unwrap_or(race);
        self.shown_fields(addon).is_some_and(|f| self.link_in(&f, b"RNAM") == Some(race) || self.links_in(&f, b"MODL", 0).contains(&race))
    }

    /// What an open armor looks like on a body of its race: the third person models of its addons. A woman wears the man's
    /// where there is none for her.
    pub fn worn(&self, armor: &crate::Form, female: bool) -> Vec<ModelRef> {
        let Some(list) = armor.list("Armature") else { return Vec::new() };
        let ids: Vec<GlobalId> = (0..armor.value.element_count(&list) as u16)
            .filter_map(|i| match armor.value.get_path(&[&list[..], &[i]].concat())? {
                openck_model::Value::Int(x) => Some(GlobalId(*x as u32)),
                _ => None,
            })
            .collect();
        let race = armor.link(b"RNAM");
        let fit: Vec<GlobalId> = ids.iter().copied().filter(|g| race.is_some_and(|r| self.addon_fits(*g, r))).collect();
        let fit = if fit.is_empty() { ids.into_iter().take(1).collect() } else { fit };
        let model = |g: GlobalId| {
            let (p, f) = self.shown_fields(g)?;
            let man = || self.model_in(p, &f, b"MOD2", b"MO2S");
            if female { self.model_in(p, &f, b"MOD3", b"MO3S").or_else(man) } else { man() }
        };
        fit.into_iter().filter_map(model).collect()
    }

    /// The first addon that has the texture set for the skin of a man or of a woman.
    pub fn addon_with_skin(&mut self, set: GlobalId, female: bool) -> Option<GlobalId> {
        let sig = if female { b"NAM1" } else { b"NAM0" };
        let all = self.forms_of(Sig(*b"ARMA"));
        all.into_iter().find(|a| self.shown_fields(*a).is_some_and(|f| self.link_in(&f, sig) == Some(set)))
    }

    /// The model of an addon with an open texture set for its skin.
    pub fn skin_on(&self, set: &crate::Form, addon: GlobalId, female: bool) -> Option<ModelRef> {
        let (p, f) = self.shown_fields(addon)?;
        let mut m = if female { self.model_in(p, &f, b"MOD3", b"MO3S") } else { self.model_in(p, &f, b"MOD2", b"MO2S") }?;
        m.body = Some(Box::new(BodyLook { skin: self.form_slots(set), ..Default::default() }));
        Some(m)
    }

    /// The names of the 32 slots of the body, as the race calls them; without a race, as the first one does.
    pub fn slot_names(&mut self, race: Option<GlobalId>) -> Vec<String> {
        let race = race.or_else(|| self.forms_of(Sig(*b"RACE")).first().copied());
        let Some((_, f)) = race.and_then(|r| self.shown_fields(r)) else { return Vec::new() };
        f.iter().filter(|f| &f.sig.0 == b"NAME").map(|f| self.encoding.decode(&f.data)).collect()
    }

    /// Another number: actors may look another way than they did.
    pub fn looks(&self) -> u64 {
        self.looks
    }

    /// How much taller than its models an actor is: its height by the height of its race and sex.
    pub fn actor_height(&self, npc: GlobalId) -> f32 {
        let number = |d: &[u8], at: usize| u32_at(d, at).map(f32::from_bits).filter(|v| v.is_finite() && *v > 0.0);
        let Some(f) = self.shown_fields(self.template_for(npc, USE_TRAITS)) else { return 1.0 };
        let female = find(&f.1, b"ACBS").and_then(|a| u32_at(&a.data, 0)).unwrap_or(0) & 1 != 0;
        let own = find(&f.1, b"NAM6").and_then(|h| number(&h.data, 0)).unwrap_or(1.0);
        // DATA of RACE: seven skills, two bytes of nothing, the heights of a man and of a woman.
        let race = self.link_in(&f, b"RNAM").and_then(|r| self.shown_fields(r));
        let race = race.and_then(|r| number(&find(&r.1, b"DATA")?.data, if female { 20 } else { 16 })).unwrap_or(1.0);
        own * race
    }

    /// The actor to show for a form: an actor itself, the first one of a leveled list, or what a placed one is made of.
    pub fn actor_of(&self, g: GlobalId) -> Option<GlobalId> {
        let sig = |g: GlobalId| self.shown(g).map(|r| r.1.sig().0);
        let base = if sig(g)? == *b"ACHR" { self.link_in(&self.shown_fields(g)?, b"NAME")? } else { g };
        // No flag at all goes only through the lists.
        let npc = self.template_for(base, 0);
        (sig(npc)? == *b"NPC_").then_some(npc)
    }

    /// Whether the body of an actor is a woman's.
    pub fn actor_female(&self, npc: GlobalId) -> bool {
        let f = self.shown_fields(self.template_for(npc, USE_TRAITS));
        f.and_then(|f| u32_at(&find(&f.1, b"ACBS")?.data, 0)).unwrap_or(0) & 1 != 0
    }

    /// The actor `flag` of its template flags is taken from. Of a leveled list the first entry is taken.
    pub(crate) fn template_for(&self, npc: GlobalId, flag: u16) -> GlobalId {
        let mut g = npc;
        for _ in 0..DEPTH {
            let Some(f) = self.shown_fields(g) else { break };
            let next = match self.shown(g).map(|r| r.1.sig().0) {
                Some(s) if s == *b"LVLN" => self.links_in(&f, b"LVLO", 4).first().copied(),
                _ => {
                    let has = find(&f.1, b"ACBS").and_then(|a| a.data.get(18..20)).is_some_and(|b| u16::from_le_bytes([b[0], b[1]]) & flag != 0);
                    self.link_in(&f, b"TPLT").filter(|_| has)
                }
            };
            let Some(n) = next else { return g };
            g = n;
        }
        npc
    }

    /// How the actor looks by the records as they are now. `tag` goes into the paths of the made files: a new one is
    /// needed when the records have changed.
    pub fn actor_look(&self, npc: GlobalId, tag: u64) -> Result<ActorLook> {
        self.look(npc, npc, tag)
    }

    /// `whose` names the made files: `made/FORMID/TAG/…`.
    pub(crate) fn look(&self, npc: GlobalId, whose: GlobalId, tag: u64) -> Result<ActorLook> {
        let npc_ = self.shown(npc).is_some_and(|(_, r)| r.sig().0 == *b"NPC_");
        let traits = self.template_for(npc, USE_TRAITS);
        let Some(f) = self.shown_fields(traits).filter(|_| npc_) else { return other(tr!("{npc}: not an NPC",
            "{npc}: не NPC")) };
        let Some(race) = self.link_in(&f, b"RNAM") else { return other(tr!("{traits}: no race",
            "{traits}: нет расы")) };
        let Some(r) = self.shown_fields(race) else { return other(tr!("{traits}: no race {race}",
            "{traits}: нет расы {race}")) };
        let float = |b: &[u8], i: usize| u32_at(b, i * 4);
        let female = find(&f.1, b"ACBS").and_then(|a| u32_at(&a.data, 0)).unwrap_or(0) & 1 != 0;
        // The male one, then the female one.
        let skeletons: Vec<&Field> = r.1.iter().filter(|f| f.sig.0 == *b"ANAM").collect();
        let skeleton = skeletons.get(usize::from(female)).or(skeletons.first());
        let who = Who {
            race,
            armor_race: self.link_in(&r, b"RNAM"),
            objects: objects_of(&r.1),
            female,
            look: BodyLook {
                live: 0,
                holder: "",
                skeleton: skeleton.map(|f| ModelRef::file(&self.encoding.decode(&f.data)).path).unwrap_or_default(),
                tone: find(&f.1, b"QNAM").and_then(|q| Some([float(&q.data, 0)?, float(&q.data, 1)?, float(&q.data, 2)?])),
                skin: Default::default(),
                weight: find(&f.1, b"NAM7").and_then(|w| float(&w.data, 0)).map(|w| (f32::from_bits(w).clamp(0.0, 100.0) * 100.0) as u32),
            },
        };
        let mut out = ActorLook { tall: self.actor_height(npc), ..Default::default() };
        let gear = self.shown_fields(self.template_for(npc, USE_INVENTORY));
        let items = gear.as_ref().map(|g| self.carried(g)).unwrap_or_default();
        let worn = match gear.as_ref().and_then(|g| self.link_in(g, b"DOFT")).filter(|o| self.kind(*o) == *b"OTFT") {
            Some(o) => self.outfit_armor(o),
            None => self.best_armor(&items, race),
        };
        let covered = worn.iter().filter_map(|&a| self.shown_fields(a)).fold(0, |x, f| x | slots(&f.1));
        if let Some(skin) = self.link_in(&f, b"WNAM").or_else(|| self.link_in(&r, b"WNAM")) {
            self.addons(skin, &who, covered, &mut out.body);
        }
        for a in worn {
            self.addons(a, &who, 0, &mut out.body);
        }
        let arms = gear.as_ref().map(|g| self.at_hand(g)).unwrap_or_default();
        for (weapon, holder) in self.weapons(&arms) {
            let Some(mut m) = self.hung(weapon) else { continue };
            m.body = Some(Box::new(BodyLook { skeleton: who.look.skeleton.clone(), holder, ..Default::default() }));
            out.body.push(m);
        }
        match self.head(traits, &who, (whose, tag), covered, &mut out) {
            Ok(()) => {}
            Err(e) => out.error = Some(e),
        }
        Ok(out)
    }

    /// The models of an armor for the actor, but for those whose first slot is in `covered`.
    fn addons(&self, armor: GlobalId, who: &Who, covered: u32, out: &mut Vec<ModelRef>) {
        let Some(armor) = self.shown_fields(armor) else { return };
        let all: Vec<Fields> = self.links_in(&armor, b"MODL", 0).into_iter().filter_map(|a| self.shown_fields(a)).collect();
        let fits = |f: &Fields, race: GlobalId| self.link_in(f, b"RNAM") == Some(race) || self.links_in(f, b"MODL", 0).contains(&race);
        // The race's own addons, or those of the race whose armor it wears.
        let race = Some(who.race).filter(|&r| all.iter().any(|f| fits(f, r))).or(who.armor_race);
        for f in all.iter().filter(|f| race.is_some_and(|r| fits(f, r))) {
            let bits = slots(&f.1);
            if bits.isolate_lowest_one() & covered != 0 {
                continue;
            }
            let of = |female: bool| {
                let (path, alternates) = if female { (b"MOD3", b"MO3S") } else { (b"MOD2", b"MO2S") };
                Some((female, self.model_in(f.0, &f.1, path, alternates)?))
            };
            let Some((female, mut m)) = of(who.female).or_else(|| of(!who.female)) else { continue };
            let mut look = who.look.clone();
            let skin = self.link_in(f, if female { b"NAM1" } else { b"NAM0" });
            look.skin = skin.and_then(|t| self.texture_slots(t)).unwrap_or_default();
            // The slider of the weight: without it there is one model.
            if byte(&f.1, b"DNAM", 2 + usize::from(female)) & 2 == 0 {
                look.weight = None;
            }
            if bits & SHIELD != 0 {
                look.holder = "SHIELD";
            }
            m.body = Some(Box::new(look));
            out.push(m);
        }
    }

    fn head(&self, npc: GlobalId, who: &Who, (whose, tag): (GlobalId, u64), covered: u32, out: &mut ActorLook) -> Result<(), String> {
        let Some((p, rec)) = self.set.winner(npc) else { return Ok(()) };
        let n = head::NpcHead::read(&self.set, p, rec).map_err(|e| e.to_string())?;
        let Some(race) = n.race.and_then(|r| head::RaceHead::load(&self.set, r)).filter(|r| r.facegen) else { return Ok(()) };
        let h = head::head_of(&self.set, &n, &race);
        if !h.parts.iter().any(|x| x.kind == head::part_type::FACE) {
            return Ok(());
        }
        let nif = geom::Builder::new(&self.set, &self.fs).build(npc).map_err(|e| e.to_string())?;
        let mut m = ModelRef { path: format!("made/{:08x}/{tag}/head.nif", whose.0), ..Default::default() };
        m.body = Some(Box::new(BodyLook { skeleton: who.look.skeleton.clone(), ..Default::default() }));
        // A bad mask spoils the colour of the face only.
        match tint::Baker::new(&self.set, &self.fs).bake(npc) {
            Ok(image) => {
                let path = format!("made/{:08x}/{tag}/tint.dds", whose.0);
                let mut slots: [String; 8] = Default::default();
                slots[6] = path.clone();
                m.textures = h.shape_names().into_iter().map(|shape| AltTextures { shape, index: 0, slots: slots.clone() }).collect();
                out.files.push((path, tint::to_dds(&image)));
            }
            Err(e) => out.error = Some(e.to_string()),
        }
        out.files.push((m.path.clone(), nif.to_bytes()));
        out.head = vec![m.clone()];
        let (head, hair) = under(who.objects, covered);
        if head {
            return Ok(());
        }
        if let Some(slot) = hair {
            let all = h.parts.iter().filter(|x| x.kind == head::part_type::HAIR).map(|x| x.edid.clone()).collect();
            m.hidden = (all, slot);
        }
        out.body.push(m);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_under_helmets() {
        // A man: the head is slot 30, the hair 31.
        assert_eq!([0b100, 0b10, 0b11].map(|c| under([0, 1], c)), [(false, None), (false, Some(31)), (true, Some(31))]);
        // A race of its own numbers, and one without them.
        assert_eq!([0b11, 1 << 12, 1 << 13].map(|c| under([13, 12], c)), [(false, None), (false, Some(42)), (true, None)]);
        assert_eq!(under([-1, -1], u32::MAX), (false, None));
        // A medium race: the size before them is not the head.
        let data: Vec<u8> = [0u32; 16].into_iter().chain([1, 0, 1, 0, 9]).flat_map(u32::to_le_bytes).collect();
        assert_eq!(objects_of(&[Field::new(Sig(*b"DATA"), data)]), [0, 1]);
        assert_eq!(objects_of(&[]), [-1, -1]);
    }
}
