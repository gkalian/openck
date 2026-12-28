//! Stats of NPCs with the Auto-calc stats flag (`ACBS` 0x10): what the CK writes to `DNAM`.
//!
//! ```text
//! skill   = 15 + race bonus + share of 8 × (level − 1) by the class skill weights, at most 100
//! health  = race + ACBS offset + share of 10 × (level − 1) by the attribute weights + 5 × (level − 1)
//! magicka, stamina — the same, without the last term
//! ```
//! Shares follow the CK rule ([`ck_distribute`], from the code, ADR-0014): skills capped at 100, attributes uncapped.
//! With
//! PC Level Mult the level comes from the player's ([`level`]). The numbers 15, 8, 10, 5 are the GMSTs `iAVDSkillStart`,
//! `iAVDSkillsLevelUp`, `iAVDhmsLevelUp`, `fNPCHealthLevelBonus`; the last three are taken from the set.

use openck_esp::{FormId, Record, Sig};
use openck_plugins::PluginSet;

use crate::{Error, Result, f32_at, u16_at, u32_at, visible};

const ACBS: Sig = Sig(*b"ACBS");
const DNAM: Sig = Sig(*b"DNAM");
const DATA: Sig = Sig(*b"DATA");
const AUTO_CALC: u32 = 0x10;
const PC_LEVEL_MULT: u32 = 0x80;
/// Index of the first skill (OneHanded) in the actor value list.
const FIRST_SKILL: i8 = 6;

/// Game settings the computation depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub skill_start: i32,
    pub skills_per_level: i32,
    pub attributes_per_level: i32,
    pub health_per_level: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            skill_start: 15,
            skills_per_level: 8,
            attributes_per_level: 10,
            health_per_level: 5.0,
        }
    }
}

impl Settings {
    /// GMST values of the set (the last plugin wins).
    pub fn from_set(set: &PluginSet) -> Result<Settings> {
        let mut s = Settings::default();
        for l in &set.plugins {
            let Some(g) = l.plugin.top_group(Sig(*b"GMST")) else {
                continue;
            };
            for e in &g.entries {
                let openck_esp::Entry::Record(r) = e else { continue };
                let fields = r.fields()?;
                let get = |sig: &[u8; 4]| fields.iter().find(|f| f.sig.0 == *sig).map(|f| &f.data);
                let (Some(name), Some(v)) = (get(b"EDID"), get(b"DATA").and_then(|d| u32_at(d, 0)))
                else {
                    continue;
                };
                match name.to_ascii_lowercase().as_slice() {
                    b"iavdskillstart\0" => s.skill_start = v as i32,
                    b"iavdskillslevelup\0" => s.skills_per_level = v as i32,
                    b"iavdhmslevelup\0" => s.attributes_per_level = v as i32,
                    b"fnpchealthlevelbonus\0" => s.health_per_level = f32::from_bits(v),
                    _ => {}
                }
            }
        }
        Ok(s)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub skills: [u8; 18],
    pub health: u16,
    pub magicka: u16,
    pub stamina: u16,
}

/// Distributing points by weight, as the CK does (from the code, ADR-0014): a list sorted by weight descending (on ties
/// the later one first); each gets ⌊points / weight sum⌋ × weight; anything over the cap is split evenly: the part is
/// counted for all who have not reached the cap, only those with a weight take it, and again while there is a point for
/// each; the remainder goes one point at a time down the list, and the receiver's weight drops by 1. `have` is what is
/// already there, `cap` is the cap. A skill is a byte in the CK: with a cap under 256 the sum wraps.
pub fn ck_distribute(points: i32, weights: &[u8], have: &[i32], cap: i32) -> Vec<i32> {
    let n = weights.len();
    let mut out = have.to_vec();
    let total: i64 = weights.iter().map(|w| i64::from(*w)).sum();
    if points <= 0 || total <= 0 {
        return out;
    }
    let mut list: Vec<usize> = Vec::new();
    for k in 0..n {
        let at = list.iter().position(|&i| weights[i] <= weights[k]).unwrap_or(list.len());
        list.insert(at, k);
    }
    let mut w: Vec<i64> = weights.iter().map(|x| i64::from(*x)).collect();
    // Add, return what did not fit; the second value says whether the cap is reached.
    let add = |out: &mut Vec<i32>, k: usize, x: i64| -> (i64, bool) {
        if x <= 0 {
            return (0, false);
        }
        let mut sum = i64::from(out[k]) + x;
        if cap < 256 {
            sum &= 0xFF;
        }
        out[k] = sum.min(i64::from(cap)) as i32;
        ((sum - i64::from(cap)).max(0), sum >= i64::from(cap))
    };
    let q = (f64::from(points) / total as f64).floor() as i64;
    let mut rest = i64::from(points) - q * total;
    let (mut over, mut capped) = (0i64, 0usize);
    for &k in &list {
        let (left, hit) = add(&mut out, k, q * w[k]);
        over += left;
        capped += usize::from(hit);
    }
    let mut changed = true;
    while capped > 0 && over > 0 && capped != n && changed {
        let per = over / (n - capped) as i64;
        changed = false;
        if per == 0 {
            break;
        }
        for &k in &list {
            if w[k] > 0 && out[k] < cap {
                let (left, hit) = add(&mut out, k, per);
                over -= per - left;
                capped += usize::from(hit);
                changed = true;
            }
        }
    }
    if over > 0 {
        rest += over;
    }
    let mut done = false;
    while rest > 0 && !done {
        done = true;
        for &k in &list {
            if rest == 0 {
                break;
            }
            if w[k] > 0 {
                let (left, _) = add(&mut out, k, 1);
                rest += left;
                w[k] -= 1;
                rest -= 1;
                done = false;
            }
        }
    }
    out
}

/// The level the CK counts with (from the code): with PC Level Mult it is the level of the player's record times the
/// multiplier, a part of a level dropped, not below calc min and not above calc max (0 is no limit). `acbs` is `ACBS`.
pub fn level(acbs: &[u8], player: u16) -> Option<u16> {
    let own = u16_at(acbs, 8)?;
    if u32_at(acbs, 0)? & PC_LEVEL_MULT == 0 {
        return Some(own);
    }
    let (least, most) = (u16_at(acbs, 10)?, u16_at(acbs, 12)?);
    let at = (f32::from(own) / 1000.0 * f32::from(player)) as u16;
    Some(if at < least { least } else if most != 0 { at.min(most) } else { at })
}

/// The level in the player's record.
pub fn player_level(set: &PluginSet) -> u16 {
    let found = visible(set, 0, 7).and_then(|(_, r)| r.fields().ok()?.iter().find(|f| f.sig == ACBS).and_then(|f| u16_at(&f.data, 8)));
    found.unwrap_or(1)
}

/// What the computation needs besides the settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    pub level: u16,
    /// Race skill bonuses.
    pub skill_bonus: [i32; 18],
    pub skill_weights: [u8; 18],
    /// Health, magicka, stamina: race base values, ACBS offsets, class weights.
    pub start: [f32; 3],
    pub offset: [i32; 3],
    pub attribute_weights: [u8; 3],
}

pub fn compute(i: &Input, s: &Settings) -> Stats {
    // Level 0 is one level-up back: no points to share, but less health.
    let ups = i32::from(i.level) - 1;
    let have = i.skill_bonus.map(|b| s.skill_start + b);
    let skills = ck_distribute(s.skills_per_level.saturating_mul(ups), &i.skill_weights, &have, 100);
    let mut out = Stats::default();
    for (skill, v) in out.skills.iter_mut().zip(skills) {
        *skill = v.clamp(0, 255) as u8;
    }
    let share = ck_distribute(s.attributes_per_level.saturating_mul(ups), &i.attribute_weights, &[0; 3], i32::MAX);
    // The CK writes a negative value as a wrapping u16; the same is done here to match it.
    let at = |k: usize, extra: i32| (i.start[k] as i32 + i.offset[k] + share[k] + extra) as u16;
    out.health = at(0, (s.health_per_level * ups as f32) as i32);
    out.magicka = at(1, 0);
    out.stamina = at(2, 0);
    out
}

fn field<'a>(fields: &'a [openck_esp::Field], rec: &Record, sig: Sig) -> Result<&'a [u8]> {
    fields
        .iter()
        .find(|f| f.sig == sig)
        .map(|f| &f.data[..])
        .ok_or(Error::Missing(rec.form_id(), sig))
}

/// Data for computing an NPC of plugin `p`. `None` means the NPC has no Auto-calc stats.
pub fn input(set: &PluginSet, p: usize, rec: &Record) -> Result<Option<Input>> {
    if rec.sig().0 != *b"NPC_" {
        return Err(Error::WrongType(rec.sig()));
    }
    let id = rec.form_id();
    let fields = rec.fields()?;
    let a = field(&fields, rec, ACBS)?;
    let short = || Error::Short(id, ACBS);
    if a.len() < 24 {
        return Err(short());
    }
    let flags = u32_at(a, 0).ok_or_else(short)?;
    if flags & AUTO_CALC == 0 {
        return Ok(None);
    }
    let i16_at = |at| u16_at(a, at).map_or(0, |v| i32::from(v as i16));
    let mut out = Input {
        level: level(a, player_level(set)).ok_or_else(short)?,
        offset: [i16_at(20), i16_at(4), i16_at(6)],
        ..Input::default()
    };
    let linked = |sig: &[u8; 4]| -> Result<&Record> {
        let sig = Sig(*sig);
        let x = u32_at(field(&fields, rec, sig)?, 0).ok_or(Error::Short(id, sig))?;
        Ok(visible(set, p, x).ok_or(Error::NoForm(id, FormId(x), sig))?.1)
    };
    let race = linked(b"RNAM")?;
    let rf = race.fields()?;
    let rd = field(&rf, race, DATA)?;
    if rd.len() < 48 {
        return Err(Error::Short(race.form_id(), DATA));
    }
    for k in 0..7 {
        let (skill, bonus) = (rd[k * 2] as i8, rd[k * 2 + 1] as i8);
        if let Some(b) = usize::try_from(i32::from(skill) - i32::from(FIRST_SKILL))
            .ok()
            .and_then(|i| out.skill_bonus.get_mut(i))
        {
            *b += i32::from(bonus);
        }
    }
    for k in 0..3 {
        out.start[k] = f32_at(rd, 36 + k * 4).unwrap_or(0.0);
    }
    let class = linked(b"CNAM")?;
    let cf = class.fields()?;
    let cd = field(&cf, class, DATA)?;
    if cd.len() < 35 {
        return Err(Error::Short(class.form_id(), DATA));
    }
    out.skill_weights.copy_from_slice(&cd[6..24]);
    out.attribute_weights.copy_from_slice(&cd[32..35]);
    Ok(Some(out))
}

/// Stats from `DNAM` (skills without offsets, health, magicka, stamina).
pub fn stored(rec: &Record) -> Result<Stats> {
    let fields = rec.fields()?;
    let d = field(&fields, rec, DNAM)?;
    if d.len() < 42 {
        return Err(Error::Short(rec.form_id(), DNAM));
    }
    let at = |i| u16_at(d, i).unwrap_or(0);
    Ok(Stats {
        skills: d[..18].try_into().unwrap(),
        health: at(36),
        magicka: at(38),
        stamina: at(40),
    })
}

/// Write the stats to `DNAM`. `true` means the record changed.
pub fn set_stats(rec: &mut Record, s: &Stats) -> Result<bool> {
    if stored(rec)? == *s {
        return Ok(false);
    }
    let mut fields = rec.fields()?;
    if let Some(f) = fields.iter_mut().find(|f| f.sig == DNAM) {
        let mut d = f.data.to_vec();
        d[..18].copy_from_slice(&s.skills);
        for (i, v) in [s.health, s.magicka, s.stamina].into_iter().enumerate() {
            d[36 + i * 2..38 + i * 2].copy_from_slice(&v.to_le_bytes());
        }
        f.data = d.into();
    }
    rec.set_fields(fields);
    Ok(true)
}
