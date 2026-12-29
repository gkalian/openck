//! PEX: a compiled Papyrus script (Skyrim: big-endian, version 3.x).
//!
//! - [`Pex::decode`] / [`Pex::encode`]: the whole file byte for byte: string table, debug info,
//!   objects, properties, states, functions and bytecode. Names are stored as string table indices, as on
//!   disk; [`Pex::str`] gives the string by index.
//! - [`ScriptInfo`]: what the editor needs: parent, properties (type, auto, hidden/conditional flags),
//!   state functions.
//! - [`Library`]: scripts from Data (loose files and archives, `openck-data`) with a cache and the `extends` chain.
//!
//! The format is in docs/formats/papyrus.md#pex.

mod codec;
mod info;
mod library;

#[cfg(test)]
mod tests;

use openck_lang::tr;
pub use info::{FunctionInfo, PropertyInfo, ScriptInfo};
pub use library::{Library, pex_path};

pub const MAGIC: u32 = 0xFA57_C0DE;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("{}", tr!("not a PEX: signature {_0:08X}", "не PEX: сигнатура {_0:08X}"))]
    Magic(u32),
    #[error("{}", tr!("byte {at}: the data ended while reading {what}", "байт {at}: данные кончились, читаем {what}"))]
    Eof { at: usize, what: &'static str },
    #[error("{}", tr!("byte {at}: unknown value type {ty}", "байт {at}: неизвестный тип значения {ty}"))]
    DataType { at: usize, ty: u8 },
    #[error("{}", tr!("byte {at}: unknown instruction {op}", "байт {at}: неизвестная инструкция {op}"))]
    Opcode { at: usize, op: u8 },
    #[error("{}", tr!("byte {at}: the number of arguments is not an integer", "байт {at}: число аргументов — не целое"))]
    VarArgs { at: usize },
}

pub type Result<T> = std::result::Result<T, Error>;

/// A PEX string as on disk (u16 length + bytes, no zero).
pub type Str = Vec<u8>;

/// A string index in [`Pex::strings`].
pub type StrId = u16;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pex {
    pub major: u8,
    pub minor: u8,
    /// 1 — Skyrim.
    pub game: u16,
    /// Compile time (time_t).
    pub compiled: u64,
    pub source: Str,
    pub user: Str,
    pub machine: Str,
    pub strings: Vec<Str>,
    /// The "has debug info" byte as on disk; [`Pex::debug`] is present when it is not 0.
    pub has_debug: u8,
    pub debug: Option<DebugInfo>,
    pub user_flags: Vec<UserFlag>,
    pub objects: Vec<Object>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugInfo {
    pub modified: u64,
    pub functions: Vec<DebugFunction>,
}

/// Source line numbers for each instruction of a function.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugFunction {
    pub object: StrId,
    pub state: StrId,
    pub function: StrId,
    /// 0 is ordinary, 1 a property getter, 2 a property setter.
    pub kind: u8,
    pub lines: Vec<u16>,
}

/// A user flag (`TESV_Papyrus_Flags.flg`): name and bit number in `user_flags`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserFlag {
    pub name: StrId,
    pub bit: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Object {
    pub name: StrId,
    /// The size field as on disk: object data length + 4 (checked on all PEX of the set).
    /// [`Pex::encode`] writes it anew.
    pub size: u32,
    /// Parent (`extends`); an empty string means none.
    pub parent: StrId,
    pub doc: StrId,
    pub user_flags: u32,
    pub auto_state: StrId,
    pub variables: Vec<Variable>,
    pub properties: Vec<Property>,
    pub states: Vec<State>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub name: StrId,
    pub ty: StrId,
    pub user_flags: u32,
    pub value: Data,
}

/// Property flags.
pub mod property_flag {
    pub const READ: u8 = 1;
    pub const WRITE: u8 = 2;
    /// An auto property: the value is in variable [`super::Property::auto_var`].
    pub const AUTO: u8 = 4;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: StrId,
    pub ty: StrId,
    pub doc: StrId,
    pub user_flags: u32,
    pub flags: u8,
    /// Only for an auto property.
    pub auto_var: Option<StrId>,
    /// Only for a non-auto property with the READ flag.
    pub read: Option<Function>,
    /// Only for a non-auto property with the WRITE flag.
    pub write: Option<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// An empty string means the default state.
    pub name: StrId,
    pub functions: Vec<(StrId, Function)>,
}

/// Function flags.
pub mod function_flag {
    pub const GLOBAL: u8 = 1;
    pub const NATIVE: u8 = 2;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub ret: StrId,
    pub doc: StrId,
    pub user_flags: u32,
    pub flags: u8,
    /// (name, type).
    pub params: Vec<(StrId, StrId)>,
    pub locals: Vec<(StrId, StrId)>,
    pub code: Vec<Instruction>,
}

/// An instruction: the opcode and all arguments. For calls (`callmethod`, `callparent`, `callstatic`)
/// the fixed arguments are followed by an integer, the number of the rest, and the rest themselves; all of it is in
/// `args` too.
#[derive(Clone, Debug, PartialEq)]
pub struct Instruction {
    pub op: u8,
    pub args: Vec<Data>,
}

/// A value in bytecode and the initial value of a variable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Data {
    None,
    Ident(StrId),
    Str(StrId),
    Int(i32),
    Float(f32),
    Bool(u8),
}

/// Skyrim operation names (the number is the index) and the number of fixed arguments; `true` means a variable
/// number of arguments follows.
pub const OPCODES: [(&str, u8, bool); 36] = [
    ("nop", 0, false),
    ("iadd", 3, false),
    ("fadd", 3, false),
    ("isub", 3, false),
    ("fsub", 3, false),
    ("imul", 3, false),
    ("fmul", 3, false),
    ("idiv", 3, false),
    ("fdiv", 3, false),
    ("imod", 3, false),
    ("not", 2, false),
    ("ineg", 2, false),
    ("fneg", 2, false),
    ("assign", 2, false),
    ("cast", 2, false),
    ("cmp_eq", 3, false),
    ("cmp_lt", 3, false),
    ("cmp_le", 3, false),
    ("cmp_gt", 3, false),
    ("cmp_ge", 3, false),
    ("jmp", 1, false),
    ("jmpt", 2, false),
    ("jmpf", 2, false),
    ("callmethod", 3, true),
    ("callparent", 2, true),
    ("callstatic", 3, true),
    ("return", 1, false),
    ("strcat", 3, false),
    ("propget", 3, false),
    ("propset", 3, false),
    ("array_create", 2, false),
    ("array_length", 2, false),
    ("array_getelement", 3, false),
    ("array_setelement", 3, false),
    ("array_findelement", 4, false),
    ("array_rfindelement", 4, false),
];

impl Pex {
    pub fn decode(data: &[u8]) -> Result<Pex> {
        codec::decode(data)
    }

    pub fn encode(&self) -> Vec<u8> {
        codec::encode(self)
    }

    /// A string by index; an index outside the table gives an empty one.
    pub fn str(&self, id: StrId) -> &[u8] {
        self.strings.get(id as usize).map_or(&[], |s| &s[..])
    }

    /// A string for display (non-UTF-8 is replaced).
    pub fn text(&self, id: StrId) -> String {
        String::from_utf8_lossy(self.str(id)).into_owned()
    }

    /// Names of user flags set in `bits`.
    pub fn flag_names(&self, bits: u32) -> Vec<String> {
        self.user_flags
            .iter()
            .filter(|f| f.bit < 32 && bits >> f.bit & 1 == 1)
            .map(|f| self.text(f.name))
            .collect()
    }

    /// Every string index in the file (except the table itself).
    pub fn for_each_str_id(&mut self, mut f: impl FnMut(&mut StrId)) {
        fn func(x: &mut Function, f: &mut dyn FnMut(&mut StrId)) {
            f(&mut x.ret);
            f(&mut x.doc);
            for (a, b) in x.params.iter_mut().chain(x.locals.iter_mut()) {
                f(a);
                f(b);
            }
            for i in &mut x.code {
                for d in &mut i.args {
                    if let Data::Ident(s) | Data::Str(s) = d {
                        f(s);
                    }
                }
            }
        }
        let f = &mut f as &mut dyn FnMut(&mut StrId);
        if let Some(d) = &mut self.debug {
            for x in &mut d.functions {
                f(&mut x.object);
                f(&mut x.state);
                f(&mut x.function);
            }
        }
        for u in &mut self.user_flags {
            f(&mut u.name);
        }
        for o in &mut self.objects {
            f(&mut o.name);
            f(&mut o.parent);
            f(&mut o.doc);
            f(&mut o.auto_state);
            for v in &mut o.variables {
                f(&mut v.name);
                f(&mut v.ty);
                if let Data::Ident(s) | Data::Str(s) = &mut v.value {
                    f(s);
                }
            }
            for p in &mut o.properties {
                f(&mut p.name);
                f(&mut p.ty);
                f(&mut p.doc);
                if let Some(a) = &mut p.auto_var {
                    f(a);
                }
                for x in p.read.iter_mut().chain(p.write.iter_mut()) {
                    func(x, f);
                }
            }
            for s in &mut o.states {
                f(&mut s.name);
                for (n, x) in &mut s.functions {
                    f(n);
                    func(x, f);
                }
            }
        }
    }

    /// The string table in ascending byte order, indices rewritten. PapyrusCompiler's string order differs from
    /// run to run (docs/formats/papyrus.md#компиляция): this way two PEX files of one source
    /// can be compared.
    pub fn sort_strings(&mut self) {
        let mut order: Vec<usize> = (0..self.strings.len()).collect();
        order.sort_by(|&a, &b| self.strings[a].cmp(&self.strings[b]));
        let mut new_id = vec![0 as StrId; self.strings.len()];
        for (new, &old) in order.iter().enumerate() {
            new_id[old] = new as StrId;
        }
        self.strings = order.iter().map(|&i| self.strings[i].clone()).collect();
        self.for_each_str_id(|s| {
            if let Some(&n) = new_id.get(*s as usize) {
                *s = n;
            }
        });
    }

    /// A form for comparison: strings in ascending order ([`Pex::sort_strings`]), user flags,
    /// variables, properties, states, functions and debug info by name. PapyrusCompiler lays them out in a different
    /// order
    /// from run to run; the order does not affect the meaning ⚠ (except possibly the order of properties in the CK
    /// window, not checked).
    pub fn canonicalize(&mut self) {
        self.sort_strings();
        self.user_flags.sort_by_key(|f| (f.name, f.bit));
        if let Some(d) = &mut self.debug {
            d.functions
                .sort_by_key(|f| (f.object, f.state, f.function, f.kind));
        }
        for o in &mut self.objects {
            o.variables.sort_by_key(|v| v.name);
            o.properties.sort_by_key(|p| p.name);
            o.states.sort_by_key(|s| s.name);
            for s in &mut o.states {
                s.functions.sort_by_key(|f| f.0);
            }
        }
    }
}
