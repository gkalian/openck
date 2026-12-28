// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0. If a copy of
// the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Skyrim SE record schema generated from the xEdit definitions
//! (docs/decisions/0012-record-model-xedit.md). The whole crate is MPL-2.0: the tables are derived
//! from xEdit files.

mod ck;
mod schema;

mod generated {
    pub mod conditions;
    pub mod records;
}

pub use generated::conditions::{CONDITION_FUNCTIONS, CONDITION_PARAM_TYPES};
pub use generated::records::{RECORDS, XEDIT_COMMIT};
pub use schema::*;

/// CTDA condition function by number (`wbConditionDescFromIndex`), with fixes from the CK table (`ck.rs`).
pub fn condition_function(index: u32) -> Option<&'static ConditionFunction> {
    if let Some(f) = ck::CK_FUNCTIONS.iter().find(|f| f.index as u32 == index) {
        return Some(f);
    }
    CONDITION_FUNCTIONS
        .binary_search_by_key(&index, |f| f.index as u32)
        .ok()
        .map(|i| &CONDITION_FUNCTIONS[i])
}

/// Condition function by name, case-insensitive: the CK name, and also the former xEdit name.
pub fn condition_function_by_name(name: &str) -> Option<&'static ConditionFunction> {
    let by = |t: &'static [ConditionFunction]| t.iter().find(|f| f.name.eq_ignore_ascii_case(name));
    by(ck::CK_FUNCTIONS)
        .or_else(|| by(CONDITION_FUNCTIONS))
        .and_then(|f| condition_function(f.index as u32))
}

/// Record definition by signature.
pub fn record(sig: Sig) -> Option<&'static RecordDef> {
    RECORDS.iter().copied().find(|r| r.sig == sig)
}

/// Subrecords of a record type that are an lstring as a whole (FULL, DESC, NAM1…). A signature is included only
/// if every member of the record with it has a whole lstring value. Needed to move strings between
/// localized and non-localized plugins (merging, override).
pub fn lstring_subrecords(sig: Sig) -> Vec<Sig> {
    fn go(m: &'static MemberDef, out: &mut Vec<(Sig, bool)>) {
        match m {
            MemberDef::Sub(s) => {
                let l = matches!(s.value, ValueDef::LString(_));
                match out.iter_mut().find(|(x, _)| *x == s.sig) {
                    Some(e) => e.1 &= l,
                    None => out.push((s.sig, l)),
                }
            }
            MemberDef::Struct(s) => s.members.iter().for_each(|m| go(m, out)),
            MemberDef::Array(a) => go(a.element, out),
            MemberDef::Union(u) => u.members.iter().for_each(|m| go(m, out)),
        }
    }
    let Some(def) = record(sig) else { return Vec::new() };
    let mut out = Vec::new();
    def.members.iter().for_each(|m| go(m, &mut out));
    out.into_iter().filter(|(_, l)| *l).map(|(s, _)| s).collect()
}

/// Whether a record of type `sig` can carry an lstring. Without it there is no point calling [`lstring_positions`].
pub fn has_lstrings(sig: Sig) -> bool {
    sig == *b"GMST" || !whole_lstrings(sig).is_empty()
}

fn whole_lstrings(sig: Sig) -> &'static [Sig] {
    static ALL: std::sync::OnceLock<std::collections::HashMap<Sig, Vec<Sig>>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| RECORDS.iter().map(|r| (r.sig, lstring_subrecords(r.sig))).collect())
        .get(&sig)
        .map_or(&[], Vec::as_slice)
}

/// Indices of a record's subrecords that are an lstring as a whole. Besides [`lstring_subrecords`] this covers three
/// cases where the neighbours decide the subrecord kind: a quest objective (`NNAM` after `QOBJ`), a string setting
/// (`GMST` named `s…`) and a perk entry point button (`EPFD` after `EPFT` 7). The `openck-translate` test checks
/// completeness against the record model.
pub fn lstring_positions<'a>(sig: Sig, fields: impl IntoIterator<Item = (Sig, &'a [u8])>) -> Vec<usize> {
    let whole = whole_lstrings(sig);
    let mut neighbour = false;
    let mut out = Vec::new();
    for (i, (f, d)) in fields.into_iter().enumerate() {
        let special = match (&sig, &f) {
            (b"QUST", b"QOBJ") => {
                neighbour = true;
                false
            }
            (b"GMST", b"EDID") => {
                neighbour = d.first().is_some_and(|c| c.eq_ignore_ascii_case(&b's'));
                false
            }
            (b"PERK", b"EPFT") => {
                neighbour = d.first() == Some(&7);
                false
            }
            (b"QUST", b"NNAM") | (b"GMST", b"DATA") | (b"PERK", b"EPFD") => std::mem::take(&mut neighbour),
            _ => false,
        };
        if special || whole.contains(&f) {
            out.push(i);
        }
    }
    out
}
