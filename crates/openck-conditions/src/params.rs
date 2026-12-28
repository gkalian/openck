//! CTDA parameter types and enumerations from the xEdit schema (`openck-defs`): the variants of the
//! "Parameter #1" union, the "Run On" enumeration and the event data in "Parameter #3".

use std::sync::OnceLock;

use openck_defs::{
    CONDITION_PARAM_TYPES, EnumDef, IntFormat, MemberDef, RECORDS, Sig, SubRecordDef, ValueDef,
};

/// How to read a function parameter.
#[derive(Clone, Copy, Debug)]
pub enum ParamKind {
    /// The function has no such parameter.
    None,
    /// The function is unknown: the number as is.
    Raw,
    Float,
    Int {
        signed: bool,
    },
    /// A string: the text itself is in CIS1/CIS2, the number under the parameter is unused.
    String,
    /// A quest alias number instead of a reference (the "Use Aliases" flag).
    Alias,
    /// A Package Data number instead of a reference (the "Use Pack Data" flag).
    PackData,
    Enum(&'static EnumDef),
    /// A FormID of a record of one of the types (empty means any). `PLYR` is the player reference, `NULL` means
    /// 0 is allowed.
    Form(&'static [Sig]),
}

impl PartialEq for ParamKind {
    fn eq(&self, other: &Self) -> bool {
        use ParamKind::*;
        match (self, other) {
            (Int { signed: a }, Int { signed: b }) => a == b,
            (Enum(a), Enum(b)) => std::ptr::eq(*a, *b),
            (Form(a), Form(b)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

impl Eq for ParamKind {}

pub(crate) struct Schema {
    /// By `TConditionParameterType` number.
    pub params: Vec<ParamKind>,
    pub run_on: &'static EnumDef,
    pub event_data: &'static EnumDef,
    /// Parameter 2 of GetVATSValue by parameter 1.
    pub vats: Vec<ParamKind>,
    /// Allowed reference types for Run On = Reference.
    pub reference: &'static [Sig],
}

pub(crate) fn schema() -> &'static Schema {
    static S: OnceLock<Schema> = OnceLock::new();
    S.get_or_init(build)
}

/// Parameter type by `TConditionParameterType` number.
pub(crate) fn kind(pt: u8) -> ParamKind {
    schema().params[pt as usize]
}

/// The event data of Run On = Event Data.
pub fn event_data() -> &'static EnumDef {
    schema().event_data
}

/// Parameter 2 of GetVATSValue: what it is depends on parameter 1. In the text of a condition it is a number.
pub fn vats_param(function: u32) -> ParamKind {
    schema().vats.get(function as usize).copied().unwrap_or(ParamKind::None)
}

/// Types of what Run On = Reference takes.
pub fn reference_types() -> &'static [Sig] {
    schema().reference
}

/// Run On name from the schema (`Subject`, `Quest Alias`…).
pub fn run_on_name(v: u32) -> Option<&'static str> {
    schema().run_on.name_of(v as i64)
}

fn find_ctda(m: &'static MemberDef) -> Option<&'static SubRecordDef> {
    match m {
        MemberDef::Sub(s) => (s.sig == *b"CTDA").then_some(s),
        MemberDef::Struct(s) => s.members.iter().find_map(find_ctda),
        MemberDef::Array(a) => find_ctda(a.element),
        MemberDef::Union(u) => u.members.iter().find_map(find_ctda),
    }
}

fn field(fields: &'static [ValueDef], name: &str) -> &'static ValueDef {
    fields
        .iter()
        .find(|f| f.name() == name)
        .unwrap_or_else(|| panic!("схема CTDA: нет поля «{name}»"))
}

fn variants(v: &'static ValueDef) -> &'static [ValueDef] {
    match v {
        ValueDef::Union(u) => u.variants,
        _ => panic!("схема CTDA: «{}» — не union", v.name()),
    }
}

fn enum_of(v: &'static ValueDef) -> &'static EnumDef {
    match v {
        ValueDef::Int(i) => match i.format {
            IntFormat::Enum(e) => e,
            _ => panic!("схема CTDA: «{}» — не перечисление", i.name),
        },
        _ => panic!("схема CTDA: «{}» — не целое", v.name()),
    }
}

fn build() -> Schema {
    let ctda = RECORDS
        .iter()
        .flat_map(|r| r.members.iter())
        .find_map(find_ctda)
        .expect("в схеме нет CTDA");
    let ValueDef::Struct(st) = &ctda.value else {
        panic!("схема CTDA: не структура");
    };
    // Variant 0 is "Unknown" (unknown function), then by TConditionParameterType.
    let p1 = variants(field(st.fields, "Parameter #1"));
    assert_eq!(
        p1.len(),
        CONDITION_PARAM_TYPES.len() + 1,
        "схема CTDA: число типов параметров"
    );
    let params = CONDITION_PARAM_TYPES
        .iter()
        .zip(&p1[1..])
        .map(|(pt, v)| match v {
            ValueDef::Bytes(_) => ParamKind::None,
            ValueDef::Float(_) => ParamKind::Float,
            ValueDef::Int(i) => match i.format {
                IntFormat::FormId(sigs) => ParamKind::Form(sigs),
                IntFormat::Enum(e) => ParamKind::Enum(e),
                _ if *pt == "ptString" => ParamKind::String,
                _ => ParamKind::Int {
                    signed: i.ty.signed(),
                },
            },
            // VATS Value Param: the variant depends on parameter 1, shown as a number.
            ValueDef::Union(_) => ParamKind::Int { signed: false },
            other => panic!("схема CTDA: тип параметра {pt} — {other:?}"),
        })
        .collect();
    let vats = CONDITION_PARAM_TYPES.iter().position(|t| *t == "ptVATSValueParam").map_or(&[][..], |i| variants(&p1[i + 1]));
    let vats = vats
        .iter()
        .map(|v| match v {
            ValueDef::Int(i) => match i.format {
                IntFormat::FormId(sigs) => ParamKind::Form(sigs),
                IntFormat::Enum(e) => ParamKind::Enum(e),
                _ => ParamKind::Raw,
            },
            _ => ParamKind::None,
        })
        .collect();
    let reference = match &variants(field(st.fields, "Reference"))[1] {
        ValueDef::Int(i) => match i.format {
            IntFormat::FormId(s) => s,
            _ => panic!("схема CTDA: Reference — не FormID"),
        },
        _ => panic!("схема CTDA: Reference — не целое"),
    };
    let p3 = variants(field(st.fields, "Parameter #3"));
    Schema {
        params,
        run_on: enum_of(field(st.fields, "Run On")),
        vats,
        event_data: enum_of(&p3[super::run_on::EVENT_DATA as usize]),
        reference,
    }
}

/// Enumeration value by name, case-insensitive.
pub(crate) fn enum_find(e: &EnumDef, name: &str) -> Option<i64> {
    e.names
        .iter()
        .find(|(_, n)| n.eq_ignore_ascii_case(name))
        .map(|(v, _)| *v)
}

/// The value's name, if it leads back to the same value (no repeated names in the enumeration).
pub(crate) fn enum_name(e: &EnumDef, v: i64) -> Option<&'static str> {
    let n = e.name_of(v)?;
    (enum_find(e, n) == Some(v)).then_some(n)
}

/// Enumeration value as a CTDA u32 (negative values in two's complement).
pub(crate) fn enum_raw(v: i64) -> u32 {
    v as i32 as u32
}

/// Name for a raw CTDA u32: enumerations can be signed (−1 is "None").
pub fn enum_name_raw(e: &EnumDef, raw: u32) -> Option<&'static str> {
    enum_name(e, raw as i32 as i64).or_else(|| enum_name(e, raw as i64))
}
