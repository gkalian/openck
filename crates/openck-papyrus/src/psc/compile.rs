//! Compilation to PEX. Instruction layout, temporary variables and debug lines are as in PapyrusCompiler without `-op`
//! (docs/formats/papyrus.md#свой-компилятор).

use openck_lang::pick;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use crate::pex::{
    Data, DebugFunction, DebugInfo, Function as PexFunction, Instruction, OPCODES, Object, Pex, Property as PexProperty, State as PexState, StrId,
    UserFlag, Variable as PexVariable,
};

use crate::psc::ast::*;
use crate::psc::library::{Library, Source};
use crate::psc::optimize::{self, Const, Lit};
use crate::psc::{Error, Kind, Type, check};

/// File signatures. Time and names do not affect how the script works.
#[derive(Clone, Debug, Default)]
pub struct Stamp {
    pub compiled: u64,
    pub modified: u64,
    pub user: String,
    pub machine: String,
}

/// Build a script. Errors are as in [`check`] (without warnings).
pub fn compile(lib: &Library, name: &str, stamp: &Stamp) -> Result<Pex, Vec<Error>> {
    compile_with(lib, name, stamp, false)
}

/// Build a script; `optimize` is like PapyrusCompiler's `-op` switch: constant folding and no unused variables.
/// Folding errors (division by zero, a string that is not a number) are build errors, as in the compiler.
pub fn compile_with(lib: &Library, name: &str, stamp: &Stamp, optimize: bool) -> Result<Pex, Vec<Error>> {
    let errors: Vec<Error> = check(lib, name).errors.into_iter().filter(|e| !e.warning).collect();
    if !errors.is_empty() {
        return Err(errors);
    }
    let src = lib.get(name).ok_or_else(|| vec![Error::new(Kind::MissingScript, Span::default(), pick("no script",
        "нет скрипта"))])?;
    let mut starts = vec![0u32];
    for (i, b) in src.text.iter().enumerate() {
        if *b == b'\n' || (*b == b'\r' && src.text.get(i + 1) != Some(&b'\n')) {
            starts.push(i as u32 + 1);
        }
    }
    let key = name.to_ascii_lowercase();
    let mut g = Gen {
        lib,
        chain: lib.chain(&key),
        name: key,
        src: src.clone(),
        starts,
        strings: Strings::default(),
        temps: 0,
        f: Fn_::default(),
        too_big: None,
        opt: optimize,
        consts: HashMap::new(),
        lits: 0,
        errors: Vec::new(),
    };
    let pex = g.script(stamp);
    let mut errors = std::mem::take(&mut g.errors);
    errors.extend(g.too_big);
    match errors.is_empty() {
        true => Ok(pex),
        false => Err(errors),
    }
}

/// The string table: strings equal case-insensitively are one, spelled like the first one (the compiler does the same).
#[derive(Default)]
struct Strings {
    list: Vec<Vec<u8>>,
    by: HashMap<Vec<u8>, StrId>,
}

impl Strings {
    fn id(&mut self, s: &[u8]) -> StrId {
        let k = s.to_ascii_lowercase();
        if let Some(i) = self.by.get(&k) {
            return *i;
        }
        let i = self.list.len() as StrId;
        self.list.push(s.to_vec());
        self.by.insert(k, i);
        i
    }
}

/// An expression value: where instructions should look.
#[derive(Clone, Debug, PartialEq)]
enum Val {
    None,
    Id(String),
    Str(Vec<u8>),
    Int(i32),
    Float(f32),
    Bool(bool),
}

/// A value of the needed type and what it was converted from.
#[derive(Clone)]
struct Made {
    v: Val,
    was: Option<Val>,
}

#[derive(Clone)]
struct Op {
    op: u8,
    args: Vec<Val>,
    line: u16,
}

/// A block: first its temporary variables, then the declared ones and those in nested blocks, in order.
#[derive(Default)]
struct Block {
    temps: Vec<(String, Type)>,
    locals: Vec<(String, Type)>,
    names: HashMap<String, (String, Type)>,
}

#[derive(Default)]
struct Fn_ {
    code: Vec<Op>,
    open: Vec<Block>,
    /// Variables of a closed function.
    done: Vec<(String, Type)>,
    free: HashMap<String, VecDeque<String>>,
    types: HashMap<String, String>,
    none: bool,
    used: HashMap<String, usize>,
    mangled: usize,
    ret: Option<Type>,
    global: bool,
    line: u16,
}

struct Gen<'a> {
    lib: &'a Library,
    name: String,
    src: Arc<Source>,
    chain: Vec<Arc<Source>>,
    starts: Vec<u32>,
    strings: Strings,
    temps: usize,
    f: Fn_,
    too_big: Option<Error>,
    /// `-op`.
    opt: bool,
    /// With `-op`, constants instead of instructions. The key is a temporary variable with a folded value or a literal
    /// name
    /// (starting with [`LIT`]); when the instruction is emitted, reading such a name is replaced with the constant.
    consts: HashMap<String, Const>,
    lits: usize,
    errors: Vec<Error>,
}

/// The prefix of a literal name with `-op`; it does not end up in the PEX.
const LIT: char = '\u{1}';

/// The index of the argument the instruction writes to.
fn dest(op: &str) -> Option<usize> {
    match op {
        "propget" | "callmethod" | "callstatic" => Some(2),
        "callparent" | "array_findelement" | "array_rfindelement" => Some(1),
        "jmp" | "jmpt" | "jmpf" | "return" | "propset" | "array_setelement" | "nop" => None,
        _ => Some(0),
    }
}

fn to_val(c: &Const) -> Val {
    match &c.lit {
        Lit::None => Val::None,
        Lit::Int(i) => Val::Int(*i),
        Lit::Float(f) => Val::Float(*f),
        Lit::Bool(b) => Val::Bool(*b),
        Lit::Str(s) => Val::Str(unescape(format!("\"{s}\"").as_bytes())),
    }
}

fn op(name: &str) -> u8 {
    OPCODES.iter().position(|o| o.0 == name).unwrap_or(0) as u8
}

fn id(s: &str) -> Val {
    Val::Id(s.into())
}

impl Gen<'_> {
    fn line_of(&self, s: Span) -> u16 {
        self.starts.partition_point(|x| *x <= s.from).min(usize::from(u16::MAX)) as u16
    }

    fn doc(&self, d: Option<Span>) -> Vec<u8> {
        let Some(d) = d else { return Vec::new() };
        let t = &self.src.text[d.from as usize..d.to as usize];
        let t = t.strip_prefix(b"{").unwrap_or(t);
        let t = t.strip_suffix(b"}").unwrap_or(t);
        // Line endings as in the compiler's .NET TextReader.
        utf8(t).replace("\r\n", "\n").trim().as_bytes().to_vec()
    }

    fn ty(&self, t: &TypeName) -> Type {
        let b = match &*t.name.key() {
            "int" => Type::Int,
            "float" => Type::Float,
            "bool" => Type::Bool,
            "string" => Type::Str,
            n => Type::Object(n.into()),
        };
        if t.array { Type::Array(Box::new(b)) } else { b }
    }

    fn type_id(&mut self, t: &Type) -> StrId {
        let s = match t {
            Type::Void | Type::None | Type::Unknown => "None".to_string(),
            Type::Bool => "Bool".into(),
            Type::Int => "Int".into(),
            Type::Float => "Float".into(),
            Type::Str => "String".into(),
            t => t.to_string(),
        };
        self.strings.id(s.as_bytes())
    }

    fn data(&mut self, v: &Val) -> Data {
        match v {
            Val::None => Data::None,
            Val::Id(s) => Data::Ident(self.strings.id(s.as_bytes())),
            Val::Str(s) => Data::Str(self.strings.id(s)),
            Val::Int(i) => Data::Int(*i),
            Val::Float(f) => Data::Float(*f),
            Val::Bool(b) => Data::Bool(u8::from(*b)),
        }
    }

    fn flags(&self, f: &[Name]) -> u32 {
        f.iter().map(|f| match &*f.key() { "hidden" => 1, "conditional" => 2, _ => 0 }).fold(0, |a, b| a | b)
    }

    /// The constant of an initial value.
    fn constant(&self, e: Option<&Expr>) -> Val {
        match e.map(|e| &e.kind) {
            Some(ExprKind::Unary(_, x)) => match self.constant(Some(x)) {
                Val::Int(i) => Val::Int(i.wrapping_neg()),
                Val::Float(f) => Val::Float(-f),
                v => v,
            },
            Some(_) => self.literal(e.unwrap()).map_or(Val::None, |x| x.0),
            None => Val::None,
        }
    }

    fn literal(&self, e: &Expr) -> Option<(Val, Type)> {
        Some(match &e.kind {
            ExprKind::None => (Val::None, Type::None),
            ExprKind::Bool(b) => (Val::Bool(*b), Type::Bool),
            ExprKind::Int(s) => (Val::Int(integer(s)), Type::Int),
            ExprKind::Float(s) => (Val::Float(s.parse().unwrap_or(0.0)), Type::Float),
            ExprKind::Str => {
                let t = &self.src_of(e)[..];
                (Val::Str(unescape(t)), Type::Str)
            }
            _ => return None,
        })
    }

    fn src_of(&self, e: &Expr) -> Vec<u8> {
        self.src.text[e.span.from as usize..e.span.to as usize].to_vec()
    }

    fn script(&mut self, stamp: &Stamp) -> Pex {
        let src = self.src.clone();
        let s = &src.script;
        let mut order: Vec<&Function> = s.functions.iter().chain(s.states.iter().flat_map(|x| &x.functions)).collect();
        order.extend(s.properties.iter().flat_map(|p| p.get.iter().chain(&p.set)));
        order.sort_by_key(|f| f.name.span);
        let mut built: HashMap<Span, (PexFunction, Vec<u16>)> = HashMap::new();
        let name = self.strings.id(s.name.text.as_bytes());
        let parent = self.strings.id(s.parent.as_ref().map_or("", |p| &p.text).as_bytes());
        let doc = self.doc(s.doc);
        let doc = self.strings.id(&doc);
        let user_flags = self.flags(&s.flags);
        let auto = s.states.iter().find(|x| x.auto).map_or(String::new(), |x| x.name.text.clone());
        let auto_state = self.strings.id(auto.as_bytes());
        let mut variables = Vec::new();
        for v in &s.variables {
            let ty = self.ty(&v.ty);
            let value = self.constant(v.value.as_ref());
            variables.push(PexVariable { name: self.strings.id(v.name.text.as_bytes()), ty: self.type_id(&ty), user_flags: self.flags(&v.flags), value: self.data(&value) });
        }
        for f in order {
            let x = self.function(f);
            built.insert(f.name.span, x);
        }
        let mut debug = Vec::new();
        let mut properties = Vec::new();
        for p in &s.properties {
            let ty = self.ty(&p.ty);
            let value = self.constant(p.value.as_ref());
            let pname = self.strings.id(p.name.text.as_bytes());
            let flags = self.flags(&p.flags);
            let doc = self.doc(p.doc);
            let mut out = PexProperty { name: pname, ty: self.type_id(&ty), doc: self.strings.id(&doc), user_flags: flags & !2, flags: 0, auto_var: None, read: None, write: None };
            match p.auto {
                Auto::Auto => {
                    let var = self.strings.id(format!("::{}_var", p.name.text).as_bytes());
                    variables.push(PexVariable { name: var, ty: out.ty, user_flags: flags & 2, value: self.data(&value) });
                    out.flags = 7;
                    out.auto_var = Some(var);
                }
                Auto::ReadOnly => {
                    out.flags = 1;
                    let v = self.data(&value);
                    let empty = self.strings.id(b"");
                    let code = vec![Instruction { op: op("return"), args: vec![v] }];
                    out.read = Some(PexFunction { ret: out.ty, doc: empty, user_flags: 0, flags: 0, params: vec![], locals: vec![], code });
                    debug.push(DebugFunction { object: name, state: empty, function: pname, kind: 1, lines: vec![self.line_of(p.name.span)] });
                }
                Auto::No => {
                    for (f, kind) in [(&p.get, 1), (&p.set, 2)] {
                        let Some(f) = f else { continue };
                        let Some((x, lines)) = built.remove(&f.name.span) else { continue };
                        out.flags |= kind;
                        match kind {
                            1 => out.read = Some(x),
                            _ => out.write = Some(x),
                        }
                        let state = self.strings.id(b"");
                        debug.push(DebugFunction { object: name, state, function: pname, kind, lines });
                    }
                }
            }
            properties.push(out);
        }
        let root = s.parent.is_none();
        let mut states = Vec::new();
        let mut all: Vec<(String, bool, Vec<&Function>)> = vec![(String::new(), true, s.functions.iter().collect())];
        for st in &s.states {
            // A state with the same name: functions are combined.
            match all.iter_mut().find(|x| x.0.eq_ignore_ascii_case(&st.name.text)) {
                Some(x) => x.2.extend(&st.functions),
                None => all.push((st.name.text.clone(), false, st.functions.iter().collect())),
            }
        }
        for (st, default, list) in all {
            let state = self.strings.id(st.as_bytes());
            let mut functions = Vec::new();
            for f in list {
                let Some((x, lines)) = built.remove(&f.name.span) else { continue };
                let n = self.strings.id(f.name.text.as_bytes());
                functions.push((n, x));
                debug.push(DebugFunction { object: name, state, function: n, kind: 0, lines });
            }
            if default {
                for (n, f) in self.builtin(root) {
                    debug.push(DebugFunction { object: name, state, function: n, kind: 0, lines: vec![0; f.code.len()] });
                    functions.push((n, f));
                }
            }
            states.push(PexState { name: state, functions });
        }
        let user = vec![UserFlag { name: self.strings.id(b"hidden"), bit: 0 }, UserFlag { name: self.strings.id(b"conditional"), bit: 1 }];
        let file = self.src.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if self.strings.list.len() > usize::from(u16::MAX) {
            self.too_big = Some(Error::new(Kind::Other, s.name.span, pick("the script has more than 65,535 strings in its table",
                "в скрипте больше 65 535 строк таблицы")));
        }
        Pex {
            major: 3,
            minor: 2,
            game: 1,
            compiled: stamp.compiled,
            source: file.into_bytes(),
            user: stamp.user.clone().into_bytes(),
            machine: stamp.machine.clone().into_bytes(),
            strings: std::mem::take(&mut self.strings.list),
            has_debug: 1,
            debug: Some(DebugInfo { modified: stamp.modified, functions: debug }),
            user_flags: user,
            objects: vec![Object { name, size: 0, parent, doc, user_flags, auto_state, variables, properties, states }],
        }
    }

    /// Functions not in the source: `GetState`, `GotoState`, and for a root script the state events.
    fn builtin(&mut self, root: bool) -> Vec<(StrId, PexFunction)> {
        let mut i = |s: &str| self.strings.id(s.as_bytes());
        let (none, string, empty, var) = (i("None"), i("String"), i(""), i("::NoneVar"));
        let call = |f: StrId, me: StrId| Instruction { op: op("callmethod"), args: vec![Data::Ident(f), Data::Ident(me), Data::Ident(var), Data::Int(0)] };
        let (state, me, new) = (i("::State"), i("self"), i("newState"));
        let (end, begin) = (i("onEndState"), i("onBeginState"));
        let base = PexFunction { ret: none, doc: empty, user_flags: 0, flags: 0, params: vec![], locals: vec![], code: vec![] };
        let mut v = vec![
            (
                i("GetState"),
                PexFunction { ret: string, doc: i("Function that returns the current state"), code: vec![Instruction { op: op("return"), args: vec![Data::Ident(state)] }], ..base.clone() },
            ),
            (
                i("GotoState"),
                PexFunction {
                    doc: i("Function that switches this object to the specified state"),
                    params: vec![(new, string)],
                    locals: vec![(var, none)],
                    code: vec![call(end, me), Instruction { op: op("assign"), args: vec![Data::Ident(state), Data::Ident(new)] }, call(begin, me)],
                    ..base.clone()
                },
            ),
        ];
        if root {
            let doc_b = i("Event received when this state is switched to");
            let doc_e = i("Event received when this state is switched away from");
            v.push((begin, PexFunction { doc: doc_b, ..base.clone() }));
            v.push((end, PexFunction { doc: doc_e, ..base }));
        }
        v
    }

    fn function(&mut self, f: &Function) -> (PexFunction, Vec<u16>) {
        self.f = Fn_ { mangled: self.f.mangled, ret: f.ret.as_ref().map(|t| self.ty(t)), global: f.global, ..Fn_::default() };
        let ret = self.f.ret.clone().unwrap_or(Type::Void);
        let mut params = Vec::new();
        self.open();
        for p in &f.params {
            let t = self.ty(&p.ty);
            params.push((self.strings.id(p.name.text.as_bytes()), self.type_id(&t)));
            self.f.used.insert(p.name.key(), 0);
            self.f.open[0].names.insert(p.name.key(), (p.name.text.clone(), t));
        }
        self.consts.clear();
        self.stmts(&f.body);
        self.close();
        let mut done = std::mem::take(&mut self.f.done);
        if self.opt {
            // Variables not used in the code are dropped: both temporary ones and those declared without a value.
            // Names of properties, functions and scripts in instructions are not variables.
            let names = |o: &Op| -> &[usize] {
                match OPCODES[usize::from(o.op)].0 {
                    "propget" | "propset" | "callmethod" | "callparent" => &[0],
                    "callstatic" => &[0, 1],
                    _ => &[],
                }
            };
            let seen: std::collections::HashSet<&str> = self
                .f
                .code
                .iter()
                .flat_map(|o| o.args.iter().enumerate().filter(move |(i, _)| !names(o).contains(i)).map(|x| x.1))
                .filter_map(|a| if let Val::Id(n) = a { Some(n.as_str()) } else { None })
                .collect();
            debug_assert!(!seen.iter().any(|n| n.starts_with(LIT)), "литерал не подставлен");
            done.retain(|(n, _)| seen.contains(n.as_str()));
            self.consts.clear();
        }
        let mut locals = Vec::new();
        for (n, t) in &done {
            locals.push((self.strings.id(n.as_bytes()), self.type_id(t)));
        }
        let ops = std::mem::take(&mut self.f.code);
        let lines = ops.iter().map(|o| o.line).collect();
        let code: Vec<Instruction> = ops.iter().map(|o| Instruction { op: o.op, args: o.args.iter().map(|a| self.data(a)).collect() }).collect();
        if code.len() > usize::from(u16::MAX) || locals.len() > usize::from(u16::MAX) {
            self.too_big = Some(Error::new(Kind::Other, f.name.span, pick("the function is too large",
                "функция слишком велика")));
        }
        let doc = self.doc(f.doc);
        let flags = u8::from(f.global) | (u8::from(f.native) << 1);
        let x = PexFunction { ret: self.type_id(&ret), doc: self.strings.id(&doc), user_flags: self.flags(&f.flags), flags, params, locals, code };
        (x, lines)
    }

    fn open(&mut self) {
        self.f.open.push(Block::default());
    }

    fn close(&mut self) {
        if let Some(b) = self.f.open.pop() {
            let all = b.temps.into_iter().chain(b.locals);
            match self.f.open.last_mut() {
                Some(p) => p.locals.extend(all),
                None => self.f.done.extend(all),
            }
        }
    }

    fn emit(&mut self, name: &str, mut args: Vec<Val>) -> usize {
        if self.opt {
            // Reads first (the result's place may coincide with a variable that was read), then the write.
            let d = dest(name);
            for (i, a) in args.iter_mut().enumerate() {
                if Some(i) != d
                    && let Val::Id(n) = a
                    && let Some(c) = self.consts.remove(n.as_str())
                {
                    // The compiler's assembler cannot read a float with an exponent or infinity: the build fails.
                    if let Lit::Float(_) = c.lit
                        && c.text.contains(['E', 'I', 'N'])
                    {
                        let e = format!("Unknown assembly argument: {}", c.text);
                        self.fold_error(&e);
                    }
                    *a = to_val(&c);
                }
            }
            if let Some(Val::Id(n)) = d.and_then(|i| args.get(i)) {
                self.consts.remove(n.as_str());
            }
        }
        let line = self.f.line;
        self.f.code.push(Op { op: op(name), args, line });
        self.f.code.len() - 1
    }

    fn temp(&mut self, t: &Type) -> String {
        let key = t.to_string();
        if let Some(n) = self.f.free.get_mut(&key).and_then(VecDeque::pop_front) {
            return n;
        }
        let n = format!("::temp{}", self.temps);
        self.temps += 1;
        self.f.types.insert(n.clone(), key);
        if let Some(b) = self.f.open.last_mut() {
            b.temps.push((n.clone(), t.clone()));
        }
        n
    }

    /// A place for the value being written. The object and index code (`later`) runs after it and must not overwrite
    /// it:
    /// PapyrusCompiler does not check this and for `a[-(x as Int)] = f()` writes garbage into the array.
    fn slot(&mut self, t: &Type, later: &[Op]) -> String {
        let key = t.to_string();
        let busy = |n: &String| later.iter().any(|o| o.args.iter().any(|a| matches!(a, Val::Id(x) if x == n)));
        let q = self.f.free.entry(key).or_default();
        if let Some(n) = q.iter().position(|n| !busy(n)).and_then(|i| q.remove(i)) {
            return n;
        }
        // No free and unused ones: a new one.
        let held = std::mem::take(q);
        let n = self.temp(t);
        self.f.free.insert(t.to_string(), held);
        n
    }

    fn release(&mut self, v: &Val) {
        if let Val::Id(n) = v
            && let Some(t) = self.f.types.get(n)
        {
            let q = self.f.free.entry(t.clone()).or_default();
            if !q.contains(n) {
                q.push_back(n.clone());
            }
        }
    }

    fn none_var(&mut self) -> String {
        if !self.f.none {
            self.f.none = true;
            if let Some(b) = self.f.open.last_mut() {
                b.temps.push(("::NoneVar".into(), Type::None));
            }
        }
        "::NoneVar".into()
    }

    /// Implicit conversion: another type goes through a temporary variable. The source value stays taken until
    /// the result is used: [`Gen::done`] frees it.
    fn cast(&mut self, v: Val, from: &Type, to: &Type) -> Made {
        if from == to || *to == Type::Unknown || (*from == Type::None && *to == Type::Void) {
            return Made { v, was: None };
        }
        let t = self.temp(to);
        if !self.fold_cast(&v, to, &t) {
            self.emit("cast", vec![id(&t), v.clone()]);
        }
        Made { v: Val::Id(t), was: Some(v) }
    }

    /// A value's constant with `-op`.
    fn konst(&self, v: &Val) -> Option<Const> {
        match v {
            Val::Id(n) if self.opt => self.consts.get(n).cloned(),
            _ => None,
        }
    }

    /// Store the folded value in `to` instead of an instruction; the values of `from` are no longer needed.
    fn put(&mut self, to: &str, c: Const, from: &[&Val]) {
        for v in from {
            if let Val::Id(n) = v {
                self.consts.remove(n);
            }
        }
        self.consts.insert(to.to_string(), c);
    }

    fn fold_error(&mut self, e: &str) {
        let at = self.starts.get(usize::from(self.f.line).saturating_sub(1)).copied().unwrap_or(0);
        self.errors.push(Error::new(Kind::Other, Span { from: at, to: at }, e));
    }

    /// Converting a constant with `-op`: `true` means folded, there will be no instruction.
    fn fold_cast(&mut self, v: &Val, to: &Type, t: &str) -> bool {
        let Some(c) = self.konst(v) else { return false };
        let Some(r) = optimize::cast(&c, to) else { return false };
        let c = r.unwrap_or_else(|e| {
            self.fold_error(e);
            Const::int(0)
        });
        self.put(t, c, &[v]);
        true
    }

    /// Free what was used: converted values first, then the rest, in order.
    fn done(&mut self, all: &[&Made]) {
        all.iter().filter(|m| m.was.is_some()).for_each(|m| self.release(&m.v));
        all.iter().for_each(|m| self.release(m.was.as_ref().unwrap_or(&m.v)));
    }

    fn stmts(&mut self, b: &[Stmt]) {
        for s in b {
            self.f.line = self.line_of(s.span);
            self.stmt(s);
        }
    }

    fn scoped(&mut self, b: &[Stmt]) {
        self.open();
        self.stmts(b);
        self.close();
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Local(v) => {
                let t = self.ty(&v.ty);
                let name = self.declare(&v.name, t.clone());
                if let Some(e) = &v.value {
                    let (x, from) = self.expr(e);
                    let x = self.cast(x, &from, &t);
                    self.f.line = self.line_of(s.span);
                    self.emit("assign", vec![id(&name), x.v.clone()]);
                    self.done(&[&x]);
                }
            }
            StmtKind::Assign { to, op, value } => self.assign(to, op, value),
            StmtKind::Return(e) => {
                let mut cast = false;
                let v = match (e, self.f.ret.clone()) {
                    (None, _) => Val::None,
                    (Some(e), None) => self.expr(e).0,
                    (Some(e), Some(t)) => {
                        let (v, from) = self.expr(e);
                        let m = self.cast(v, &from, &t);
                        cast = m.was.is_some();
                        m.v
                    }
                };
                self.f.line = self.line_of(s.span);
                self.emit("return", vec![v.clone()]);
                // A converted value is freed, the rest stays taken: the compiler does the same.
                if cast {
                    self.release(&v);
                }
            }
            StmtKind::If { branches, other } => {
                let mut ends = Vec::new();
                let mut held = None;
                for (c, b, word) in branches {
                    self.f.line = self.line_of(*word);
                    let at = self.f.line;
                    let (v, _) = self.expr(c);
                    self.f.line = at;
                    let j = self.emit("jmpf", vec![v.clone(), Val::Int(0)]);
                    self.scoped(b);
                    // An If condition is taken until EndIf, an ElseIf condition until the end of its branch.
                    match held {
                        None => held = Some(v),
                        Some(_) => self.release(&v),
                    }
                    ends.push(self.jump());
                    self.land(j);
                }
                if !other.is_empty() {
                    self.scoped(other);
                }
                ends.into_iter().for_each(|j| self.land(j));
                held.iter().for_each(|v| self.release(v));
            }
            StmtKind::While { cond, body } => {
                let start = self.f.code.len();
                let (v, _) = self.expr(cond);
                self.f.line = self.line_of(s.span);
                let j = self.emit("jmpf", vec![v.clone(), Val::Int(0)]);
                self.scoped(body);
                let back = self.jump();
                self.f.code[back].args[0] = Val::Int(start as i32 - back as i32);
                self.land(j);
                self.release(&v);
            }
            StmtKind::Expr(e) => {
                let (v, _) = self.expr(e);
                self.release(&v);
            }
        }
    }

    /// An unconditional jump; the line is that of the last instruction.
    fn jump(&mut self) -> usize {
        self.f.line = self.f.code.last().map_or(self.f.line, |o| o.line);
        self.emit("jmp", vec![Val::Int(0)])
    }

    fn land(&mut self, j: usize) {
        let d = Val::Int(self.f.code.len() as i32 - j as i32);
        if let Some(a) = self.f.code[j].args.last_mut() {
            *a = d;
        }
    }

    fn declare(&mut self, n: &Name, t: Type) -> String {
        let k = n.key();
        let name = match self.f.used.get(&k) {
            None => n.text.clone(),
            Some(_) => {
                self.f.mangled += 1;
                format!("::mangled_{}_{}", n.text, self.f.mangled - 1)
            }
        };
        self.f.used.insert(k.clone(), 0);
        if let Some(b) = self.f.open.last_mut() {
            b.locals.push((name.clone(), t.clone()));
            b.names.insert(k, (name.clone(), t));
        }
        name
    }

    fn local(&self, n: &Name) -> Option<(String, Type)> {
        let k = n.key();
        self.f.open.iter().rev().find_map(|b| b.names.get(&k)).cloned()
    }

    fn property(&self, script: &str, key: &str) -> Option<(Property, Arc<Source>)> {
        let chain = if script == self.name { self.chain.clone() } else { self.lib.chain(script) };
        chain.into_iter().find_map(|s| s.script.properties.iter().find(|p| p.name.key() == key).cloned().map(|p| (p, s.clone())))
    }

    fn find(&self, script: &str, key: &str) -> Option<(Arc<Source>, usize)> {
        let chain = if script == self.name { self.chain.clone() } else { self.lib.chain(script) };
        chain.into_iter().find_map(|s| s.script.functions.iter().position(|f| f.name.text.eq_ignore_ascii_case(key)).map(|i| (s.clone(), i)))
    }

    /// A name without a dot: a local, a script variable or a property; `bool` means access via `propget`/`propset`.
    fn name(&self, n: &Name) -> Option<(String, Type, bool)> {
        let key = n.key();
        // A property, its own or an ancestor's, takes precedence over a parameter and a variable of the same name.
        let above = !self.f.global && self.chain.iter().any(|s| s.script.properties.iter().any(|p| p.name.key() == key));
        if !above && let Some((v, t)) = self.local(n) {
            return Some((v, t, false));
        }
        if !above && let Some(v) = self.src.script.variables.iter().find(|v| v.name.key() == key) {
            return Some((v.name.text.clone(), self.ty(&v.ty), false));
        }
        let (p, home) = self.property(&self.name, &key)?;
        let _ = home;
        let t = self.ty(&p.ty);
        // An auto property, including an inherited one, is accessed directly through the variable.
        Some(match p.auto == Auto::Auto {
            true => (format!("::{}_var", p.name.text), t, false),
            false => (n.text.clone(), t, true),
        })
    }

    fn assign(&mut self, to: &Expr, o: &str, value: &Expr) {
        let compound = o != "=";
        match &to.kind {
            ExprKind::Ident(n) => {
                let Some((v, t, prop)) = self.name(n) else { return };
                if prop {
                    let from = self.f.code.len();
                    return self.set_property(id("self"), n, &t, o, value, from);
                }
                let (x, from) = match compound {
                    false => self.expr(value),
                    true => {
                        let (b, bt) = self.expr(value);
                        self.arithmetic(&o[..1], (Val::Id(v.clone()), t.clone()), (b, bt))
                    }
                };
                let x = self.cast(x, &from, &t);
                self.emit("assign", vec![Val::Id(v), x.v.clone()]);
                self.done(&[&x]);
            }
            ExprKind::Member(obj, n) => {
                let from = self.f.code.len();
                let (x, t) = self.expr(obj);
                let Type::Object(s) = &t else { return };
                let Some((p, _)) = self.property(s, &n.key()) else { return };
                let pt = self.ty(&p.ty);
                self.set_property(x, n, &pt, o, value, from);
            }
            ExprKind::Index(a, i) => {
                let from = self.f.code.len();
                let (x, t) = self.expr(a);
                let Type::Array(el) = t else { return };
                let (k, kt) = self.expr(i);
                let k = self.cast(k, &kt, &Type::Int);
                let place = self.f.code.split_off(from);
                let slot = self.slot(&el, &place);
                let (v, vt) = self.expr(value);
                let v = self.cast(v, &vt, &el);
                self.emit("assign", vec![id(&slot), v.v.clone()]);
                self.f.code.extend(place);
                self.emit("array_setelement", vec![x.clone(), k.v.clone(), id(&slot)]);
                let slot = Made { v: id(&slot), was: None };
                self.done(&[&slot, &v, &Made { v: x, was: None }, &k]);
            }
            _ => {}
        }
    }

    /// The object code (with `start`) runs after the value, though it takes temporary variables earlier.
    fn set_property(&mut self, obj: Val, n: &Name, t: &Type, o: &str, value: &Expr, start: usize) {
        // The object code will run after the value anyway: its variable is already free.
        self.release(&obj);
        let object = self.f.code.split_off(start);
        let slot = self.slot(t, &object);
        self.f.code.extend(object);
        let again: Vec<Op>;
        let (x, from) = if o == "=" {
            let object = self.f.code.split_off(start);
            let x = self.expr(value);
            let x = self.cast(x.0, &x.1, t);
            self.emit("assign", vec![id(&slot), x.v.clone()]);
            self.f.code.extend(object);
            self.emit("propset", vec![id(&n.text), obj.clone(), id(&slot)]);
            let slot = Made { v: id(&slot), was: None };
            self.done(&[&slot, &x]);
            return;
        } else {
            // The object is evaluated twice: for reading and for writing.
            again = self.f.code[start..].to_vec();
            let g = self.temp(t);
            self.emit("propget", vec![id(&n.text), obj.clone(), id(&g)]);
            let b = self.expr(value);
            self.arithmetic(&o[..1], (Val::Id(g), t.clone()), b)
        };
        let x = self.cast(x, &from, t);
        self.emit("assign", vec![id(&slot), x.v.clone()]);
        self.f.code.extend(again);
        self.emit("propset", vec![id(&n.text), obj.clone(), id(&slot)]);
        let slot = Made { v: id(&slot), was: None };
        self.done(&[&slot, &x]);
    }

    fn arithmetic(&mut self, o: &str, a: (Val, Type), b: (Val, Type)) -> (Val, Type) {
        let t = match (&a.1, &b.1) {
            (Type::Str, _) | (_, Type::Str) => Type::Str,
            (Type::Float, _) | (_, Type::Float) => Type::Float,
            _ => Type::Int,
        };
        let x = self.cast(a.0, &a.1, &t);
        let y = self.cast(b.0, &b.1, &t);
        self.done(&[&x, &y]);
        let r = self.temp(&t);
        if let (Some(p), Some(q)) = (self.konst(&x.v), self.konst(&y.v))
            && let Some(c) = optimize::arithmetic(o, &p, &q)
        {
            let c = c.unwrap_or_else(|e| {
                self.fold_error(e);
                Const::int(0)
            });
            self.put(&r, c, &[&x.v, &y.v]);
            return (Val::Id(r), t);
        }
        let name = match (o, &t) {
            ("+", Type::Str) => "strcat",
            ("+", Type::Int) => "iadd",
            ("+", _) => "fadd",
            ("-", Type::Int) => "isub",
            ("-", _) => "fsub",
            ("*", Type::Int) => "imul",
            ("*", _) => "fmul",
            ("/", Type::Int) => "idiv",
            ("/", _) => "fdiv",
            _ => "imod",
        };
        self.emit(name, vec![id(&r), x.v, y.v]);
        (Val::Id(r), t)
    }

    fn is_child(&self, a: &str, b: &str) -> bool {
        self.lib.chain(a).iter().any(|s| s.script.name.key() == b)
    }

    /// The common type of a comparison.
    fn common(&self, a: &Type, b: &Type) -> Type {
        use Type::*;
        match (a, b) {
            _ if a == b => a.clone(),
            (Str, _) | (_, Str) => Str,
            (Bool, _) | (_, Bool) => Bool,
            (Float, _) | (_, Float) => Float,
            (None | Void, x) | (x, None | Void) => x.clone(),
            (Object(x), Object(y)) if self.is_child(y, x) => a.clone(),
            _ => b.clone(),
        }
    }

    fn expr(&mut self, e: &Expr) -> (Val, Type) {
        if let Some(x) = self.literal(e) {
            if !self.opt {
                return x;
            }
            // With `-op` a literal is a constant with its own text: converting to a string takes the text as is.
            let raw = utf8(&self.src_of(e));
            let (lit, text) = match (&x.0, &e.kind) {
                (Val::Str(_), _) => {
                    let inner = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(&raw).to_string();
                    (Lit::Str(inner.clone()), inner)
                }
                (Val::Int(i), ExprKind::Int(s)) if s.len() > 1 && s.as_bytes()[1] | 32 == b'x' => (Lit::Int(*i), i.to_string()),
                (Val::Int(i), _) => (Lit::Int(*i), raw),
                (Val::Float(f), _) => (Lit::Float(*f), raw),
                (Val::Bool(b), _) => (Lit::Bool(*b), raw),
                _ => (Lit::None, raw),
            };
            let key = format!("{LIT}{}", self.lits);
            self.lits += 1;
            self.consts.insert(key.clone(), Const { lit, text });
            return (Val::Id(key), x.1);
        }
        match &e.kind {
            ExprKind::Ident(n) => {
                self.f.line = self.line_of(n.span);
                self.ident(n)
            }
            ExprKind::Member(o, n) => {
                let (x, t) = self.expr(o);
                self.f.line = self.line_of(n.span);
                match &t {
                    Type::Array(_) => {
                        self.release(&x);
                        let r = self.temp(&Type::Int);
                        self.emit("array_length", vec![id(&r), x]);
                        (Val::Id(r), Type::Int)
                    }
                    Type::Object(s) => {
                        let pt = self.property(s, &n.key()).map_or(Type::Unknown, |p| self.ty(&p.0.ty));
                        self.release(&x);
                        let r = self.temp(&pt);
                        self.emit("propget", vec![id(&n.text), x, id(&r)]);
                        (Val::Id(r), pt)
                    }
                    _ => (Val::None, Type::Unknown),
                }
            }
            ExprKind::Index(a, i) => {
                let (x, t) = self.expr(a);
                let (k, kt) = self.expr(i);
                let k = self.cast(k, &kt, &Type::Int);
                let Type::Array(el) = t else { return (Val::None, Type::Unknown) };
                let r = self.temp(&el);
                self.done(&[&k, &Made { v: x.clone(), was: None }]);
                self.emit("array_getelement", vec![id(&r), x, k.v]);
                (Val::Id(r), *el)
            }
            ExprKind::New(n, k) => {
                let t = Type::Array(Box::new(self.ty(&TypeName { name: n.clone(), array: false })));
                let (k, _) = self.expr(k);
                let r = self.temp(&t);
                self.emit("array_create", vec![id(&r), k]);
                (Val::Id(r), t)
            }
            ExprKind::Cast(x, t) => {
                let (v, from) = self.expr(x);
                let t = self.ty(t);
                // An explicit cast is always an instruction, even to the same type.
                let _ = from;
                self.release(&v);
                let r = self.temp(&t);
                if !self.fold_cast(&v, &t, &r) {
                    self.emit("cast", vec![id(&r), v]);
                }
                (Val::Id(r), t)
            }
            ExprKind::Unary("!", x) => {
                let (v, _) = self.expr(x);
                self.release(&v);
                let r = self.temp(&Type::Bool);
                match self.konst(&v) {
                    Some(c) => self.put(&r, optimize::not(&c), &[&v]),
                    None => _ = self.emit("not", vec![id(&r), v]),
                }
                (Val::Id(r), Type::Bool)
            }
            ExprKind::Unary(_, x) => {
                let (v, t) = self.expr(x);
                self.release(&v);
                let r = self.temp(&t);
                match self.konst(&v).and_then(|c| optimize::neg(&c)) {
                    Some(c) => self.put(&r, c, &[&v]),
                    None => _ = self.emit(if t == Type::Int { "ineg" } else { "fneg" }, vec![id(&r), v]),
                }
                (Val::Id(r), t)
            }
            ExprKind::Binary(o @ ("&&" | "||"), a, b, at) => {
                let (x, _) = self.expr(a);
                let line = self.line_of(*at);
                let from = self.f.code.len();
                let (y, _) = self.expr(b);
                let right = self.f.code.split_off(from);
                self.release(&x);
                self.release(&y);
                let r = self.temp(&Type::Bool);
                if let Some(c) = self.konst(&x).and_then(|a| optimize::logic(o, &a, self.konst(&y).as_ref())) {
                    // The right-hand side is dropped together with its code.
                    self.put(&r, c, &[&x, &y]);
                    return (Val::Id(r), Type::Bool);
                }
                let last = std::mem::replace(&mut self.f.line, line);
                self.emit("cast", vec![id(&r), x]);
                let j = self.emit(if *o == "&&" { "jmpf" } else { "jmpt" }, vec![id(&r), Val::Int(0)]);
                self.f.code.extend(right);
                self.emit("cast", vec![id(&r), y]);
                self.f.line = last;
                self.land(j);
                (Val::Id(r), Type::Bool)
            }
            ExprKind::Binary(o @ ("==" | "!=" | "<" | ">" | "<=" | ">="), a, b, at) => {
                let (x, xt) = self.expr(a);
                let (y, yt) = self.expr(b);
                let t = self.common(&xt, &yt);
                let x = self.cast(x, &xt, &t);
                let y = self.cast(y, &yt, &t);
                self.f.line = self.line_of(*at);
                self.done(&[&x, &y]);
                let r = self.temp(&Type::Bool);
                let name = match *o {
                    "<" => "cmp_lt",
                    ">" => "cmp_gt",
                    "<=" => "cmp_le",
                    ">=" => "cmp_ge",
                    _ => "cmp_eq",
                };
                self.emit(name, vec![id(&r), x.v, y.v]);
                if *o == "!=" {
                    self.emit("not", vec![id(&r), id(&r)]);
                }
                (Val::Id(r), Type::Bool)
            }
            ExprKind::Binary(o, a, b, at) => {
                let x = self.expr(a);
                let y = self.expr(b);
                self.f.line = self.line_of(*at);
                self.arithmetic(o, x, y)
            }
            ExprKind::Call(o, n, args) => self.call(o.as_deref(), n, args),
            _ => (Val::None, Type::Unknown),
        }
    }

    fn ident(&mut self, n: &Name) -> (Val, Type) {
        match &*n.key() {
            "self" => return (id("self"), Type::Object(self.name.clone())),
            "parent" => return (id("self"), Type::Object(self.chain.get(1).map_or(String::new(), |p| p.script.name.key()))),
            _ => {}
        }
        match self.name(n) {
            Some((v, t, false)) => (Val::Id(v), t),
            Some((v, t, true)) => {
                let r = self.temp(&t);
                self.emit("propget", vec![Val::Id(v), id("self"), id(&r)]);
                (Val::Id(r), t)
            }
            None => (Val::None, Type::Unknown),
        }
    }

    fn static_owner(&self, o: &Expr) -> Option<Name> {
        let ExprKind::Ident(n) = &o.kind else { return None };
        let word = ["self", "parent"].contains(&&*n.key());
        let known = !self.f.global && self.name(n).is_some() || self.local(n).is_some();
        (!word && !known && self.lib.contains(&n.text)).then(|| n.clone())
    }

    fn call(&mut self, o: Option<&Expr>, n: &Name, args: &[Arg]) -> (Val, Type) {
        let key = n.key();
        if let Some(owner) = o.and_then(|o| self.static_owner(o)) {
            let Some(s) = self.lib.get(&owner.text) else { return (Val::None, Type::Unknown) };
            let Some(i) = s.script.functions.iter().position(|f| f.name.key() == key) else { return (Val::None, Type::Unknown) };
            return self.invoke("callstatic", Some(id(&owner.text)), n, &s, i, args);
        }
        let Some(o) = o else {
            if let Some((s, i)) = self.find(&self.name.clone(), &key) {
                let f = &s.script.functions[i];
                if !f.global {
                    return self.invoke("callmethod", Some(id("self")), n, &s, i, args);
                }
                if Arc::ptr_eq(&s, &self.src) {
                    let me = s.script.name.text.clone();
                    return self.invoke("callstatic", Some(id(&me)), n, &s, i, args);
                }
            }
            if !self.f.global
                && let Some(x) = self.built_in_call(id("self"), n, args)
            {
                return x;
            }
            for m in self.src.clone().script.imports.iter() {
                let Some(s) = self.lib.get(&m.text) else { continue };
                if let Some(i) = s.script.functions.iter().position(|f| f.global && f.name.key() == key) {
                    return self.invoke("callstatic", Some(id(&m.text)), n, &s, i, args);
                }
            }
            return (Val::None, Type::Unknown);
        };
        let parent = matches!(&o.kind, ExprKind::Ident(x) if x.key() == "parent");
        let (x, t) = self.expr(o);
        match &t {
            Type::Array(el) => {
                let got: Vec<(Val, Type)> = args.iter().map(|a| self.expr(&a.value)).collect();
                let mut it = got.into_iter();
                let Some((v, vt)) = it.next() else { return (Val::None, Type::Unknown) };
                let v = self.cast(v, &vt, el);
                let k = match it.next() {
                    Some((k, kt)) => self.cast(k, &kt, &Type::Int),
                    None => Made { v: Val::Int(if key == "find" { 0 } else { -1 }), was: None },
                };
                self.done(&[&v, &k, &Made { v: x.clone(), was: None }]);
                let r = self.temp(&Type::Int);
                self.emit(if key == "find" { "array_findelement" } else { "array_rfindelement" }, vec![x, id(&r), v.v, k.v]);
                (Val::Id(r), Type::Int)
            }
            Type::Object(s) => match self.find(s, &key) {
                Some((s, i)) if parent => self.invoke("callparent", None, n, &s, i, args),
                Some((s, i)) => self.invoke("callmethod", Some(x), n, &s, i, args),
                None => self.built_in_call(x, n, args).unwrap_or((Val::None, Type::Unknown)),
            },
            _ => (Val::None, Type::Unknown),
        }
    }

    fn built_in_call(&mut self, obj: Val, n: &Name, args: &[Arg]) -> Option<(Val, Type)> {
        let (name, ret) = match &*n.key() {
            "gotostate" => ("GotoState", Type::Void),
            "getstate" => ("GetState", Type::Str),
            _ => return None,
        };
        let mut v = Vec::new();
        for a in args {
            let (x, t) = self.expr(&a.value);
            v.push(self.cast(x, &t, &Type::Str));
        }
        let line = self.line_of(n.span);
        Some(self.finish("callmethod", Some(obj), name, v, ret, line))
    }

    fn invoke(&mut self, kind: &str, owner: Option<Val>, n: &Name, home: &Arc<Source>, at: usize, args: &[Arg]) -> (Val, Type) {
        let f = &home.script.functions[at];
        let mut slots: Vec<Option<(Val, Type)>> = vec![None; f.params.len()];
        for (i, a) in args.iter().enumerate() {
            let k = match &a.name {
                Some(x) => f.params.iter().position(|p| p.name.key() == x.key()),
                None => Some(i),
            };
            let (v, t) = self.expr(&a.value);
            let Some(k) = k.filter(|k| *k < slots.len()) else { continue };
            slots[k] = Some((v, t));
        }
        // Default values come from the source where the function is declared.
        let mut vals = Vec::new();
        for (s, p) in slots.into_iter().zip(&f.params) {
            vals.push(match s {
                Some((v, t)) => {
                    let want = self.ty(&p.ty);
                    self.cast(v, &t, &want)
                }
                None => Made { v: default(home, p.default.as_ref()), was: None },
            });
        }
        let ret = f.ret.as_ref().map_or(Type::Void, |t| self.ty(t));
        let line = self.line_of(n.span);
        self.finish(kind, owner, &n.text, vals, ret, line)
    }

    fn finish(&mut self, kind: &str, owner: Option<Val>, name: &str, vals: Vec<Made>, ret: Type, line: u16) -> (Val, Type) {
        self.f.line = line;
        self.done(&vals.iter().collect::<Vec<_>>());
        let r = match &ret {
            Type::Void => self.none_var(),
            t => self.temp(t),
        };
        if let Some(o) = &owner {
            self.release(o);
        }
        let mut a = match (kind, owner) {
            ("callstatic", Some(o)) => vec![o, id(name), id(&r)],
            (_, Some(o)) => vec![id(name), o, id(&r)],
            (_, None) => vec![id(name), id(&r)],
        };
        a.push(Val::Int(vals.len() as i32));
        a.extend(vals.into_iter().map(|m| m.v));
        self.emit(kind, a);
        (Val::Id(r), ret)
    }
}

/// Default value of a parameter of another script.
fn default(home: &Source, e: Option<&Expr>) -> Val {
    let Some(e) = e else { return Val::None };
    match &e.kind {
        ExprKind::Bool(b) => Val::Bool(*b),
        ExprKind::Int(s) => Val::Int(integer(s)),
        ExprKind::Float(s) => Val::Float(s.parse().unwrap_or(0.0)),
        ExprKind::Str => Val::Str(unescape(&home.text[e.span.from as usize..e.span.to as usize])),
        ExprKind::Unary(_, x) => match default(home, Some(x)) {
            Val::Int(i) => Val::Int(i.wrapping_neg()),
            Val::Float(f) => Val::Float(-f),
            v => v,
        },
        _ => Val::None,
    }
}

fn integer(s: &str) -> i32 {
    match s.strip_prefix("0x").or(s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).map_or(0, |x| x as i32),
        // Too large becomes the largest: as in the compiler.
        None => s.parse::<i64>().map_or(if s.starts_with('-') { i32::MIN } else { i32::MAX }, |x| x.clamp(i32::MIN.into(), i32::MAX.into()) as i32),
    }
}

/// Source text: UTF-8, and if it is not, Windows-1252.
fn utf8(t: &[u8]) -> String {
    const HIGH: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018,
        0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    let one = |b: &u8| match b {
        0x80..=0x9F => char::from_u32(u32::from(HIGH[usize::from(*b - 0x80)])).unwrap_or('?'),
        b => char::from(*b),
    };
    std::str::from_utf8(t).map_or_else(|_| t.iter().map(one).collect(), str::to_string)
}

fn unescape(t: &[u8]) -> Vec<u8> {
    let t = utf8(t);
    let t = t.as_bytes();
    let t = t.strip_prefix(b"\"").unwrap_or(t);
    let t = t.strip_suffix(b"\"").unwrap_or(t);
    let mut o = Vec::new();
    let mut i = 0;
    while i < t.len() {
        match (t[i], t.get(i + 1)) {
            (b'\\', Some(b'n')) => o.push(b'\n'),
            (b'\\', Some(b't')) => o.push(b'\t'),
            (b'\\', Some(c)) => o.push(*c),
            (c, _) => {
                o.push(c);
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    o
}
