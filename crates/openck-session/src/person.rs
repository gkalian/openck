//! What the tabs of an actor's window show besides the actor's own fields: the face the race allows, the statistics the
//! CK counts, relationships, attacks of the race (docs/ck/form-windows.md#вкладки-актёра).

use openck_calc::npc::{self, Input, Settings, Stats, compute};
use openck_esp::Sig;
use openck_facegen::head::HeadPart;
use openck_facegen::tint::race_layers;
use openck_plugins::GlobalId;

use crate::folders::{find, u32_at};
use crate::{Form, Result, Session};

/// The distance of the far away model in DNAM.
const FAR_AWAY: std::ops::Range<usize> = 44..48;

/// The CK keeps no distance of an actor without a skin for far away. `None` if there is nothing to take off.
pub(crate) fn no_far_distance(form: &Form) -> Result<Option<Form>> {
    let far = form.link(b"ANAM").is_some();
    let Some(mut d) = form.bytes(b"DNAM").filter(|d| !far && d.get(FAR_AWAY).is_some_and(|x| x != [0; 4])) else { return Ok(None) };
    d[FAR_AWAY].fill(0);
    let mut out = form.clone();
    out.set_bytes(b"DNAM", Some(&d))?;
    Ok(Some(out))
}

const FEMALE: u32 = 1;
const AUTO_CALC: u32 = 0x10;

/// A tint layer of a race: the mask and the colours to choose from.
#[derive(Clone, Debug, PartialEq)]
pub struct TintLayer {
    pub index: u16,
    pub mask: String,
    pub default: Option<GlobalId>,
    pub presets: Vec<TintPreset>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TintPreset {
    pub color: GlobalId,
    pub name: String,
    pub rgb: [u8; 3],
    pub value: f32,
}

/// What a race lets the face of an actor of this sex have.
#[derive(Clone, Debug, Default)]
pub struct RaceFace {
    pub complexions: Vec<(GlobalId, String)>,
    pub hair_colors: Vec<(GlobalId, String)>,
    /// Numbers of the types of the nose, the brow, the eyes and the mouth.
    pub types: [Vec<u32>; 4],
    pub tints: Vec<TintLayer>,
    /// Default head parts of the race with their types.
    pub parts: Vec<(GlobalId, u32, String)>,
    /// Head parts that fit the race and the sex, with their types.
    pub fitting: Vec<(GlobalId, u32, String)>,
}

/// A relationship of an actor as its tab shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Relation {
    pub form: GlobalId,
    pub other: String,
    pub rank: &'static str,
    pub kind: String,
}

const RANKS: [&str; 9] = ["Lover", "Ally", "Confidant", "Friend", "Acquaintance", "Rival", "Foe", "Enemy", "Archnemesis"];

/// The actor's race and sex, as the form has them now.
pub fn race_and_sex(form: &Form) -> (Option<GlobalId>, bool) {
    let flags = form.bytes(b"ACBS").and_then(|b| u32_at(&b, 0)).unwrap_or(0);
    (form.link(b"RNAM"), flags & FEMALE != 0)
}

impl Session {
    pub fn race_face(&mut self, race: GlobalId, female: bool) -> RaceFace {
        let all = self.forms_of(Sig(*b"HDPT"));
        let mut out = RaceFace::default();
        let Some((p, rec)) = self.shown(race) else { return out };
        let Ok(fields) = rec.fields() else { return out };
        let name = |g: GlobalId| (g, self.editor_id(g));
        // MNAM and FNAM appear elsewhere in RACE too; the head data starts at NAM0.
        let (mut head, mut mine, mut types) = (false, !female, 0);
        for f in &fields {
            let link = || u32_at(&f.data, 0).filter(|&x| x != 0).map(|x| self.set.to_global(p, openck_esp::FormId(x)));
            match &f.sig.0 {
                b"NAM0" => head = true,
                b"MNAM" if head => (mine, types) = (!female, 0),
                b"FNAM" if head => (mine, types) = (female, 0),
                b"HEAD" if mine => out.parts.extend(link().and_then(|g| HeadPart::load(&self.set, g)).map(|h| (h.id, h.kind, h.edid))),
                b"MPAV" if mine && types < 4 => {
                    let bits = u32_at(&f.data, 0).unwrap_or(0);
                    out.types[types] = (0..32).filter(|i| bits >> i & 1 == 1).collect();
                    types += 1;
                }
                b"FTSM" if !female => out.complexions.extend(link().map(name)),
                b"FTSF" if female => out.complexions.extend(link().map(name)),
                b"AHCM" if !female => out.hair_colors.extend(link().map(name)),
                b"AHCF" if female => out.hair_colors.extend(link().map(name)),
                _ => {}
            }
        }
        for l in race_layers(&self.set, p, rec, female).unwrap_or_default() {
            let presets = l.presets.iter().map(|&(color, value)| TintPreset { color, name: self.editor_id(color), rgb: self.color_of(color), value });
            out.tints.push(TintLayer { index: l.index, default: l.default, presets: presets.collect(), mask: l.mask });
        }
        for g in all {
            let Some((q, f)) = self.shown_fields(g) else { continue };
            // Bits Male and Female; the races are a list of forms.
            let flags = find(&f, b"DATA").and_then(|d| d.data.first().copied()).unwrap_or(0);
            if flags & if female { 4 } else { 2 } == 0 {
                continue;
            }
            let races = find(&f, b"RNAM").and_then(|r| u32_at(&r.data, 0)).filter(|&x| x != 0).map(|x| self.set.to_global(q, openck_esp::FormId(x)));
            let fits = races.and_then(|l| self.shown_fields(l)).is_none_or(|(q, l)| {
                l.iter().filter(|f| &f.sig.0 == b"LNAM").filter_map(|f| u32_at(&f.data, 0)).any(|x| self.set.to_global(q, openck_esp::FormId(x)) == race)
            });
            if fits {
                let kind = find(&f, b"PNAM").and_then(|d| u32_at(&d.data, 0)).unwrap_or(0);
                out.fitting.push((g, kind, self.editor_id(g)));
            }
        }
        out.fitting.sort_by_cached_key(|x| x.2.to_lowercase());
        out
    }

    /// A text of a form that is not one of the string tables.
    pub fn name_field(&self, g: GlobalId, sig: &[u8; 4]) -> Option<String> {
        self.shown_fields(g).and_then(|(_, f)| Some(self.encoding.decode(&find(&f, sig)?.data)))
    }

    /// The type of a head part and its editor ID.
    pub fn head_part(&self, g: GlobalId) -> (u32, String) {
        let kind = self.shown_fields(g).and_then(|(_, f)| u32_at(&find(&f, b"PNAM")?.data, 0)).unwrap_or(0);
        (kind, self.editor_id(g))
    }

    pub fn color_of(&self, g: GlobalId) -> [u8; 3] {
        self.shown_fields(g).and_then(|(_, f)| find(&f, b"CNAM")?.data.get(..3)?.try_into().ok()).unwrap_or([0; 3])
    }

    /// Game settings of the statistics.
    pub fn stat_settings(&self) -> Settings {
        Settings::from_set(&self.set).unwrap_or_default()
    }

    /// Health, magicka and stamina a race begins with.
    pub fn race_stats(&self, race: GlobalId) -> Option<[f32; 3]> {
        let (_, f) = self.shown_fields(race)?;
        let d = &find(&f, b"DATA")?.data;
        let at = |i| u32_at(d, i).map(f32::from_bits);
        Some([at(36)?, at(40)?, at(44)?])
    }

    /// What the CK writes into DNAM of an actor with Auto calc stats; `None` without the flag, the race or the class.
    pub fn actor_stats(&self, form: &Form, settings: &Settings) -> Option<Stats> {
        let a = form.bytes(b"ACBS").filter(|a| a.len() >= 24)?;
        let u16_at = |i: usize| u16::from_le_bytes([a[i], a[i + 1]]);
        let flags = u32_at(&a, 0)?;
        if flags & AUTO_CALC == 0 {
            return None;
        }
        let race = form.link(b"RNAM")?;
        let mut out = Input {
            level: npc::level(&a, npc::player_level(&self.set))?,
            offset: [20, 4, 6].map(|i| i32::from(u16_at(i) as i16)),
            start: self.race_stats(race)?,
            ..Input::default()
        };
        let (_, r) = self.shown_fields(race)?;
        let rd = &find(&r, b"DATA")?.data;
        for k in 0..7 {
            let (skill, bonus) = (rd[k * 2] as i8, rd[k * 2 + 1] as i8);
            if let Some(b) = usize::try_from(i32::from(skill) - 6).ok().and_then(|i| out.skill_bonus.get_mut(i)) {
                *b += i32::from(bonus);
            }
        }
        let (_, c) = self.shown_fields(form.link(b"CNAM")?)?;
        let cd = &find(&c, b"DATA")?.data;
        out.skill_weights.copy_from_slice(cd.get(6..24)?);
        out.attribute_weights.copy_from_slice(cd.get(32..35)?);
        Some(compute(&out, settings))
    }

    /// Whether the templates of an actor end in a leveled list, whatever parts they give.
    pub fn from_leveled(&self, first: GlobalId) -> bool {
        let (mut g, mut seen) = (first, Vec::new());
        while !seen.contains(&g) {
            match self.sig_of(g).map(|x| x.0).as_ref() {
                Some(b"LVLN") => return true,
                Some(b"NPC_") => {}
                _ => return false,
            }
            seen.push(g);
            let Some((p, f)) = self.shown_fields(g) else { return false };
            let Some(x) = find(&f, b"TPLT").and_then(|t| u32_at(&t.data, 0)).filter(|x| *x != 0) else { return false };
            g = self.set.to_global(p, openck_esp::FormId(x));
        }
        false
    }

    /// Whether a package may stand in the list of an actor: not a template, and not one of a quest.
    pub fn is_plain_package(&self, g: GlobalId) -> bool {
        const TEMPLATE: u8 = 19;
        self.sig_of(g) == Some(Sig(*b"PACK"))
            && self.shown_fields(g).is_some_and(|(_, f)| {
                let kind = find(&f, b"PKDT").and_then(|d| d.data.get(4).copied());
                let quest = find(&f, b"QNAM").and_then(|q| u32_at(&q.data, 0)).unwrap_or(0);
                kind != Some(TEMPLATE) && quest == 0
            })
    }

    /// A new relationship of an actor: the actor is the parent, the child is still to be chosen.
    pub fn new_relation(&mut self, npc: GlobalId) -> crate::Result<GlobalId> {
        let sig = Sig(*b"RELA");
        let taken: std::collections::HashSet<String> = self.forms_of(sig).into_iter().map(|g| self.editor_id(g).to_lowercase()).collect();
        let name = (1..).map(|i| format!("NewRelationship{i:02}")).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or_default();
        let g = self.create(sig, &name)?;
        let mut form = self.open_form(g)?;
        let mut b = form.bytes(b"DATA").unwrap_or_default();
        b.resize(b.len().max(16), 0);
        b[..4].copy_from_slice(&npc.0.to_le_bytes());
        form.set_bytes(b"DATA", Some(&b))?;
        self.apply(&form)?;
        Ok(g)
    }

    /// Whose data part `part` (a Template Flag) of an actor with the template `first` is: the first in the chain that has
    /// it itself. `None` for a list of levels: which actor it will be is known only in the game.
    pub fn template_actor(&self, first: GlobalId, part: u32) -> Option<GlobalId> {
        let (mut g, mut seen) = (first, Vec::new());
        loop {
            if self.sig_of(g)? != Sig(*b"NPC_") || seen.contains(&g) {
                return None;
            }
            seen.push(g);
            let (p, f) = self.shown_fields(g)?;
            let flags = find(&f, b"ACBS").and_then(|a| a.data.get(18..20)).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            let next = find(&f, b"TPLT").and_then(|t| u32_at(&t.data, 0)).filter(|x| *x != 0 && flags >> part & 1 == 1);
            let Some(x) = next else { return Some(g) };
            g = self.set.to_global(p, openck_esp::FormId(x));
        }
    }

    /// Relationships where the actor is the parent or the child.
    pub fn relations(&mut self, npc: GlobalId) -> Vec<Relation> {
        let mut out = Vec::new();
        for form in self.forms_of(Sig(*b"RELA")) {
            let Some((p, f)) = self.shown_fields(form) else { continue };
            let Some(d) = find(&f, b"DATA") else { continue };
            let link = |i| u32_at(&d.data, i).filter(|&x| x != 0).map(|x| self.set.to_global(p, openck_esp::FormId(x)));
            let (parent, child) = (link(0), link(4));
            // One just made has no other actor yet.
            let other = if parent == Some(npc) { child } else if child == Some(npc) { parent } else { continue };
            out.push(Relation {
                form,
                other: other.map(|g| self.editor_id(g)).unwrap_or_default(),
                rank: d.data.get(8).and_then(|&r| RANKS.get(usize::from(r))).copied().unwrap_or(""),
                kind: link(12).map(|g| self.editor_id(g)).unwrap_or_default(),
            });
        }
        out
    }

    /// The type, the chance and the sound of every sound of an actor.
    pub fn actor_sounds(&self, npc: GlobalId) -> Vec<(u32, u8, GlobalId)> {
        let Some((p, f)) = self.shown_fields(npc) else { return Vec::new() };
        let (mut out, mut kind, mut sound) = (Vec::new(), 0, GlobalId(0));
        for f in &f {
            match &f.sig.0 {
                b"CSDT" => kind = u32_at(&f.data, 0).unwrap_or(0),
                b"CSDI" => sound = self.set.to_global(p, openck_esp::FormId(u32_at(&f.data, 0).unwrap_or(0))),
                b"CSDC" => out.push((kind, f.data.first().copied().unwrap_or(0), sound)),
                _ => {}
            }
        }
        out
    }
}
