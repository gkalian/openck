//! A perk: the perk's own conditions and the `PRKE … PRKF` effects: a quest, an ability or an entry point with
//! condition tabs.

use openck_conditions::{Condition, encode_list, lists};
use openck_esp::{Field, FormId};

use crate::{Error, Result, field, u32_at};

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// A quest stage.
    Quest { quest: FormId, stage: u8, rest: Vec<u8> },
    Ability(FormId),
    Entry(Entry),
    /// Unknown type: DATA as is.
    Other(Vec<u8>),
}

/// An entry point.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Point number: [`point_name`].
    pub point: u8,
    /// What to do with the value: [`function_name`].
    pub function: u8,
    /// How many condition tabs the point has.
    pub tabs: u8,
}

/// Function data (`EPFD` by the `EPFT` kind).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Float(f32),
    /// Two numbers: for functions 5 and 12–14 the first is an actor value number (as f32), otherwise bounds.
    Pair(f32, f32),
    Leveled(FormId),
    Spell(FormId),
    /// A string or lstring: bytes.
    Text(Vec<u8>),
    Raw(u8, Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PerkEffect {
    pub kind: u8,
    pub rank: u8,
    pub priority: u8,
    /// PRKE bytes after the first three (not in the data).
    pub head: Vec<u8>,
    pub effect: Effect,
    /// Condition tabs (`PRKC` is the tab number).
    pub tabs: Vec<(i8, Vec<Condition>)>,
    /// `EPFT … PRKF` except PRKF, in file order.
    pub function: Vec<Field>,
    /// PRKF at the end (the CK always has it).
    pub closed: bool,
}

/// A PERK record: subrecords before the effects, the effects, subrecords after.
#[derive(Clone, Debug, PartialEq)]
pub struct Perk {
    pub head: Vec<Field>,
    pub effects: Vec<PerkEffect>,
    pub tail: Vec<Field>,
}

fn enum_name(point: bool, v: u8) -> Option<&'static str> {
    let def = openck_defs::record(*b"PERK")?;
    find_enum(def.members, if point { "Entry Point" } else { "Function" }, v)
}

fn find_enum(members: &'static [openck_defs::MemberDef], name: &str, v: u8) -> Option<&'static str> {
    use openck_defs::{IntFormat, MemberDef, ValueDef};
    fn value(d: &'static ValueDef, name: &str, v: u8) -> Option<&'static str> {
        match d {
            ValueDef::Int(i) if i.name == name => match i.format {
                IntFormat::Enum(e) => e.names.iter().find(|x| x.0 == i64::from(v)).map(|x| x.1),
                _ => None,
            },
            ValueDef::Struct(s) => s.fields.iter().find_map(|f| value(f, name, v)),
            ValueDef::Union(u) => u.variants.iter().find_map(|f| value(f, name, v)),
            _ => None,
        }
    }
    members.iter().find_map(|m| match m {
        MemberDef::Sub(s) if s.sig == *b"DATA" => value(&s.value, name, v),
        MemberDef::Sub(_) => None,
        MemberDef::Struct(g) => find_enum(g.members, name, v),
        MemberDef::Array(a) => find_enum(std::slice::from_ref(a.element), name, v),
        _ => None,
    })
}

/// Entry point name (`Calculate Weapon Damage`).
pub fn point_name(v: u8) -> Option<&'static str> {
    enum_name(true, v)
}

/// Function name (`Multiply Value`).
pub fn function_name(v: u8) -> Option<&'static str> {
    enum_name(false, v)
}

/// Data kind (`EPFT`) of a function, per the CK table (2026-12-04), same as xEdit; 4–8, 12, 13 did not occur in the
/// set.
pub fn value_kind(function: u8) -> Option<u8> {
    Some(match function {
        1..=3 => 1,
        4 | 5 | 12 | 13 | 14 => 2,
        6 | 7 => 0,
        8 => 3,
        9 => 4,
        10 => 5,
        11 => 6,
        15 => 7,
        _ => return None,
    })
}

impl PerkEffect {
    fn read(f: &[Field]) -> Result<PerkEffect> {
        let d = &f[0].data;
        if d.len() < 3 {
            return Err(Error::Size(f[0].sig, d.len()));
        }
        let mut e = PerkEffect {
            kind: d[0],
            rank: d[1],
            priority: d[2],
            head: d[3..].to_vec(),
            effect: Effect::Other(Vec::new()),
            tabs: Vec::new(),
            function: Vec::new(),
            closed: f.last().is_some_and(|x| x.sig.0 == *b"PRKF"),
        };
        let body = &f[1..f.len() - usize::from(e.closed)];
        let Some((data, rest)) = body.split_first().filter(|(x, _)| x.sig.0 == *b"DATA") else {
            return Err(Error::Order(f[0].sig));
        };
        let d = &data.data;
        e.effect = match (e.kind, d.len()) {
            (0, 5..) => Effect::Quest {
                quest: FormId(u32_at(d, 0).unwrap_or(0)),
                stage: d[4],
                rest: d[5..].to_vec(),
            },
            (1, 4) => Effect::Ability(FormId(u32_at(d, 0).unwrap_or(0))),
            (2, 3) => Effect::Entry(Entry { point: d[0], function: d[1], tabs: d[2] }),
            _ => Effect::Other(d.to_vec()),
        };
        let end = rest.iter().position(|x| x.sig.0 == *b"EPFT").unwrap_or(rest.len());
        let ls = lists(&rest[..end])?;
        let mut i = 0;
        while i < end {
            let x = &rest[i];
            if x.sig.0 != *b"PRKC" || x.data.len() != 1 {
                return Err(Error::Order(x.sig));
            }
            let l = ls.iter().find(|l| l.fields.start == i + 1);
            e.tabs.push((x.data[0] as i8, l.map(|l| l.conditions.clone()).unwrap_or_default()));
            i = l.map_or(i + 1, |l| l.fields.end);
        }
        e.function = rest[end..].to_vec();
        Ok(e)
    }

    fn write(&self, out: &mut Vec<Field>) {
        out.push(field(b"PRKE", [&[self.kind, self.rank, self.priority][..], &self.head].concat()));
        out.push(field(b"DATA", match &self.effect {
            Effect::Quest { quest, stage, rest } => [&quest.0.to_le_bytes()[..], &[*stage], rest].concat(),
            Effect::Ability(f) => f.0.to_le_bytes().to_vec(),
            Effect::Entry(e) => vec![e.point, e.function, e.tabs],
            Effect::Other(b) => b.clone(),
        }));
        for (n, c) in &self.tabs {
            out.push(field(b"PRKC", [*n as u8]));
            out.extend(encode_list(c));
        }
        out.extend(self.function.iter().cloned());
        if self.closed {
            out.push(field(b"PRKF", []));
        }
    }

    fn part(&self, sig: &[u8; 4]) -> Option<&Field> {
        self.function.iter().find(|f| f.sig.0 == *sig)
    }

    /// The value of an entry point function.
    pub fn value(&self) -> Value {
        let Some(k) = self.part(b"EPFT").and_then(|f| f.data.first().copied()) else { return Value::None };
        let d = self.part(b"EPFD").map_or(&[][..], |f| &f.data[..]);
        let f = |at| u32_at(d, at).map(f32::from_bits);
        match (k, d.len()) {
            (0, 0) => Value::None,
            (1, 4) => Value::Float(f(0).unwrap()),
            (2, 8) => Value::Pair(f(0).unwrap(), f(4).unwrap()),
            (3, 4) => Value::Leveled(FormId(u32_at(d, 0).unwrap())),
            (5, 4) => Value::Spell(FormId(u32_at(d, 0).unwrap())),
            (6 | 7, _) => Value::Text(d.to_vec()),
            _ => Value::Raw(k, d.to_vec()),
        }
    }

    /// Set a value: `EPFT` and `EPFD` change together, the rest (`EPF2`, `EPF3`) stays.
    pub fn set_value(&mut self, v: &Value) {
        let two = |a: f32, b: f32| [a.to_le_bytes(), b.to_le_bytes()].concat();
        let (k, d) = match v {
            Value::None => (0, None),
            Value::Float(x) => (1, Some(x.to_le_bytes().to_vec())),
            Value::Pair(a, b) => (2, Some(two(*a, *b))),
            Value::Leveled(f) => (3, Some(f.0.to_le_bytes().to_vec())),
            Value::Spell(f) => (5, Some(f.0.to_le_bytes().to_vec())),
            // A string stays a string, an lstring stays an lstring: the kind is kept if it was textual.
            Value::Text(b) => {
                let old = self.part(b"EPFT").and_then(|f| f.data.first().copied()).filter(|k| *k == 7);
                (old.unwrap_or(6), Some(b.clone()))
            }
            Value::Raw(k, b) => (*k, Some(b.clone())),
        };
        match self.function.iter_mut().find(|f| f.sig.0 == *b"EPFT") {
            Some(f) => *f = field(b"EPFT", [k]),
            None => self.function.insert(0, field(b"EPFT", [k])),
        }
        let at = self.function.iter().position(|f| f.sig.0 == *b"EPFD");
        match (at, d) {
            (Some(i), Some(d)) => self.function[i] = field(b"EPFD", d),
            (Some(i), None) => drop(self.function.remove(i)),
            (None, Some(d)) => self.function.push(field(b"EPFD", d)),
            (None, None) => {}
        }
    }
}

/// A finding for an effect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No entry point with this number.
    Point(u8),
    Function(u8),
    /// The data kind does not fit the function: written, needed.
    Kind { function: u8, have: u8, want: u8 },
    /// The point has no condition tab with this number.
    Tab { tab: i8, tabs: u8 },
    /// The same tab twice.
    Twice(i8),
    /// An entry point without EPFT.
    NoFunction,
}

impl Perk {
    pub fn read(fields: &[Field]) -> Result<Perk> {
        let first = fields.iter().position(|f| f.sig.0 == *b"PRKE").unwrap_or(fields.len());
        let mut p = Perk {
            head: fields[..first].to_vec(),
            effects: Vec::new(),
            tail: Vec::new(),
        };
        let mut i = first;
        while i < fields.len() && fields[i].sig.0 == *b"PRKE" {
            let end = fields[i + 1..]
                .iter()
                .position(|f| matches!(&f.sig.0, b"PRKF" | b"PRKE"))
                .map_or(fields.len(), |k| i + 1 + k + usize::from(fields[i + 1 + k].sig.0 == *b"PRKF"));
            p.effects.push(PerkEffect::read(&fields[i..end])?);
            i = end;
        }
        p.tail = fields[i..].to_vec();
        Ok(p)
    }

    pub fn encode(&self) -> Vec<Field> {
        let mut out = self.head.clone();
        self.effects.iter().for_each(|e| e.write(&mut out));
        out.extend(self.tail.iter().cloned());
        out
    }

    /// A new entry point with one number: the most common effect.
    pub fn add_entry(&mut self, point: u8, function: u8, tabs: u8, v: &Value) -> &mut PerkEffect {
        let mut e = PerkEffect {
            kind: 2,
            rank: 0,
            priority: 0,
            head: Vec::new(),
            effect: Effect::Entry(Entry { point, function, tabs }),
            tabs: Vec::new(),
            function: Vec::new(),
            closed: true,
        };
        e.set_value(v);
        // Add Activate Choice (kind 4): the CK always writes EPF3 (script flags and fragment number), EPF2 only with a
        // label,
        // EPFD only with a spell; order EPFT, EPF2, EPF3, EPFD (sample 2026-12-04, AugmentedFlames).
        if value_kind(function) == Some(4) {
            e.function.retain(|f| f.sig.0 != *b"EPFD" || !f.data.is_empty());
            e.function.insert(1, field(b"EPF3", [0u8; 4]));
        }
        self.effects.push(e);
        let n = self.effects.len() - 1;
        let at = self.sort_effects(n);
        &mut self.effects[at]
    }

    /// The places of the effects in the CK order: rank ascending, within it priority descending, then the kind (Quest,
    /// Ability, Entry Point). From the CK code; all 109 perks with several effects in the masters of the game agree.
    pub fn order(&self) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..self.effects.len()).collect();
        idx.sort_by_key(|&k| (self.effects[k].rank, std::cmp::Reverse(self.effects[k].priority), self.effects[k].kind));
        idx
    }

    /// Put the effects in the CK order ([`Perk::order`]). With equal
    /// keys the CK order changes from save to save (samples 2026-12-05); ours stays as it was (the sort is stable).
    /// Returns
    /// the new place of effect `i`.
    pub fn sort_effects(&mut self, i: usize) -> usize {
        let idx = self.order();
        let at = idx.iter().position(|&k| k == i).unwrap_or(i);
        let mut old = std::mem::take(&mut self.effects).into_iter().map(Some).collect::<Vec<_>>();
        self.effects = idx.into_iter().map(|k| old[k].take().unwrap()).collect();
        at
    }

    /// Findings: effect number and what is wrong.
    pub fn check(&self) -> Vec<(usize, Problem)> {
        let mut out = Vec::new();
        for (i, e) in self.effects.iter().enumerate() {
            let Effect::Entry(x) = &e.effect else { continue };
            if point_name(x.point).is_none() {
                out.push((i, Problem::Point(x.point)));
            }
            let kind = e.part(b"EPFT").and_then(|f| f.data.first().copied());
            match (value_kind(x.function), kind) {
                (None, _) => out.push((i, Problem::Function(x.function))),
                (Some(_), None) => out.push((i, Problem::NoFunction)),
                (Some(want), Some(have)) if want != have => {
                    out.push((i, Problem::Kind { function: x.function, have, want }));
                }
                _ => {}
            }
            for (k, (t, _)) in e.tabs.iter().enumerate() {
                if *t < 0 || *t as u8 >= x.tabs {
                    out.push((i, Problem::Tab { tab: *t, tabs: x.tabs }));
                }
                if e.tabs[..k].iter().any(|y| y.0 == *t) {
                    out.push((i, Problem::Twice(*t)));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_new_entry() {
        assert_eq!(point_name(0), Some("Calculate Weapon Damage"));
        assert!(point_name(200).is_none());
        let mut p = Perk { head: vec![field(b"EDID", *b"P\0")], effects: vec![], tail: vec![] };
        p.add_entry(0, 3, 3, &Value::Float(1.5));
        let back = Perk::read(&p.encode()).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.effects[0].value(), Value::Float(1.5));
        assert!(back.check().is_empty());
        let e = &mut p.effects[0];
        e.tabs.push((3, vec![]));
        e.set_value(&Value::Spell(FormId(5)));
        assert_eq!(p.check(), [(0, Problem::Kind { function: 3, have: 5, want: 1 }), (0, Problem::Tab { tab: 3, tabs: 3 })]);
        p.effects[0].set_value(&Value::None);
        assert!(p.encode().iter().all(|f| f.sig.0 != *b"EPFD"));
    }

    /// As the CK does (sample 2026-12-04): a new Activate → Add Activate Choice without a spell or label.
    #[test]
    fn new_activate_choice() {
        let mut p = Perk { head: vec![], effects: vec![], tail: vec![] };
        p.add_entry(14, 9, 2, &Value::Raw(4, vec![]));
        let want = [
            field(b"PRKE", [2, 0, 0]),
            field(b"DATA", [14, 9, 2]),
            field(b"EPFT", [4]),
            field(b"EPF3", [0; 4]),
            field(b"PRKF", []),
        ];
        assert_eq!(p.encode(), want);
        assert!(p.check().is_empty());
        // Then (sample 2026-12-05) at the end: Apply Sneaking Spell → Select Spell with a spell.
        p.add_entry(69, 10, 1, &Value::Spell(FormId(0x057B48)));
        let tail = [
            field(b"PRKE", [2, 0, 0]),
            field(b"DATA", [69, 10, 1]),
            field(b"EPFT", [5]),
            field(b"EPFD", 0x057B48u32.to_le_bytes()),
            field(b"PRKF", []),
        ];
        assert_eq!(p.encode()[5..], tail);
        // A new one (rank 0, priority 0) goes before a rank 1 effect and after an effect with priority 50.
        let mut q = Perk { head: vec![], effects: vec![], tail: vec![] };
        q.add_entry(0, 3, 3, &Value::Float(1.0)).rank = 1;
        q.add_entry(0, 3, 3, &Value::Float(2.0)).priority = 50;
        q.sort_effects(1);
        q.add_entry(0, 3, 3, &Value::Float(3.0));
        let keys: Vec<_> = q.effects.iter().map(|e| (e.rank, e.priority, e.value())).collect();
        assert_eq!(keys, [(0, 50, Value::Float(2.0)), (0, 0, Value::Float(3.0)), (1, 0, Value::Float(1.0))]);
        // With the same rank and priority the kind decides.
        for (e, kind) in q.effects.iter_mut().zip([2, 1, 0]) {
            (e.rank, e.priority, e.kind) = (0, 0, kind);
        }
        assert_eq!(q.order(), [2, 1, 0]);
    }
}
