//! A script summary for the editor: parent, properties, functions.

use crate::pex::*;

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptInfo {
    pub name: String,
    /// `extends`; `None` means no parent.
    pub parent: Option<String>,
    /// The script's user flags (`hidden`, `conditional`).
    pub flags: Vec<String>,
    pub auto_state: String,
    pub properties: Vec<PropertyInfo>,
    pub functions: Vec<FunctionInfo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertyInfo {
    pub name: String,
    /// The type as in the source: `Int`, `Actor`, `Quest[]`.
    pub ty: String,
    pub auto: bool,
    /// Read-only: not auto and without a setter. A value from VMAD cannot be assigned to such a property.
    pub read_only: bool,
    /// `hidden`, `conditional`.
    pub flags: Vec<String>,
    pub doc: String,
}

impl PropertyInfo {
    pub fn is_array(&self) -> bool {
        self.ty.ends_with("[]")
    }

    /// The type without `[]`.
    pub fn base_type(&self) -> &str {
        self.ty.strip_suffix("[]").unwrap_or(&self.ty)
    }

    pub fn has_flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f.eq_ignore_ascii_case(name))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FunctionInfo {
    /// Empty means the default state.
    pub state: String,
    pub name: String,
    pub ret: String,
    /// (name, type).
    pub params: Vec<(String, String)>,
    pub global: bool,
    pub native: bool,
}

impl ScriptInfo {
    pub fn has_flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f.eq_ignore_ascii_case(name))
    }

    /// A summary of the first PEX object (Skyrim scripts always have exactly one object).
    pub fn from_pex(p: &Pex) -> Option<ScriptInfo> {
        let o = p.objects.first()?;
        let parent = p.text(o.parent);
        let properties = o
            .properties
            .iter()
            .map(|x| {
                let auto = x.flags & property_flag::AUTO != 0;
                PropertyInfo {
                    name: p.text(x.name),
                    ty: p.text(x.ty),
                    auto,
                    read_only: !auto && x.flags & property_flag::WRITE == 0,
                    flags: p.flag_names(x.user_flags),
                    doc: p.text(x.doc),
                }
            })
            .collect();
        let functions = o
            .states
            .iter()
            .flat_map(|s| {
                s.functions.iter().map(move |(n, f)| FunctionInfo {
                    state: p.text(s.name),
                    name: p.text(*n),
                    ret: p.text(f.ret),
                    params: f
                        .params
                        .iter()
                        .map(|(a, b)| (p.text(*a), p.text(*b)))
                        .collect(),
                    global: f.flags & function_flag::GLOBAL != 0,
                    native: f.flags & function_flag::NATIVE != 0,
                })
            })
            .collect();
        Some(ScriptInfo {
            name: p.text(o.name),
            parent: (!parent.is_empty()).then_some(parent),
            flags: p.flag_names(o.user_flags),
            auto_state: p.text(o.auto_state),
            properties,
            functions,
        })
    }

    /// A property of this script (without parents), name case-insensitive.
    pub fn property(&self, name: &str) -> Option<&PropertyInfo> {
        self.properties
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }
}
