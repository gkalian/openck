//! Conditions (`CTDA` subrecords with optional `CIS1`/`CIS2`).
//!
//! - [`Condition`] — one condition. Keeps all CTDA bytes, including unused ones, so
//!   [`Condition::encode`] returns exactly what was in the file.
//! - [`Condition::to_text`] / [`Condition::parse`] — a string in the style of the CK condition list:
//!   `Target.GetActorValue(Health) < 0.5 OR`, `GetStageDone(MQ101, 10) == 1 AND`.
//! - [`groups`] and [`expression`] — how the CK combines AND and OR (OR is evaluated before AND).
//! - [`check`] — checks of the function, form types in parameters and string parameters.
//! - [`lists`] — condition lists in the subrecords of a record.
//!
//! CTDA layout: docs/formats/subrecords.md#условия-ctda. The function table and parameter types come
//! from the xEdit schema (`openck-defs`), the text format is in docs/formats/conditions.md.

mod check;
mod list;
mod logic;
mod names;
mod params;
mod text;

#[cfg(test)]
mod tests;

pub use check::{Problem, Slot, check};
pub use list::{ConditionList, encode_list, lists};
pub use logic::{expression, groups};
pub use names::{aliases, EditorIds, Names, NoNames, PLAYER_REF, SetNames};
use openck_lang::tr;
pub use params::{ParamKind, enum_name_raw, event_data, reference_types, run_on_name, vats_param};

use openck_defs::{CONDITION_PARAM_TYPES, ConditionFunction, condition_function};
use openck_esp::{Field, Sig};

pub const CTDA: Sig = Sig(*b"CTDA");
pub const CIS1: Sig = Sig(*b"CIS1");
pub const CIS2: Sig = Sig(*b"CIS2");

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("{}", tr!("CTDA: {_0} bytes, expected 28 or 32", "CTDA: {_0} байт, ждём 28 или 32"))]
    Size(usize),
    #[error("{}", tr!("{_0} without a CTDA before it", "{_0} без CTDA перед ним"))]
    Orphan(Sig),
    #[error("{}", tr!("{_0} for the second time in one condition", "{_0} второй раз у одного условия"))]
    Repeated(Sig),
    #[error("{}", tr!("position {pos}: {msg}", "позиция {pos}: {msg}"))]
    Parse { pos: usize, msg: String },
}

pub type Result<T> = std::result::Result<T, Error>;

/// Comparison operator: the top 3 bits of the first CTDA byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    /// 6 or 7: the CK table has no such operators.
    Invalid(u8),
}

impl Op {
    pub fn from_bits(b: u8) -> Op {
        match b & 7 {
            0 => Op::Eq,
            1 => Op::Ne,
            2 => Op::Gt,
            3 => Op::Ge,
            4 => Op::Lt,
            5 => Op::Le,
            x => Op::Invalid(x),
        }
    }

    pub fn bits(self) -> u8 {
        match self {
            Op::Eq => 0,
            Op::Ne => 1,
            Op::Gt => 2,
            Op::Ge => 3,
            Op::Lt => 4,
            Op::Le => 5,
            Op::Invalid(x) => x & 7,
        }
    }

    /// Operator text; `op6`, `op7` for unknown ones.
    pub fn as_str(self) -> &'static str {
        match self {
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Invalid(6) => "op6",
            Op::Invalid(_) => "op7",
        }
    }
}

/// Flags: the low 5 bits of the first CTDA byte.
pub mod flag {
    /// Combine with the next condition by OR.
    pub const OR: u8 = 0x01;
    /// Reference parameters are quest alias numbers ("Use Aliases").
    pub const ALIASES: u8 = 0x02;
    /// The comparison value is the FormID of a global variable.
    pub const GLOBAL: u8 = 0x04;
    /// Reference parameters are Package Data numbers ("Use Pack Data").
    pub const PACKDATA: u8 = 0x08;
    /// Swap subject and target ("Swap Subject and Target").
    pub const SWAP: u8 = 0x10;
}

/// Who the condition is checked on (the Run On field).
pub mod run_on {
    pub const SUBJECT: u32 = 0;
    pub const TARGET: u32 = 1;
    pub const REFERENCE: u32 = 2;
    pub const COMBAT_TARGET: u32 = 3;
    pub const LINKED_REFERENCE: u32 = 4;
    pub const QUEST_ALIAS: u32 = 5;
    pub const PACKAGE_DATA: u32 = 6;
    pub const EVENT_DATA: u32 = 7;
}

/// Comparison value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Comparison {
    Float(f32),
    /// FormID of a global variable (flag [`flag::GLOBAL`]).
    Global(u32),
}

/// One condition: CTDA and the string parameters CIS1/CIS2.
///
/// Fields are kept as raw numbers: their meaning depends on the function and the flags
/// ([`Condition::param_kind`], [`Condition::comparison`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub op: Op,
    /// The low 5 bits of the first byte, see [`flag`].
    pub flags: u8,
    /// f32 bits or the FormID of a global variable.
    pub value: u32,
    /// Function number in the CK table.
    pub function: u16,
    pub params: [u32; 2],
    pub run_on: u32,
    /// Reference FormID for Run On = Reference; otherwise whatever was in the file.
    pub reference: u32,
    /// Parameter 3 (alias for Quest Alias, event data for Event Data, usually −1).
    /// `None` means a 28-byte CTDA without this field.
    pub param3: Option<i32>,
    /// CIS1 and CIS2 data as on disk (usually with a trailing zero).
    pub strings: [Option<Vec<u8>>; 2],
    /// Unused CTDA bytes 1–3 and 10–11, as on disk.
    pub unused: [u8; 5],
}

impl Default for Condition {
    fn default() -> Self {
        Condition {
            op: Op::Eq,
            flags: 0,
            value: 0,
            function: 0,
            params: [0; 2],
            run_on: run_on::SUBJECT,
            reference: 0,
            param3: Some(-1),
            strings: [None, None],
            unused: [0; 5],
        }
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

impl Condition {
    /// Parse CTDA data (without CIS1/CIS2).
    pub fn decode(ctda: &[u8]) -> Result<Condition> {
        if ctda.len() != 28 && ctda.len() != 32 {
            return Err(Error::Size(ctda.len()));
        }
        Ok(Condition {
            op: Op::from_bits(ctda[0] >> 5),
            flags: ctda[0] & 0x1F,
            value: u32_at(ctda, 4),
            function: u16::from_le_bytes([ctda[8], ctda[9]]),
            params: [u32_at(ctda, 12), u32_at(ctda, 16)],
            run_on: u32_at(ctda, 20),
            reference: u32_at(ctda, 24),
            param3: (ctda.len() == 32).then(|| u32_at(ctda, 28) as i32),
            strings: [None, None],
            unused: [ctda[1], ctda[2], ctda[3], ctda[10], ctda[11]],
        })
    }

    /// CTDA data.
    pub fn ctda_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(32);
        b.push(self.op.bits() << 5 | self.flags & 0x1F);
        b.extend_from_slice(&self.unused[..3]);
        b.extend_from_slice(&self.value.to_le_bytes());
        b.extend_from_slice(&self.function.to_le_bytes());
        b.extend_from_slice(&self.unused[3..]);
        b.extend_from_slice(&self.params[0].to_le_bytes());
        b.extend_from_slice(&self.params[1].to_le_bytes());
        b.extend_from_slice(&self.run_on.to_le_bytes());
        b.extend_from_slice(&self.reference.to_le_bytes());
        if let Some(p) = self.param3 {
            b.extend_from_slice(&p.to_le_bytes());
        }
        b
    }

    /// Condition subrecords: CTDA, then CIS1 and CIS2 if present.
    pub fn encode(&self) -> Vec<Field> {
        let mut v = vec![Field::new(CTDA, self.ctda_bytes())];
        for (sig, s) in [CIS1, CIS2].into_iter().zip(&self.strings) {
            if let Some(s) = s {
                v.push(Field::new(sig, s.clone()));
            }
        }
        v
    }

    pub fn has(&self, f: u8) -> bool {
        self.flags & f != 0
    }

    pub fn set(&mut self, f: u8, on: bool) {
        if on {
            self.flags |= f;
        } else {
            self.flags &= !f;
        }
    }

    pub fn is_or(&self) -> bool {
        self.has(flag::OR)
    }

    pub fn comparison(&self) -> Comparison {
        if self.has(flag::GLOBAL) {
            Comparison::Global(self.value)
        } else {
            Comparison::Float(f32::from_bits(self.value))
        }
    }

    pub fn set_comparison(&mut self, c: Comparison) {
        match c {
            Comparison::Float(x) => {
                self.set(flag::GLOBAL, false);
                self.value = x.to_bits();
            }
            Comparison::Global(id) => {
                self.set(flag::GLOBAL, true);
                self.value = id;
            }
        }
    }

    /// The function from the CK table, or `None` if the number is unknown.
    pub fn function_def(&self) -> Option<&'static ConditionFunction> {
        condition_function(self.function as u32)
    }

    /// Function name; `Fn1234` for an unknown number.
    pub fn function_name(&self) -> String {
        match self.function_def() {
            Some(f) => f.name.to_string(),
            None => format!("Fn{}", self.function),
        }
    }

    /// The string of parameter `k` (0 or 1) without the trailing zero.
    pub fn string(&self, k: usize) -> Option<&[u8]> {
        let s = self.strings[k].as_deref()?;
        Some(s.strip_suffix(b"\0").unwrap_or(s))
    }

    /// How to read parameter `k` (0 or 1). Mirrors xEdit's `wbConditionParam1Decider`: a reference,
    /// actor or package becomes an alias or Package Data number depending on the flags.
    pub fn param_kind(&self, k: usize) -> ParamKind {
        let Some(f) = self.function_def() else {
            return ParamKind::Raw;
        };
        let pt = CONDITION_PARAM_TYPES[f.params[k] as usize];
        if matches!(pt, "ptReference" | "ptActor" | "ptPackage") {
            if self.has(flag::ALIASES) {
                return ParamKind::Alias;
            }
            if self.has(flag::PACKDATA) {
                return ParamKind::PackData;
            }
        }
        params::kind(f.params[k])
    }

    /// Whether parameter `k` can be replaced by an alias or Package Data (the type is reference, actor or package).
    pub fn param_is_ref(&self, k: usize) -> bool {
        self.function_def().is_some_and(|f| {
            matches!(
                CONDITION_PARAM_TYPES[f.params[k] as usize],
                "ptReference" | "ptActor" | "ptPackage"
            )
        })
    }

    /// The condition without what does not affect its meaning: unused bytes, parameters the function does not
    /// have, the reference when Run On ≠ Reference, the number under a string parameter if the string exists
    /// (CIS1/CIS2). A 28-byte CTDA gets parameter 3 = −1. This is what a condition parsed from text looks like.
    pub fn canonical(&self) -> Condition {
        let mut c = self.clone();
        c.unused = [0; 5];
        if c.run_on != run_on::REFERENCE {
            c.reference = 0;
        }
        c.param3 = Some(c.param3.unwrap_or(-1));
        for k in 0..2 {
            match c.param_kind(k) {
                ParamKind::None => {
                    c.params[k] = 0;
                    c.strings[k] = None;
                }
                // The number under a string is garbage if the string exists. Without the string (old
                // GetQuestVariable) it holds the variable number.
                ParamKind::String if c.strings[k].is_some() => c.params[k] = 0,
                ParamKind::String => {}
                _ => c.strings[k] = None,
            }
        }
        c
    }

    /// Condition text, see docs/formats/conditions.md.
    pub fn to_text(&self, names: &dyn Names) -> String {
        text::render(self, names)
    }

    /// Parse condition text. The result is in [`Condition::canonical`] form.
    pub fn parse(s: &str, names: &dyn Names) -> Result<Condition> {
        text::parse(s, names)
    }
}
