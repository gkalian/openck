//! The `VMAD` subrecord: a record's Papyrus scripts, their property values and fragments.
//!
//! - [`Vmad::decode`] / [`Vmad::encode`]: byte for byte: unused object bytes, property order
//!   and counters are kept as in the file.
//! - Fragments ([`Fragments`]) exist only in INFO, PACK, PERK, QUST and SCEN, each with its own layout.
//!   In QUST the fragments are followed by alias scripts ([`AliasScripts`]).
//! - [`check`]: a script missing from Data (`Scripts\<name>.pex`), a form in a property missing, the number of
//!   fragments
//!   disagreeing with the flags, repeated names.
//! - [`check_properties`]: comparison with the PEX (`openck-pex`): whether the property exists in the script, whether
//!   the
//!   type is right, whether the form or alias fits the declared type.
//!
//! The layout is in docs/formats/vmad.md (per the xEdit schema, `openck-defs`).

mod check;
mod codec;
mod props;

#[cfg(test)]
mod tests;

pub use check::{Problem, check};
pub use crate::pex::pex_path;
use openck_lang::tr;
pub use props::{check_properties, forms_of_type, native_type};

use openck_conditions::Names;
use openck_esp::Sig;

pub const VMAD: Sig = Sig(*b"VMAD");

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("{}", tr!("byte {at}: the data ended while reading {what}", "байт {at}: данные кончились, читаем {what}"))]
    Eof { at: usize, what: &'static str },
}

pub type Result<T> = std::result::Result<T, Error>;

/// A VMAD string as on disk: u16 length + bytes in the plugin's encoding, without a trailing zero.
pub type WStr = Vec<u8>;

/// A string for display and messages (non-UTF-8 bytes replaced).
pub fn show(s: &[u8]) -> String {
    String::from_utf8_lossy(s).into_owned()
}

/// The whole VMAD subrecord.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vmad {
    /// 5 in all SSE records.
    pub version: i16,
    /// 2 means an object as `unused, alias, formid`; 1 the old order `formid, alias, unused`.
    pub object_format: i16,
    pub scripts: Vec<Script>,
    /// Only in INFO, PACK, PERK, QUST, SCEN; may be absent.
    pub fragments: Option<Fragments>,
    /// Bytes after what was parsed: kept so they can be written as they were.
    pub tail: Vec<u8>,
}

/// Script flags (the script's `Flags`, an enumeration, not bits).
pub mod script_flag {
    pub const LOCAL: u8 = 0;
    pub const INHERITED: u8 = 1;
    pub const REMOVED: u8 = 2;
    pub const INHERITED_REMOVED: u8 = 3;
}

/// Property flags.
pub mod property_flag {
    /// The value is set in this record (shown in bold in the CK Properties window).
    pub const EDITED: u8 = 1;
    /// The property is removed in a descendant.
    pub const REMOVED: u8 = 3;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    pub name: WStr,
    pub flags: u8,
    pub properties: Vec<Property>,
}

impl Script {
    pub fn is_removed(&self) -> bool {
        self.flags & script_flag::REMOVED != 0
    }

    /// A property by name (case-insensitive, as in Papyrus).
    pub fn property(&self, name: &str) -> Option<&Property> {
        self.properties
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name.as_bytes()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: WStr,
    pub flags: u8,
    pub value: Value,
}

/// A form reference in a property: a form or a quest alias.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Object {
    /// FormID as in the plugin (local). For an alias, the quest.
    pub form: u32,
    /// Alias index of quest `form`; −1 means not an alias.
    pub alias: i16,
    /// 2 unused bytes: the CK writes 0, we keep them as is.
    pub unused: u16,
}

impl Object {
    pub fn form(form: u32) -> Object {
        Object {
            form,
            alias: -1,
            unused: 0,
        }
    }

    pub fn is_alias(&self) -> bool {
        self.alias >= 0
    }
}

/// A property value. The on-disk type is derived from the variant ([`Value::type_code`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A type without a value: 0 (None) or a number xEdit does not know. There are no value bytes.
    None(u8),
    Object(Object),
    String(WStr),
    Int(i32),
    Float(f32),
    /// As on disk: 0 is false, 1 is true; another number is kept too.
    Bool(u8),
    Objects(Vec<Object>),
    Strings(Vec<WStr>),
    Ints(Vec<i32>),
    Floats(Vec<f32>),
    Bools(Vec<u8>),
}

impl Value {
    pub fn type_code(&self) -> u8 {
        match self {
            Value::None(t) => *t,
            Value::Object(_) => 1,
            Value::String(_) => 2,
            Value::Int(_) => 3,
            Value::Float(_) => 4,
            Value::Bool(_) => 5,
            Value::Objects(_) => 11,
            Value::Strings(_) => 12,
            Value::Ints(_) => 13,
            Value::Floats(_) => 14,
            Value::Bools(_) => 15,
        }
    }

    /// The type name as in Papyrus (`Int[]`); for objects the form type is not stored: `Form`.
    pub fn type_name(&self) -> String {
        let base = match self.type_code() {
            0 => "None",
            1 | 11 => "Form",
            2 | 12 => "String",
            3 | 13 => "Int",
            4 | 14 => "Float",
            5 | 15 => "Bool",
            t => return format!("Type{t}"),
        };
        if matches!(self.type_code(), 11..=15) {
            format!("{base}[]")
        } else {
            base.to_string()
        }
    }

    /// A value as one line: `MQ101`, `alias Esbern (3) of MQ101`, `[1, 2, 3]`, `"text"`.
    pub fn to_text(&self, names: &dyn Names) -> String {
        fn obj(o: &Object, names: &dyn Names) -> String {
            let form = if o.form == 0 {
                "None".to_string()
            } else {
                names
                    .name(o.form)
                    .unwrap_or_else(|| format!("0x{:08X}", o.form))
            };
            if o.is_alias() {
                match names.alias(o.form, o.alias) {
                    Some(name) => format!("alias {name} ({}) of {form}", o.alias),
                    None => format!("alias {} of {form}", o.alias),
                }
            } else {
                form
            }
        }
        fn list<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
            let items: Vec<String> = v.iter().map(f).collect();
            format!("[{}]", items.join(", "))
        }
        let s = |b: &[u8]| format!("{:?}", show(b));
        let b = |x: &u8| match x {
            0 => "false".to_string(),
            1 => "true".to_string(),
            x => format!("bool({x})"),
        };
        match self {
            Value::None(_) => "—".into(),
            Value::Object(o) => obj(o, names),
            Value::String(x) => s(x),
            Value::Int(x) => x.to_string(),
            Value::Float(x) => x.to_string(),
            Value::Bool(x) => b(x),
            Value::Objects(v) => list(v, |o| obj(o, names)),
            Value::Strings(v) => list(v, |x| s(x)),
            Value::Ints(v) => list(v, |x| x.to_string()),
            Value::Floats(v) => list(v, |x| x.to_string()),
            Value::Bools(v) => list(v, b),
        }
    }

    /// All objects of a value.
    pub fn objects(&self) -> &[Object] {
        match self {
            Value::Object(o) => std::slice::from_ref(o),
            Value::Objects(v) => v,
            _ => &[],
        }
    }
}

/// Fragments: functions the CK generates into a separate script (`TIF__…`, `QF_…`, `PF_…`, `PRKF_…`,
/// `SF_…`). The script itself is `file`; a fragment has a script (usually the same one or empty) and a function name.
#[derive(Clone, Debug, PartialEq)]
pub enum Fragments {
    Info(EventFragments),
    Pack(EventFragments),
    Scene(SceneFragments),
    Perk(PerkFragments),
    Quest(QuestFragments),
}

impl Fragments {
    /// Name of the fragment script.
    pub fn file(&self) -> &[u8] {
        match self {
            Fragments::Info(e) | Fragments::Pack(e) => &e.file,
            Fragments::Scene(s) => &s.events.file,
            Fragments::Perk(p) => &p.file,
            Fragments::Quest(q) => &q.file,
        }
    }

    /// Give the fragment script another name, here and in every fragment of it.
    pub fn rename(&mut self, name: &[u8]) {
        let old = self.file().to_vec();
        let put = |x: &mut WStr| {
            if x.eq_ignore_ascii_case(&old) {
                *x = name.to_vec();
            }
        };
        match self {
            Fragments::Info(e) | Fragments::Pack(e) => {
                put(&mut e.file);
                e.fragments.iter_mut().for_each(|f| put(&mut f.script));
            }
            Fragments::Scene(s) => {
                put(&mut s.events.file);
                s.events.fragments.iter_mut().for_each(|f| put(&mut f.script));
                s.phases.iter_mut().for_each(|f| put(&mut f.script));
            }
            Fragments::Perk(p) => {
                put(&mut p.file);
                p.fragments.iter_mut().for_each(|f| put(&mut f.script));
            }
            Fragments::Quest(q) => {
                put(&mut q.file);
                q.fragments.iter_mut().for_each(|f| put(&mut f.script));
            }
        }
    }

    /// Script and function of each fragment.
    pub fn functions(&self) -> Vec<(&[u8], &[u8])> {
        match self {
            Fragments::Info(e) | Fragments::Pack(e) => e
                .fragments
                .iter()
                .map(|f| (&f.script[..], &f.function[..]))
                .collect(),
            Fragments::Scene(s) => s
                .events
                .fragments
                .iter()
                .map(|f| (&f.script[..], &f.function[..]))
                .chain(s.phases.iter().map(|f| (&f.script[..], &f.function[..])))
                .collect(),
            Fragments::Perk(p) => p
                .fragments
                .iter()
                .map(|f| (&f.script[..], &f.function[..]))
                .collect(),
            Fragments::Quest(q) => q
                .fragments
                .iter()
                .map(|f| (&f.script[..], &f.function[..]))
                .collect(),
        }
    }
}

/// Event bits of INFO (OnBegin, OnEnd), PACK (OnBegin, OnEnd, OnChange), SCEN (OnBegin, OnEnd).
/// A fragment per set bit, in bit order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventFragments {
    /// "Extra bind data version", 2 in SSE.
    pub version: i8,
    pub flags: u8,
    pub file: WStr,
    pub fragments: Vec<Fragment>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fragment {
    pub unknown: u8,
    pub script: WStr,
    pub function: WStr,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneFragments {
    pub events: EventFragments,
    pub phases: Vec<PhaseFragment>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhaseFragment {
    /// Bit 0 is OnStart, bit 1 OnCompletion; 0 is the fragment of a timer.
    pub flags: u8,
    /// The phase, or the number of the action of a timer (`INAM`).
    pub phase: u32,
    pub unknown: u8,
    pub script: WStr,
    pub function: WStr,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PerkFragments {
    pub version: i8,
    pub file: WStr,
    pub fragments: Vec<PerkFragment>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PerkFragment {
    pub index: u32,
    pub unknown: u8,
    pub script: WStr,
    pub function: WStr,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestFragments {
    pub version: i8,
    pub file: WStr,
    /// On disk the counter comes before the file name; `fragments.len()` is written.
    pub fragments: Vec<QuestFragment>,
    /// Alias scripts. `None` means the data ended before the array.
    pub aliases: Option<Vec<AliasScripts>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestFragment {
    pub stage: u32,
    pub log_entry: u32,
    pub unknown: u8,
    pub script: WStr,
    pub function: WStr,
}

/// Scripts of one quest alias.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AliasScripts {
    /// The quest (usually 0, this one) and the alias index.
    pub object: Object,
    pub version: i16,
    pub object_format: i16,
    pub scripts: Vec<Script>,
}

impl Vmad {
    /// Parse the VMAD data of record `record` (the fragment layout is chosen by record type).
    pub fn decode(data: &[u8], record: Sig) -> Result<Vmad> {
        codec::decode(data, record)
    }

    pub fn encode(&self) -> Vec<u8> {
        codec::encode(self)
    }

    /// All scripts: of the record and of the quest's aliases.
    pub fn all_scripts(&self) -> impl Iterator<Item = &Script> {
        let aliases = match &self.fragments {
            Some(Fragments::Quest(q)) => q.aliases.as_deref().unwrap_or(&[]),
            _ => &[],
        };
        self.scripts
            .iter()
            .chain(aliases.iter().flat_map(|a| a.scripts.iter()))
    }

    pub fn script(&self, name: &str) -> Option<&Script> {
        self.scripts
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name.as_bytes()))
    }
}
