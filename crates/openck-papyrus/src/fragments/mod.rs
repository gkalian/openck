//! Papyrus fragments: short functions the CK keeps in a separate record script (`TIF_…` for
//! INFO, `QF_…` for QUST, `SF_…` for SCEN, `PF_…` for PACK, `PRKF_…` for PERK) — docs/formats/papyrus.md#фрагменты.
//!
//! - [`script_name`] — the name of a new script, as the CK gives it;
//! - [`Source`] — PSC text: lossless parsing and writing, adding and removing fragments, alias
//!   properties;
//! - [`bind`]/[`unbind`] — binding a fragment to an event, stage, phase or perk point in VMAD;
//! - [`check`] — checking the source against the record's VMAD.

mod bind;
mod order;
mod source;

pub use bind::{BindError, Slot, bind, unbind};
pub use order::ck_order;
pub use source::{AliasProperty, Autocast, BEGIN, END, Fragment, Item, ParseError, Source};

use openck_esp::{FormId, Sig};
use crate::vmad::Fragments;

/// A record type with fragments.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Info,
    Quest,
    Scene,
    Package,
    Perk,
}

impl Kind {
    pub fn of(sig: Sig) -> Option<Kind> {
        Some(match &sig.0 {
            b"INFO" => Kind::Info,
            b"QUST" => Kind::Quest,
            b"SCEN" => Kind::Scene,
            b"PACK" => Kind::Package,
            b"PERK" => Kind::Perk,
            _ => return None,
        })
    }

    pub fn of_fragments(f: &Fragments) -> Kind {
        match f {
            Fragments::Info(_) => Kind::Info,
            Fragments::Pack(_) => Kind::Package,
            Fragments::Scene(_) => Kind::Scene,
            Fragments::Perk(_) => Kind::Perk,
            Fragments::Quest(_) => Kind::Quest,
        }
    }

    /// Script name prefix.
    pub fn prefix(self) -> &'static str {
        match self {
            Kind::Info => "TIF_",
            Kind::Quest => "QF_",
            Kind::Scene => "SF_",
            Kind::Package => "PF_",
            Kind::Perk => "PRKF_",
        }
    }

    /// The base script (`Extends`).
    pub fn extends(self) -> &'static str {
        match self {
            Kind::Info => "TopicInfo",
            Kind::Quest => "Quest",
            Kind::Scene => "Scene",
            Kind::Package => "Package",
            Kind::Perk => "Perk",
        }
    }

    /// Fragment function parameters.
    pub fn params(self) -> &'static str {
        match self {
            Kind::Info => "ObjectReference akSpeakerRef",
            Kind::Quest | Kind::Scene => "",
            Kind::Package => "Actor akActor",
            Kind::Perk => "ObjectReference akTargetRef, Actor akActor",
        }
    }

    /// Lines before `;BEGIN CODE` that the CK writes into every fragment.
    pub fn prelude(self) -> &'static [&'static str] {
        match self {
            Kind::Info => &["Actor akSpeaker = akSpeakerRef as Actor"],
            _ => &[],
        }
    }
}

/// Fragment script name for a new record, from the CK code (2026-12-04): `[prefix_]TYPE_editorID_FormID[_n]`.
///
/// - `namespace` is the project prefix as is, the CK setting `sDLCPrefix` (section `[Papyrus]`, at most 4 characters:
///   letters, digits, `_`); the CK adds the `_` separator itself: `DLC1` → `DLC1_SF_…`, `AP_` → `AP__SF_…`;
/// - the editor ID is cut so that the whole name is at most 38 characters (37 without a prefix): what remains is `38 −
///   prefix − type − counter − 11`. That is 25 characters for QF, SF, PF, 24 for TIF, 23 for PRKF;
/// - the FormID is 8 hex digits, the number the CK has at creation time (for the active plugin it matches the file one
///   ⚠).
///   Without an editor ID: `TIF__0001362F`;
/// - `n` is the `_n` counter if the name is already taken by another form's fragment script (0 means none).
pub fn script_name_n(kind: Kind, namespace: &str, edid: &str, form: FormId, n: u8) -> String {
    let ns = namespace;
    let ty = kind.prefix().trim_end_matches('_');
    let suffix = if n == 0 { String::new() } else { format!("_{n}") };
    let keep = 38usize.saturating_sub(ns.len() + ty.len() + suffix.len() + 11).min(0x4F);
    let e: String = edid.chars().take(keep).collect();
    let ns = if ns.is_empty() { String::new() } else { format!("{ns}_") };
    format!("{ns}{ty}_{e}_{:08X}{suffix}", form.0)
}

/// The same without the counter.
pub fn script_name(kind: Kind, namespace: &str, edid: &str, form: FormId) -> String {
    script_name_n(kind, namespace, edid, form, 0)
}

/// A mismatch between the fragment source and the record's VMAD.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Problem {
    /// VMAD has one script, the PSC has a different `Scriptname`.
    ScriptName { vmad: String, psc: String },
    /// The base script is not the one for this record type.
    Extends { psc: String, want: &'static str },
    /// A function from VMAD is missing in the PSC: the PEX will build without it, and the fragment will not run.
    Missing(String),
    /// The fragment is in the PSC, but the record does not reference it (the CK leaves such fragments after deletion
    /// ⚠).
    Unused(String),
    /// `;NEXT FRAGMENT INDEX` is not greater than the fragment numbers: the CK will hand out a taken name.
    NextIndex { next: u32, max: u32 },
    /// The function parameters are not what the engine expects for this record type.
    Params { function: String, params: String, want: &'static str },
}

/// Check source `src` against the VMAD fragments `vmad`.
pub fn check(vmad: &Fragments, src: &Source) -> Vec<Problem> {
    let kind = Kind::of_fragments(vmad);
    let mut out = Vec::new();
    let file = String::from_utf8_lossy(vmad.file()).into_owned();
    if !file.eq_ignore_ascii_case(&src.script) {
        out.push(Problem::ScriptName {
            vmad: file.clone(),
            psc: src.script.clone(),
        });
    }
    if !src.extends.eq_ignore_ascii_case(kind.extends()) {
        out.push(Problem::Extends {
            psc: src.extends.clone(),
            want: kind.extends(),
        });
    }
    let wanted: Vec<String> = vmad
        .functions()
        .into_iter()
        .filter(|(s, _)| s.is_empty() || s.eq_ignore_ascii_case(file.as_bytes()))
        .map(|(_, f)| String::from_utf8_lossy(f).into_owned())
        .collect();
    for w in &wanted {
        if src.fragment(w).is_none() {
            out.push(Problem::Missing(w.clone()));
        }
    }
    for f in src.fragments() {
        if !wanted.iter().any(|w| w.eq_ignore_ascii_case(&f.name)) {
            out.push(Problem::Unused(f.name.clone()));
        }
        // Parameters: compared ignoring case and spaces; parameter names as the CK writes them.
        let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        if wanted.iter().any(|w| w.eq_ignore_ascii_case(&f.name))
            && norm(&f.params) != norm(kind.params())
        {
            out.push(Problem::Params {
                function: f.name.clone(),
                params: f.params.clone(),
                want: kind.params(),
            });
        }
    }
    if let Some(max) = src.fragments().filter_map(Fragment::index).max()
        && src.next_index <= max
    {
        out.push(Problem::NextIndex {
            next: src.next_index,
            max,
        });
    }
    out
}

#[cfg(test)]
mod tests;
