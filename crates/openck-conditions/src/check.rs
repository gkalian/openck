//! Condition check: whether the function is known, the forms in the parameters are of the right type, the strings are
//! present.

use openck_esp::Sig;

use crate::params::{ParamKind, schema};
use crate::{Condition, Names, Op, flag, run_on};

/// Where the value is in the condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    /// The comparison value (a global variable).
    Value,
    /// Parameter 1 or 2 (0 or 1).
    Param(u8),
    /// The reference for Run On = Reference.
    Reference,
}

/// What is wrong with the condition.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Problem {
    /// The function number is not in the CK table.
    UnknownFunction(u16),
    /// Operator 6 or 7.
    BadOperator(u8),
    /// Run On outside 0–7.
    BadRunOn(u32),
    /// Run On = Reference, but no reference is set.
    NoReference,
    /// The form is neither in the plugin nor in the masters.
    MissingForm { slot: Slot, id: u32 },
    /// The form is of the wrong type.
    WrongFormType {
        slot: Slot,
        id: u32,
        sig: Sig,
        expected: &'static [[u8; 4]],
    },
    /// A string parameter without CIS1/CIS2.
    MissingString(u8),
    /// CIS1/CIS2 on a parameter that is not a string.
    StrayString(u8),
}

const GLOB: &[[u8; 4]] = &[*b"GLOB"];

/// The type fits: the list is empty (any), it is in the list, or the player where a reference is expected.
fn sig_ok(sig: Sig, expected: &[[u8; 4]]) -> bool {
    expected.is_empty()
        || expected.contains(&sig.0)
        || &sig.0 == b"PLYR" && expected.iter().any(|s| matches!(s, b"REFR" | b"ACHR"))
}

fn form(
    out: &mut Vec<Problem>,
    names: &dyn Names,
    slot: Slot,
    id: u32,
    expected: &'static [[u8; 4]],
) {
    if id == 0 {
        return;
    }
    match names.sig(id) {
        None => out.push(Problem::MissingForm { slot, id }),
        Some(sig) if !sig_ok(sig, expected) => out.push(Problem::WrongFormType {
            slot,
            id,
            sig,
            expected,
        }),
        Some(_) => {}
    }
}

/// Problems of a condition. Forms are checked only if `names` knows record types
/// ([`crate::NoNames`] does not).
pub fn check(c: &Condition, names: &dyn Names) -> Vec<Problem> {
    let mut out = Vec::new();
    if c.function_def().is_none() {
        out.push(Problem::UnknownFunction(c.function));
    }
    if let Op::Invalid(x) = c.op {
        out.push(Problem::BadOperator(x));
    }
    if c.run_on > run_on::EVENT_DATA {
        out.push(Problem::BadRunOn(c.run_on));
    }
    let typed = names.knows_types();
    if c.run_on == run_on::REFERENCE {
        if c.reference == 0 {
            out.push(Problem::NoReference);
        } else if typed {
            form(
                &mut out,
                names,
                Slot::Reference,
                c.reference,
                schema().reference,
            );
        }
    }
    if typed && c.has(flag::GLOBAL) {
        form(&mut out, names, Slot::Value, c.value, GLOB);
    }
    for k in 0..2 {
        let kind = c.param_kind(k);
        match kind {
            ParamKind::Form(expected) if typed => {
                form(&mut out, names, Slot::Param(k as u8), c.params[k], expected)
            }
            ParamKind::String if c.strings[k].is_none() => {
                out.push(Problem::MissingString(k as u8))
            }
            _ => {}
        }
        if kind != ParamKind::String && kind != ParamKind::Raw && c.strings[k].is_some() {
            out.push(Problem::StrayString(k as u8));
        }
    }
    out
}
