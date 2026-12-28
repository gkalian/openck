// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0. If a copy of
// the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! xEdit parsing callbacks, translated by hand: union deciders and array counters
//! (docs/decisions/0012-record-model-xedit.md). The source is xEdit's `Core/wbDefinitionsTES5.pas` and
//! `Core/wbDefinitionsCommon.pas` (<https://github.com/TES5Edit/TES5Edit>) at commit
//! [`openck_defs::XEDIT_COMMIT`]; each function names its original. This file is MPL-2.0 as
//! derived from xEdit.
//!
//! What a callback sees:
//! - [`Frame`] — the already parsed fields of structures inside the subrecord, from the nearest to the outer one (in
//!   xEdit, `wbTryGetContainerFromUnion`, `ElementByName`, `...\Name`);
//! - [`Rec`] — the record's already matched subrecords: of its own group and the group above (in xEdit,
//!   `Container.RecordBySignature`, `..\DATA`);
//! - the subrecord bytes from the union's position (in xEdit, `aBasePtr`).
//!
//! If a callback needs something that is missing (FormID lookup without [`crate::Options::lookup`]), the subrecord
//! stays as bytes with a reason.

use openck_defs::{CONDITION_PARAM_TYPES, Decider, RecordDef, Sig, ValueDef, condition_function};

use crate::{Context, Item, RawReason, Value, sub_def};

/// Record type lookup by FormID as written in the plugin (the top byte is the master index).
pub type FormLookup<'a> = &'a dyn Fn(u32) -> Option<Sig>;

/// The record being parsed: what has been matched before the current subrecord.
pub(crate) struct Rec<'a> {
    pub ctx: Context,
    pub def: &'static RecordDef,
    pub items: &'a [Item],
    /// Path of the current member (a subrecord or a member union).
    pub path: &'a [u16],
    pub lookup: Option<FormLookup<'a>>,
}

impl<'a> Rec<'a> {
    /// Context only, without a record (parsing a standalone value).
    pub fn bare(ctx: Context) -> Rec<'static> {
        Rec {
            ctx,
            def: &EMPTY,
            items: &[],
            path: &[],
            lookup: None,
        }
    }

    /// The first parsed subrecord `sig` directly in group `prefix`.
    fn sub_in(&self, prefix: &[u16], sig: &[u8; 4]) -> Option<(&'static ValueDef, &'a Value)> {
        self.items.iter().find_map(|it| match it {
            Item::Sub { path, value }
                if path.len() == prefix.len() + 1 && path.starts_with(prefix) =>
            {
                let sd = sub_def(self.def, path)?;
                (&sd.sig == sig).then_some((&sd.value, value))
            }
            _ => None,
        })
    }

    /// A subrecord in the current member's group (`aElement.Container.RecordBySignature`).
    fn group_sub(&self, sig: &[u8; 4]) -> Option<(&'static ValueDef, &'a Value)> {
        let n = self.path.len().saturating_sub(1);
        self.sub_in(&self.path[..n], sig)
    }

    /// A subrecord in the group one level up (`..\SIG`). An array element index can stand between groups;
    /// it is part of the group path.
    fn parent_sub(&self, sig: &[u8; 4]) -> Option<(&'static ValueDef, &'a Value)> {
        let n = self.path.len().checked_sub(2)?;
        self.sub_in(&self.path[..n], sig)
    }
}

static EMPTY: RecordDef = RecordDef {
    sig: *b"\0\0\0\0",
    name: "",
    flags: None,
    members: &[],
};

/// The already parsed fields of a structure inside a subrecord; `up` is the structure this one lies in.
pub(crate) struct Frame<'a> {
    pub defs: &'static [ValueDef],
    pub vals: &'a [Value],
    pub up: Option<&'a Frame<'a>>,
}

impl<'a> Frame<'a> {
    /// A field by name in this structure.
    fn field(&self, name: &str) -> Option<&'a Value> {
        self.defs
            .iter()
            .zip(self.vals)
            .find_map(|(d, v)| (d.name() == name).then_some(v))
    }
}

/// A field of the nearest structure (`wbTryGetContainerFromUnion` + `ElementByName`).
fn sibling<'a>(f: Option<&Frame<'a>>, name: &str) -> Option<&'a Value> {
    f?.field(name)
}

/// A field of the nearest structure that has it (`ElementByPath['...\Name']`).
fn find_up<'a>(mut f: Option<&Frame<'a>>, name: &str) -> Option<&'a Value> {
    while let Some(fr) = f {
        if let Some(v) = fr.field(name) {
            return Some(v);
        }
        f = fr.up;
    }
    None
}

/// A field of the subrecord's outer structure (looking for the `etSubRecord` container).
fn root_field<'a>(mut f: Option<&Frame<'a>>, name: &str) -> Option<&'a Value> {
    let mut last = None;
    while let Some(fr) = f {
        last = Some(fr);
        f = fr.up;
    }
    last?.field(name)
}

/// An element's `NativeValue`: an integer (for a union, its variant).
fn native(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Int(x) => Some(*x),
        Value::Union(_, inner) => native(Some(inner)),
        _ => None,
    }
}

/// A value by a path of names inside a subrecord value (`DATA\Entry Point\Function`): a step through a union is
/// the name of the chosen variant, through a structure the field name.
fn at_path<'v>(mut def: &'static ValueDef, mut v: &'v Value, path: &[&str]) -> Option<&'v Value> {
    for seg in path {
        loop {
            match (def, v) {
                (ValueDef::Union(u), Value::Union(i, inner)) => {
                    let vd = u.variants.get(*i as usize)?;
                    if vd.name() == *seg {
                        def = vd;
                        v = inner;
                        break;
                    }
                    // A union name is not a path step; go inside the variant.
                    def = vd;
                    v = inner;
                }
                (ValueDef::Struct(s), Value::Struct(fs)) => {
                    let i = s.fields.iter().position(|f| f.name() == *seg)?;
                    def = &s.fields[i];
                    v = fs.get(i)?;
                    break;
                }
                _ => return None,
            }
        }
    }
    Some(v)
}

fn str_is(v: Option<(&ValueDef, &Value)>, s: &str) -> bool {
    matches!(v, Some((_, Value::Str(b))) if b == s.as_bytes())
}

/// Condition parameter type number by name (`TConditionParameterType`).
fn param_type(name: &str) -> usize {
    CONDITION_PARAM_TYPES
        .iter()
        .position(|x| *x == name)
        .unwrap_or_else(|| panic!("нет типа параметра {name} в таблице xEdit"))
}

/// Built-in deciders (xEdit factories the importer translates itself).
pub(crate) fn builtin(d: Decider, ctx: &Context, sub_size: usize) -> Option<usize> {
    Some(match d {
        Decider::FormVersionAtLeast(v) => (ctx.form_version >= v) as usize,
        Decider::FormVersionIn(a, b) => (a <= ctx.form_version && ctx.form_version <= b) as usize,
        Decider::SubrecordSizeAtLeast(n) => (sub_size >= n as usize) as usize,
        Decider::Callback(_) => return None,
    })
}

/// A union variant inside a subrecord. `at` is the bytes from the union's position to the end of the subrecord.
pub(crate) fn value_union(
    d: Decider,
    rec: &Rec,
    f: Option<&Frame>,
    at: &[u8],
    sub_size: usize,
) -> Result<usize, RawReason> {
    let name = match d {
        Decider::Callback(name) => name,
        other => return Ok(builtin(other, &rec.ctx, sub_size).unwrap()),
    };
    let flags = |n: &str| native(sibling(f, n)).unwrap_or(0);
    Ok(match name {
        // wbACBSLevelDecider: the "PC Level Mult" flag → level as a multiplier.
        "wbacbsleveldecider" => (flags("Flags") & 0x80 != 0) as usize,
        // wbBOOKTeachesDecider: book flags → skill or spell.
        "wbbookteachesdecider" => {
            let x = flags("Flags");
            if x & 1 != 0 {
                1
            } else if x & 4 != 0 {
                2
            } else {
                0
            }
        }
        // wbCOEDOwnerDecider: the owner's record type: NPC_ (no rank needed, a global) or FACT (rank).
        "wbcoedownerdecider" => {
            let owner = native(sibling(f, "Owner")).unwrap_or(0) as u32;
            if owner == 0 {
                0
            } else {
                let lookup = rec.lookup.ok_or(RawReason::NoFormLookup)?;
                match lookup(owner).as_ref() {
                    Some(b"NPC_") => 1,
                    Some(b"FACT") => 2,
                    _ => 0,
                }
            }
        }
        // wbConditionCompValueDecider: the "Use Global" flag → the comparison value is a GLOB.
        "wbconditioncompvaluedecider" => (flags("Type") & 4 != 0) as usize,
        // wbConditionParam1Decider / wbConditionParam2Decider: the parameter type from the function table;
        // a reference is replaced with an alias or packdata by the Type flags.
        "wbconditionparam1decider" | "wbconditionparam2decider" => {
            let k = (name == "wbconditionparam2decider") as usize;
            match condition_function(flags("Function") as u32) {
                None => 0,
                Some(cf) => {
                    let mut pt = cf.params[k] as usize;
                    if [
                        param_type("ptReference"),
                        param_type("ptActor"),
                        param_type("ptPackage"),
                    ]
                    .contains(&pt)
                    {
                        let t = flags("Type");
                        if t & 2 != 0 {
                            pt = param_type("ptAlias");
                        } else if t & 8 != 0 {
                            pt = param_type("ptPackdata");
                        }
                    }
                    pt + 1
                }
            }
        }
        // wbConditionParam3Decider: variant = "Run On".
        "wbconditionparam3decider" => flags("Run On") as usize,
        // wbConditionReferenceDecider: "Run On" = Reference → the reference FormID.
        "wbconditionreferencedecider" => (flags("Run On") == 2) as usize,
        // wbConditionVATSValueParamDecider: variant = the value of parameter 1 (a VATS function).
        "wbconditionvatsvalueparamdecider" => flags("Parameter #1") as usize,
        // wbGMSTUnionDecider: the first letter of the Editor ID. SSE has gcBoolGameSettings (bool is 'b'),
        // but no gcUnsignedGameSettings ('u' stays a signed integer).
        "wbgmstuniondecider" => match rec.sub_in(&[], b"EDID") {
            Some((_, Value::Str(s))) => match s.first() {
                Some(b's') => 0,
                Some(b'f') => 2,
                Some(b'b') => 3,
                _ => 1,
            },
            _ => 1,
        },
        // wbMGEFAssocItemDecider: effect archetype → type of the associated object.
        "wbmgefassocitemdecider" => match flags("Archetype") {
            12 => 1,
            17 => 2,
            18 => 3,
            25 | 40 => 4,
            35 => 5,
            36 | 46 => 6,
            39 => 7,
            34 => 8,
            _ => 0,
        },
        // wbModelInfoDecider: MODT format by form version; a first u32 > 8 means the old format.
        "wbmodelinfodecider" => {
            let first = (at.len() >= 4).then(|| u32::from_le_bytes(at[..4].try_into().unwrap()));
            let v = rec.ctx.form_version;
            if v >= 40 {
                if first.is_some_and(|x| x > 8) { 1 } else { 3 }
            } else if v >= 38 {
                if first.is_some_and(|x| x <= 8) { 1 } else { 2 }
            } else {
                0
            }
        }
        // wbNAVIIslandDataDecider: variant = "Has Island Data".
        "wbnaviislanddatadecider" => native(find_up(f, "Has Island Data")).unwrap_or(0) as usize,
        // wbNAVIParentDecider / wbNVNMParentDecider: no world → interior (cell), otherwise a grid.
        "wbnaviparentdecider" => {
            find_up(f, "Parent World").is_some_and(|v| native(Some(v)) == Some(0)) as usize
        }
        "wbnvnmparentdecider" => {
            sibling(f, "Parent World").is_some_and(|v| native(Some(v)) == Some(0)) as usize
        }
        // wbEPFDDecider: parameter type = EPFT; for entry point functions 5, 12–14, variant 8.
        "wbepfddecider" => {
            let t = native(rec.group_sub(b"EPFT").map(|(_, v)| v)).unwrap_or(0);
            let func = rec
                .parent_sub(b"DATA")
                .and_then(|(d, v)| native(at_path(d, v, &["Entry Point", "Function"])));
            if t == 2 && matches!(func, Some(5 | 12 | 13 | 14)) {
                8
            } else {
                t as usize
            }
        }
        // wbPerkDATADecider: variant = effect type from PRKE.
        "wbperkdatadecider" => rec
            .group_sub(b"PRKE")
            .and_then(|(d, v)| native(at_path(d, v, &["Type"])))
            .unwrap_or(0) as usize,
        // wbPubPackCNAMDecider: the package data type from the ANAM of the same group.
        "wbpubpackcnamdecider" => {
            let a = rec.group_sub(b"ANAM");
            if str_is(a, "Bool") {
                1
            } else if str_is(a, "Int") {
                2
            } else if str_is(a, "Float") || str_is(a, "ObjectList") {
                3
            } else {
                0
            }
        }
        // wbScriptObjFormatDecider (wbGetScriptObjFormat): the "Object Format" of the VMAD subrecord.
        "wbscriptobjformatdecider" => (native(root_field(f, "Object Format")) == Some(1)) as usize,
        // wbScriptPropertyDecider: script property type → value variant.
        "wbscriptpropertydecider" => match flags("Type") {
            t @ 1..=5 => t as usize,
            t @ 11..=15 => t as usize - 5,
            _ => 0,
        },
        // wbTypeDecider: variant = the Type field.
        "wbtypedecider" => flags("Type") as usize,
        other => return Err(RawReason::Callback(other)),
    })
}

/// A member union variant (`wbRUnion`); `None` means choose by signature.
pub(crate) fn member_union(d: Decider, rec: &Rec, sub_size: usize) -> Option<usize> {
    match d {
        // wbSceneActionTypeDecider: the scene action type is the ANAM of the same group.
        Decider::Callback("wbsceneactiontypedecider") => rec
            .group_sub(b"ANAM")
            .and_then(|(_, v)| native(Some(v)))
            .and_then(|x| usize::try_from(x).ok()),
        Decider::Callback(_) => None,
        other => builtin(other, &rec.ctx, sub_size),
    }
}

/// Element count from a field at a path (`_GetCountCallbackForPath` in wbInterface): a path from the structure
/// holding the array; `Name` is a field, `[k]` an array element. `..\SIG\...` from the subrecord's outer structure
/// is a neighbouring subrecord of the group (in xEdit the value structure is the subrecord). A missing field
/// or a non-integer one gives 0.
pub(crate) fn count_from_path(
    path: &'static str,
    rec: &Rec,
    f: Option<&Frame>,
) -> Result<usize, RawReason> {
    let mut segs = path.split('\\');
    let first = segs.next().unwrap_or("");
    let Some(fr) = f else { return Ok(0) };
    let start = if first == ".." {
        let sig = segs.next().unwrap_or("");
        if fr.up.is_some() || sig.len() != 4 {
            return Err(RawReason::CountPath(path));
        }
        rec.group_sub(sig.as_bytes().try_into().unwrap())
    } else {
        fr.defs[..fr.vals.len()]
            .iter()
            .position(|d| d.name() == first)
            .map(|i| (&fr.defs[i], &fr.vals[i]))
    };
    let Some((mut def, mut v)) = start else {
        return Ok(0);
    };
    for seg in segs {
        let next = match (def, v) {
            (ValueDef::Array(a), Value::Array(items)) => seg
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|k| k.parse::<usize>().ok())
                .and_then(|k| items.get(k))
                .map(|x| (a.element, x)),
            (ValueDef::Struct(s), Value::Struct(fs)) => s
                .fields
                .iter()
                .position(|d| d.name() == seg)
                .and_then(|k| Some((&s.fields[k], fs.get(k)?))),
            _ => None,
        };
        let Some((d2, v2)) = next else { return Ok(0) };
        def = d2;
        v = v2;
    }
    Ok(native(Some(v))
        .and_then(|x| usize::try_from(x).ok())
        .unwrap_or(0))
}

/// Array element count from a counter callback.
pub(crate) fn array_count(
    name: &'static str,
    rec: &Rec,
    f: Option<&Frame>,
) -> Result<usize, RawReason> {
    let bits = |n: u32| {
        let x = native(sibling(f, "Flags")).unwrap_or(0);
        (0..n).filter(|b| x >> b & 1 == 1).count()
    };
    Ok(match name {
        // wbNavmeshGridCounter: a Divisor × Divisor grid (at most 12).
        "wbnavmeshgridcounter" => match native(sibling(f, "Divisor")) {
            Some(n @ 0..=12) => (n * n) as usize,
            _ => 0,
        },
        // wbScriptFragments*Counter: one fragment per set flag.
        "wbscriptfragmentsinfocounter" | "wbscriptfragmentsscenecounter" => bits(2),
        "wbscriptfragmentspackcounter" => bits(3),
        // wbWeatherCloudColorsCounter: 32 cloud layers from form version 35, 4 before.
        "wbweathercloudcolorscounter" => {
            if rec.ctx.form_version >= 35 {
                32
            } else {
                4
            }
        }
        other => return Err(RawReason::Callback(other)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condition_tables_match_xedit_ordinals() {
        // Ordinals the parameter deciders rely on (variant = number + 1).
        assert_eq!(param_type("ptNone"), 0);
        assert_eq!(param_type("ptAlias"), 4);
        assert_eq!(param_type("ptPackdata"), 6);
        assert_eq!(param_type("ptActor"), 23);
        assert_eq!(param_type("ptPackage"), 46);
        assert_eq!(param_type("ptReference"), 50);
        let f = condition_function(1).unwrap();
        assert_eq!(f.name, "GetDistance");
        assert_eq!(f.params[0] as usize, param_type("ptReference"));
        assert!(condition_function(2).is_none());
        assert_eq!(
            condition_function(1028).unwrap().name,
            "ClearInvalidRegistrations"
        );
    }
}
