//! Script checking: names, types, calls. Along the way, "place → definition" references are collected.

use openck_lang::{pick, tr};
use std::collections::HashMap;
use std::sync::Arc;

use crate::psc::ast::*;
use crate::psc::library::{Library, Source};
use crate::psc::{Error, Kind};

/// Value type. Script names are lowercase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    /// The function returns nothing.
    Void,
    None,
    Bool,
    Int,
    Float,
    Str,
    Object(String),
    Array(Box<Type>),
    /// The error was already reported: no more complaints about it.
    Unknown,
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Type::Void => f.write_str(pick("nothing", "ничего")),
            Type::None => f.write_str("None"),
            Type::Bool => f.write_str("bool"),
            Type::Int => f.write_str("int"),
            Type::Float => f.write_str("float"),
            Type::Str => f.write_str("string"),
            Type::Object(n) => f.write_str(n),
            Type::Array(t) => write!(f, "{t}[]"),
            Type::Unknown => f.write_str("?"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DefKind {
    Script,
    Function,
    Property,
    Variable,
    Local,
    Param,
    State,
}

/// A definition: the script (lowercase) and the place of the name in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Def {
    pub script: String,
    pub span: Span,
    pub kind: DefKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub span: Span,
    pub def: Def,
}

/// The result of checking one script.
#[derive(Clone, Debug, Default)]
pub struct Analysis {
    /// Together with parse errors, in order.
    pub errors: Vec<Error>,
    pub references: Vec<Reference>,
}

impl Analysis {
    /// The definition of the name under the cursor (byte offset).
    pub fn definition(&self, at: u32) -> Option<&Def> {
        self.references.iter().find(|r| r.span.from <= at && at <= r.span.to).map(|r| &r.def)
    }
}

/// All places in the set that refer to the definition (and the definition itself, first).
pub fn references(lib: &Library, def: &Def) -> Vec<(String, Span)> {
    let mut out = vec![(def.script.clone(), def.span)];
    let local = matches!(def.kind, DefKind::Local | DefKind::Param | DefKind::Variable | DefKind::State);
    let names = if local { vec![def.script.clone()] } else { lib.names() };
    // The definition's name: there is no point searching files without this word.
    let Some(home) = lib.get(&def.script) else { return out };
    let word = home.text.get(def.span.from as usize..def.span.to as usize).unwrap_or_default().to_ascii_lowercase();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut found: Vec<(String, Span)> = std::thread::scope(|s| {
        let work = || {
            let mut v = Vec::new();
            while let Some(n) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                if lib.mentions(n, &word) {
                    let a = check(lib, n);
                    v.extend(a.references.into_iter().filter(|r| r.def == *def && !(*n == def.script && r.span == def.span)).map(|r| (n.clone(), r.span)));
                }
            }
            v
        };
        let hs: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    found.sort();
    out.extend(found);
    out
}

/// A function (index in the script) with the place of its definition; the body is not copied.
#[derive(Clone)]
struct Fun {
    src: Arc<Source>,
    at: usize,
}

impl Fun {
    fn find(src: &Arc<Source>, key: &str) -> Option<Fun> {
        let at = src.script.functions.iter().position(|f| f.name.text.eq_ignore_ascii_case(key))?;
        Some(Fun { src: src.clone(), at })
    }

    fn f(&self) -> &Function {
        &self.src.script.functions[self.at]
    }

    fn home(&self) -> String {
        self.src.script.name.key()
    }
}

/// Every script has these, though they are written nowhere.
const BUILTIN_EVENTS: [&str; 2] = ["onbeginstate", "onendstate"];

struct Local {
    ty: Type,
    def: Def,
}

struct Checker<'a> {
    lib: &'a Library,
    name: String,
    src: Arc<Source>,
    chain: Vec<Arc<Source>>,
    /// Names outside a function; global functions have neither properties nor Self.
    scopes: Vec<HashMap<String, Local>>,
    /// Declarations of open blocks, including those not passed yet.
    later: Vec<HashMap<String, (Type, Def)>>,
    global: bool,
    /// The name is to the left of "=".
    writing: bool,
    ret: Type,
    out: Analysis,
    /// Where a name starts that is asked about, and what was found there.
    probe: Option<u32>,
    seen: Option<Seen>,
}

/// What the name at a place may be.
pub(super) struct Seen {
    pub on: On,
    /// Parameters and variables of the function declared above, with the places of their names.
    pub locals: Vec<(Span, Type)>,
    pub global: bool,
}

pub(super) enum On {
    /// Nothing before it: any name in sight.
    Names,
    /// After an object and a dot.
    Of(Type),
    /// After the name of a script and a dot.
    Script(String),
}

/// What is known where a name starts, in a text given instead of the script's own; with the script and its ancestors.
pub(super) fn probe(lib: &Library, name: &str, src: Arc<Source>, at: u32) -> (Vec<Arc<Source>>, Option<Seen>) {
    let name = name.to_ascii_lowercase();
    let mut chain = vec![src.clone()];
    if let Some(p) = src.script.parent.as_ref().filter(|p| p.key() != name) {
        chain.extend(lib.chain(&p.text));
    }
    let mut c = Checker::new(lib, name, src.clone(), chain);
    c.probe = Some(at);
    c.script(&src.script);
    (c.chain, c.seen)
}

/// Check a library script. If there is no such script, an empty result with one error.
pub fn check(lib: &Library, name: &str) -> Analysis {
    let name = name.to_ascii_lowercase();
    let Some(src) = lib.get(&name) else {
        let e = Error::new(Kind::MissingScript, Span::default(), &tr!("no script {name}", "нет скрипта {name}"));
        return Analysis { errors: vec![e], references: Vec::new() };
    };
    let chain = lib.chain(&name);
    let mut c = Checker::new(lib, name, src.clone(), chain);
    c.script(&src.script);
    // After a parse error, the rest is its consequences; the compiler stays silent too.
    if !src.errors.is_empty() {
        c.out.errors.clone_from(&src.errors);
    }
    c.out.errors.sort_by_key(|e| e.span);
    c.out
}

impl Checker<'_> {
    fn new(lib: &Library, name: String, src: Arc<Source>, chain: Vec<Arc<Source>>) -> Checker<'_> {
        let out = Analysis { errors: src.errors.clone(), references: Vec::new() };
        Checker { lib, name, src, chain, scopes: Vec::new(), later: Vec::new(), global: false, writing: false, ret: Type::Void, out, probe: None, seen: None }
    }

    /// The name asked about is met.
    fn meet(&mut self, n: &Name, on: impl FnOnce() -> On) {
        if self.probe == Some(n.span.from) && self.seen.is_none() {
            let locals = self.scopes.iter().flat_map(|s| s.values()).map(|l| (l.def.span, l.ty.clone())).collect();
            self.seen = Some(Seen { on: on(), locals, global: self.global });
        }
    }

    fn err(&mut self, kind: Kind, span: Span, text: &str) {
        self.out.errors.push(Error::new(kind, span, text));
    }

    fn warn(&mut self, kind: Kind, span: Span, text: &str) {
        self.out.errors.push(Error { warning: true, ..Error::new(kind, span, text) });
    }

    fn refer(&mut self, span: Span, def: Def) {
        self.out.references.push(Reference { span, def });
    }

    fn script(&mut self, s: &Script) {
        let stem = self.src.path.file_stem().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if !s.name.text.is_empty() && s.name.key() != stem {
            self.err(Kind::FileName, s.name.span, &tr!("the file name {stem}.psc differs from Scriptname {}",
                "имя файла {stem}.psc не совпадает со Scriptname {}", s.name.text));
        }
        self.refer(s.name.span, Def { script: self.name.clone(), span: s.name.span, kind: DefKind::Script });
        if let Some(p) = &s.parent {
            self.script_ref(p);
            // An inheritance cycle: the last in the chain refers to someone in it.
            let last = self.chain.last().and_then(|l| l.script.parent.clone());
            if let Some(l) = last
                && self.lib.contains(&l.text)
            {
                self.err(Kind::Other, p.span, pick("the script extends itself", "скрипт наследует сам себя"));
                return;
            }
        }
        for i in &s.imports {
            self.script_ref(i);
        }
        let names = [
            s.variables.iter().map(|v| (&v.name, &v.ty)).collect::<Vec<_>>(),
            s.properties.iter().map(|p| (&p.name, &p.ty)).collect(),
        ];
        let mut other: HashMap<String, Span> = HashMap::new();
        for list in names {
            let mut seen: HashMap<String, Span> = HashMap::new();
            for (n, ty) in list {
                if seen.insert(n.key(), n.span).is_some() {
                    self.err(Kind::Duplicate, n.span, &tr!("the name {} is already taken",
                        "имя {} уже занято", n.text));
                } else if other.contains_key(&n.key()) {
                    self.warn(Kind::Duplicate, n.span, &tr!("a variable also has the name {}",
                        "имя {} есть и у переменной", n.text));
                }
                self.not_type(n, &ty.name.key());
            }
            other = seen;
        }
        self.flags(&s.flags, pick("a script", "скрипта"), &["hidden", "conditional"]);
        for v in &s.variables {
            self.flags(&v.flags, pick("a variable", "переменной"), &["conditional"]);
        }
        let parent = self.chain.get(1).map(|p| p.script.name.key());
        for p in &s.properties {
            self.flags(&p.flags, pick("a property", "свойства"), &["hidden", "conditional"]);
            if let Some((_, home)) = parent.as_ref().and_then(|x| self.find_property(x, &p.name.key())) {
                self.err(Kind::Duplicate, p.name.span, &tr!("property {} is already in {home}",
                    "свойство {} уже есть в {home}", p.name.text));
            }
        }
        for v in &s.variables {
            self.refer(v.name.span, Def { script: self.name.clone(), span: v.name.span, kind: DefKind::Variable });
            self.constant(&v.ty, v.value.as_ref());
        }
        for p in &s.properties {
            self.refer(p.name.span, Def { script: self.name.clone(), span: p.name.span, kind: DefKind::Property });
            let t = self.constant(&p.ty, p.value.as_ref());
            if p.auto == Auto::No && p.get.is_none() && p.set.is_none() {
                self.err(Kind::Other, p.name.span, &tr!("property {} has neither Get nor Set",
                    "у свойства {} нет ни Get, ни Set", p.name.text));
            }
            for f in p.get.iter().chain(&p.set) {
                let r = f.ret.as_ref().map_or(Type::Void, |r| self.type_of(r, false));
                let good = match f.name.key() == "get" {
                    true => f.params.is_empty() && r == t,
                    false => f.params.len() == 1 && r == Type::Void && self.type_of(&f.params[0].ty, false) == t,
                };
                if !good && t != Type::Unknown {
                    self.err(Kind::Other, f.name.span, pick("the parameters or the type do not suit the property",
                        "параметры или тип не подходят свойству"));
                }
                self.function(f, None);
            }
        }
        self.functions(&s.functions, None);
        let mut states: HashMap<String, Span> = HashMap::new();
        for st in &s.states {
            self.refer(st.name.span, Def { script: self.name.clone(), span: st.name.span, kind: DefKind::State });
            if states.insert(st.name.key(), st.name.span).is_some() {
                self.warn(Kind::Duplicate, st.name.span, &tr!("state {} already exists",
                    "состояние {} уже есть", st.name.text));
            }
            self.functions(&st.functions, Some(&st.name));
        }
        if let Some(second) = s.states.iter().filter(|x| x.auto).nth(1) {
            self.err(Kind::Duplicate, second.name.span, pick("a second Auto state", "второе состояние Auto"));
        }
    }

    fn flags(&mut self, list: &[Name], what: &str, good: &[&str]) {
        for f in list.iter().filter(|f| !good.contains(&&*f.key())) {
            self.err(Kind::Other, f.span, &tr!("{what} cannot have the flag {}",
                "флага {} у {what} не бывает", f.text));
        }
    }

    /// A name must not match a script. The compiler notices this only if that script is already loaded: it is an error
    /// when
    /// it is certainly loaded (its own, an ancestor, the type of this name, or mentioned above), otherwise a warning.
    fn not_type(&mut self, n: &Name, ty: &str) {
        let key = n.key();
        if !self.lib.contains(&key) {
            return;
        }
        let known = key == ty
            || self.chain.iter().any(|s| {
                let s = &s.script;
                let same = |t: &TypeName| t.name.text.eq_ignore_ascii_case(&key);
                s.name.key() == key
                    || s.properties.iter().any(|p| same(&p.ty) && p.name.span != n.span)
                    || s.functions.iter().any(|f| f.ret.iter().any(same) || f.params.iter().any(|p| same(&p.ty)))
            })
            || self.out.references.iter().any(|r| r.def.kind == DefKind::Script && r.def.script == key && r.span < n.span);
        let e = Error::new(Kind::Duplicate, n.span, &tr!("{} is the name of a script: a variable cannot have it",
            "{} — имя скрипта: так переменную не назвать", n.text));
        self.out.errors.push(Error { warning: !known, ..e });
    }

    fn functions(&mut self, list: &[Function], state: Option<&Name>) {
        let mut seen: HashMap<String, Span> = HashMap::new();
        for f in list {
            if seen.insert(f.name.key(), f.name.span).is_some() {
                self.err(Kind::Duplicate, f.name.span, &tr!("function {} already exists",
                    "функция {} уже есть", f.name.text));
            }
            self.function(f, state);
        }
    }

    /// Initial value: a constant only.
    fn constant(&mut self, ty: &TypeName, v: Option<&Expr>) -> Type {
        let t = self.type_of(ty, true);
        if let Some(e) = v {
            let inner = match &e.kind {
                ExprKind::Unary("-", x) => &x.kind,
                k => k,
            };
            match inner {
                ExprKind::None | ExprKind::Bool(_) | ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Str => {
                    let got = self.expr(e);
                    // The initial value must be exactly of its type: even an integer does not fit a float.
                    let none = got == Type::None && matches!(t, Type::Object(_) | Type::Array(_));
                    if got != t && !none && t != Type::Unknown {
                        self.err(Kind::TypeMismatch, e.span, &tr!("the initial value is {got}, but the type is {t}",
                            "начальное значение {got}, а тип {t}"));
                    }
                }
                ExprKind::Bad => {}
                _ => self.err(Kind::Syntax, e.span, pick("an initial value can only be a constant",
                    "начальное значение — только константа")),
            }
        }
        t
    }

    fn script_ref(&mut self, n: &Name) -> bool {
        match self.lib.get(&n.text) {
            Some(s) => {
                let span = s.script.name.span;
                self.refer(n.span, Def { script: n.key(), span, kind: DefKind::Script });
                true
            }
            None => {
                self.err(Kind::MissingScript, n.span, &tr!("no script {}", "нет скрипта {}", n.text));
                false
            }
        }
    }

    fn type_of(&mut self, t: &TypeName, report: bool) -> Type {
        let base = match &*t.name.key() {
            "int" => Type::Int,
            "float" => Type::Float,
            "bool" => Type::Bool,
            "string" => Type::Str,
            n => match self.lib.get(n) {
                Some(s) => {
                    if report {
                        self.refer(t.name.span, Def { script: n.into(), span: s.script.name.span, kind: DefKind::Script });
                    }
                    Type::Object(n.into())
                }
                None => {
                    if report {
                        self.err(Kind::UnknownType, t.name.span, &tr!("no type {}", "нет типа {}", t.name.text));
                    }
                    return Type::Unknown;
                }
            },
        };
        if t.array { Type::Array(Box::new(base)) } else { base }
    }

    fn function(&mut self, f: &Function, state: Option<&Name>) {
        let accessor = matches!(&*f.name.key(), "get" | "set") && !self.src.script.functions.iter().any(|x| x.name.span == f.name.span);
        self.refer(f.name.span, Def { script: self.name.clone(), span: f.name.span, kind: DefKind::Function });
        self.flags(&f.flags, pick("a function", "функции"), &[]);
        self.ret = match &f.ret {
            Some(t) => self.type_of(t, true),
            None => Type::Void,
        };
        self.global = f.global;
        self.scopes = vec![HashMap::new()];
        for p in &f.params {
            let t = self.constant(&p.ty, p.default.as_ref());
            self.declare(&p.name, t, DefKind::Param);
        }
        // A state function must also exist in the empty state (its own or an ancestor's), with the same signature.
        let base = match state {
            Some(_) => self.find_function(&self.name.clone(), &f.name.key()),
            None if accessor => None,
            None => self.chain.get(1).map(|p| p.script.name.key()).and_then(|p| self.find_function(&p, &f.name.key())),
        };
        match (&base, state) {
            (None, Some(_)) if BUILTIN_EVENTS.contains(&&*f.name.key()) => {}
            (None, Some(st)) => {
                let t = tr!("function {} of state {} is not defined in the empty state",
                    "функция {} состояния {} не определена в пустом состоянии", f.name.text, st.text);
                self.err(Kind::UnknownMember, f.name.span, &t);
            }
            (Some(b), _) if !(b.f().global && f.global) => {
                let a: Vec<Type> = f.params.iter().map(|p| self.type_of(&p.ty, false)).collect();
                let x: Vec<Type> = b.f().params.iter().map(|p| self.type_of(&p.ty, false)).collect();
                let (r, s) = (f.ret.as_ref().map(|t| self.type_of(t, false)), b.f().ret.as_ref().map(|t| self.type_of(t, false)));
                if a.len() != x.len() || a != x || r != s {
                    self.err(Kind::TypeMismatch, f.name.span, &tr!("the signature of {} is not the same as in {}",
                        "подпись {} не такая, как в {}", f.name.text, b.home()));
                }
            }
            _ => {}
        }
        self.scopes.push(HashMap::new());
        self.block(&f.body);
        self.scopes.clear();
    }

    fn declare(&mut self, n: &Name, ty: Type, kind: DefKind) {
        let def = Def { script: self.name.clone(), span: n.span, kind };
        self.refer(n.span, def.clone());
        // The name is taken in this scope or in the function's enclosing scopes.
        if self.scopes.iter().any(|s| s.contains_key(&n.key())) {
            self.err(Kind::Duplicate, n.span, &tr!("variable {} already exists",
                "переменная {} уже есть", n.text));
        }
        let key = n.key();
        let own = &self.src.script;
        let var = own.variables.iter().any(|v| v.name.key() == key);
        let prop = kind == DefKind::Local && !self.global && own.properties.iter().any(|p| p.name.key() == key);
        if kind == DefKind::Local {
            let t = match &ty {
                Type::Object(t) => t.clone(),
                _ => String::new(),
            };
            self.not_type(n, &t);
        }
        if var || prop {
            self.err(Kind::Duplicate, n.span, &tr!("{} is already in the script",
                "{} уже есть в скрипте", n.text));
        }
        if let Some(s) = self.scopes.last_mut() {
            s.insert(n.key(), Local { ty, def });
        }
    }

    fn block(&mut self, b: &[Stmt]) {
        let mut later = HashMap::new();
        for s in b {
            if let StmtKind::Local(v) = &s.kind {
                let t = self.type_of(&v.ty, false);
                let def = Def { script: self.name.clone(), span: v.name.span, kind: DefKind::Local };
                later.entry(v.name.key()).or_insert((t, def));
            }
        }
        self.later.push(later);
        for s in b {
            self.stmt(s);
        }
        self.later.pop();
    }

    fn scoped(&mut self, b: &[Stmt]) {
        self.scopes.push(HashMap::new());
        self.block(b);
        self.scopes.pop();
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Local(v) => {
                let t = self.type_of(&v.ty, true);
                if let Some(e) = &v.value {
                    let got = self.expr(e);
                    self.assignable(&got, &t, s.span);
                }
                self.declare(&v.name, t, DefKind::Local);
            }
            StmtKind::Assign { to, op, value } => {
                let got = self.expr(value);
                let t = self.target(to, *op != "=");
                let got = match *op {
                    "=" => got,
                    o => self.arithmetic(&o[..1], &t, &got, s.span),
                };
                self.assignable(&got, &t, s.span);
            }
            StmtKind::Return(e) => {
                let got = e.as_ref().map(|e| self.expr(e));
                let ret = self.ret.clone();
                match (got, ret) {
                    (None, Type::Void | Type::Unknown) => {}
                    (None, _) => self.err(Kind::TypeMismatch, s.span, pick("the function must return a value",
                        "функция должна вернуть значение")),
                    // Returning the result of a function without a result is the same as a plain Return.
                    (Some(Type::Unknown | Type::Void | Type::None), Type::Void) => {}
                    (Some(_), Type::Void) => self.err(Kind::TypeMismatch, s.span, pick("the function returns nothing",
                        "функция ничего не возвращает")),
                    (Some(g), t) => self.assignable(&g, &t, s.span),
                }
            }
            StmtKind::If { branches, other } => {
                for (c, b, _) in branches {
                    self.condition(c);
                    self.scoped(b);
                }
                self.scoped(other);
            }
            StmtKind::While { cond, body } => {
                self.condition(cond);
                self.scoped(body);
            }
            StmtKind::Expr(e) => {
                self.expr(e);
            }
        }
    }

    fn condition(&mut self, e: &Expr) {
        if self.expr(e) == Type::Void {
            self.warn(Kind::TypeMismatch, e.span, pick("the function returns nothing: it cannot be used as a condition",
                "функция ничего не возвращает: условия из неё не выйдет"));
        }
    }

    /// What is assigned to: the type of the target.
    fn target(&mut self, e: &Expr, read: bool) -> Type {
        match &e.kind {
            ExprKind::Ident(n) if n.key() == "self" || n.key() == "parent" => {
                self.err(Kind::ReadOnly, n.span, &tr!("{} cannot be changed", "{} не меняется", n.text));
                Type::Unknown
            }
            ExprKind::Ident(n) => {
                // The compiler puts an ancestor's property before a parameter and a local variable.
                if let Some(p) = self.property_of_self(n)
                    && (self.local(n).is_none() || !self.src.script.properties.iter().any(|x| x.name.key() == n.key()))
                {
                    self.writable(&p, n, read);
                }
                self.writing = true;
                let t = self.ident(n);
                self.writing = false;
                t
            }
            ExprKind::Member(o, n) => {
                let t = self.expr(o);
                self.meet(n, || On::Of(t.clone()));
                if let Type::Object(s) = &t
                    && let Some((p, home)) = self.find_property(s, &n.key())
                {
                    let def = Def { script: home, span: p.name.span, kind: DefKind::Property };
                    self.refer(n.span, def);
                    self.writable(&p, n, read);
                    let ty = p.ty.clone();
                    return self.type_of(&ty, false);
                }
                self.member(&t, n)
            }
            ExprKind::Index(..) => self.expr(e),
            ExprKind::Bad => Type::Unknown,
            _ => {
                self.expr(e);
                self.err(Kind::Syntax, e.span, pick("this cannot be assigned to", "сюда присвоить нельзя"));
                Type::Unknown
            }
        }
    }

    fn writable(&mut self, p: &Property, n: &Name, read: bool) {
        if p.auto == Auto::ReadOnly || (p.auto == Auto::No && p.set.is_none()) {
            self.err(Kind::ReadOnly, n.span, &tr!("property {} is read-only",
                "свойство {} только для чтения", n.text));
        } else if read && p.auto == Auto::No && p.get.is_none() {
            self.err(Kind::ReadOnly, n.span, &tr!("property {} is write-only",
                "свойство {} только для записи", n.text));
        }
    }

    fn is_child(&self, a: &str, b: &str) -> bool {
        self.lib.chain(a).iter().any(|s| s.script.name.key() == b)
    }

    /// Whether `a` can be implicitly converted to `b`.
    fn converts(&self, a: &Type, b: &Type) -> bool {
        match (a, b) {
            (Type::Unknown, _) | (_, Type::Unknown) => true,
            // A function without a result returns None: the compiler tolerates this.
            (Type::Void, b) if *b != Type::Void => self.converts(&Type::None, b),
            (_, Type::Void) => false,
            _ if a == b => true,
            (_, Type::Bool | Type::Str) => true,
            (Type::Int, Type::Float) => true,
            (Type::None, Type::Object(_) | Type::Array(_)) => true,
            (Type::Object(x), Type::Object(y)) => self.is_child(x, y),
            _ => false,
        }
    }

    fn assignable(&mut self, a: &Type, b: &Type, span: Span) {
        if *a == Type::Void && *b != Type::Unknown && self.converts(a, b) {
            self.warn(Kind::TypeMismatch, span, pick("the function returns nothing, the value is None",
                "функция ничего не возвращает, значение — None"));
        } else if !self.converts(a, b) {
            self.err(Kind::TypeMismatch, span, &tr!("{a} does not convert to {b}", "{a} не превращается в {b}"));
        }
    }

    fn arithmetic(&mut self, op: &str, a: &Type, b: &Type, span: Span) -> Type {
        use Type::*;
        match (a, b) {
            (Unknown, _) | (_, Unknown) => Unknown,
            (Void, Str) | (Str, Void) if op == "+" => {
                self.warn(Kind::TypeMismatch, span, pick("the function returns nothing, the value is None",
                    "функция ничего не возвращает, значение — None"));
                Str
            }
            (Void, _) | (_, Void) => {
                self.err(Kind::TypeMismatch, span, pick("the function returns nothing: there is nothing to calculate with",
                    "функция ничего не возвращает: считать нечего"));
                Unknown
            }
            (Str, _) | (_, Str) if op == "+" => Str,
            (Int, Int) => Int,
            (Int, Float) | (Float, Int) | (Float, Float) if op != "%" => Float,
            _ => {
                self.err(Kind::TypeMismatch, span, &tr!("{a} {op} {b} cannot be calculated",
                    "{a} {op} {b} не считается"));
                Unknown
            }
        }
    }

    fn local(&self, n: &Name) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|s| s.get(&n.key()))
    }

    fn property_of_self(&self, n: &Name) -> Option<Property> {
        (!self.global).then(|| self.find_property(&self.name, &n.key())).flatten().map(|x| x.0)
    }

    fn find_property(&self, script: &str, key: &str) -> Option<(Property, String)> {
        let chain = if script == self.name { self.chain.clone() } else { self.lib.chain(script) };
        chain.iter().find_map(|s| {
            let p = s.script.properties.iter().find(|p| p.name.key() == key)?;
            Some((p.clone(), s.script.name.key()))
        })
    }

    fn find_function(&self, script: &str, key: &str) -> Option<Fun> {
        match script == self.name {
            true => self.chain.iter().find_map(|s| Fun::find(s, key)),
            false => self.lib.chain(script).iter().find_map(|s| Fun::find(s, key)),
        }
    }

    fn expr(&mut self, e: &Expr) -> Type {
        match &e.kind {
            ExprKind::None => Type::None,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(_) => Type::Float,
            ExprKind::Str => Type::Str,
            ExprKind::Bad => Type::Unknown,
            ExprKind::Ident(n) => self.ident(n),
            ExprKind::Member(o, n) => {
                // Not a call yet: the name of a script may stand before the dot.
                if self.probe.is_some()
                    && let Some(s) = self.static_owner(o)
                {
                    self.meet(n, || On::Script(s.key()));
                }
                let t = self.expr(o);
                self.meet(n, || On::Of(t.clone()));
                self.member(&t, n)
            }
            ExprKind::Index(a, i) => {
                let t = self.expr(a);
                let k = self.expr(i);
                self.assignable(&k, &Type::Int, i.span);
                match t {
                    Type::Array(t) => *t,
                    Type::Unknown => Type::Unknown,
                    t => {
                        self.err(Kind::TypeMismatch, a.span, &tr!("{t} is not an array", "{t} — не массив"));
                        Type::Unknown
                    }
                }
            }
            ExprKind::New(n, k) => {
                let t = self.type_of(&TypeName { name: n.clone(), array: true }, true);
                match &k.kind {
                    ExprKind::Int(x) if !x.parse::<u32>().is_ok_and(|x| (1..=128).contains(&x)) => {
                        self.err(Kind::Other, k.span, pick("the size of an array is from 1 to 128",
                            "размер массива — от 1 до 128"));
                    }
                    ExprKind::Int(_) => {}
                    _ => self.err(Kind::Syntax, k.span, pick("the size of an array can only be a number",
                        "размер массива — только число")),
                }
                t
            }
            ExprKind::Cast(x, t) => {
                let a = self.expr(x);
                let b = self.type_of(t, true);
                let empty = matches!(a, Type::None | Type::Void) && matches!(b, Type::Object(_) | Type::Array(_));
                let good = self.converts(&a, &b) && !empty
                    || match (&a, &b) {
                        (Type::Void | Type::None, _) => false,
                        (Type::Str | Type::Bool | Type::Float | Type::Int, Type::Int | Type::Float) => true,
                        (Type::Object(x), Type::Object(y)) => self.is_child(y, x),
                        _ => false,
                    };
                if !good {
                    self.err(Kind::TypeMismatch, e.span, &tr!("{a} cannot be cast to {b}",
                        "{a} не приводится к {b}"));
                }
                b
            }
            ExprKind::Unary("!", x) => {
                let t = self.expr(x);
                self.assignable(&t, &Type::Bool, x.span);
                Type::Bool
            }
            ExprKind::Unary(_, x) => match self.expr(x) {
                t @ (Type::Int | Type::Float | Type::Unknown) => t,
                t => {
                    self.err(Kind::TypeMismatch, x.span, &tr!("a minus before {t}", "минус перед {t}"));
                    Type::Unknown
                }
            },
            ExprKind::Binary(op, a, b, _) => {
                let (x, y) = (self.expr(a), self.expr(b));
                match *op {
                    "&&" | "||" => {
                        self.assignable(&x, &Type::Bool, a.span);
                        self.assignable(&y, &Type::Bool, b.span);
                        Type::Bool
                    }
                    "==" | "!=" => {
                        // None only with an object and an array.
                        let void = matches!(&x, Type::None | Type::Void) != matches!(&y, Type::None | Type::Void);
                        let simple = [&x, &y].into_iter().any(|t| matches!(t, Type::Bool | Type::Str));
                        if (void && simple) || (!self.converts(&x, &y) && !self.converts(&y, &x)) {
                            self.err(Kind::TypeMismatch, e.span, &tr!("{x} and {y} cannot be compared",
                                "{x} и {y} не сравниваются"));
                        }
                        Type::Bool
                    }
                    "<" | ">" | "<=" | ">=" => {
                        let good = |t: &Type| matches!(t, Type::Int | Type::Float | Type::Str | Type::Unknown);
                        if !(good(&x) && good(&y)) {
                            self.err(Kind::TypeMismatch, e.span, &tr!("{x} {op} {y}: there is no greater or less here",
                                "{x} {op} {y}: больше и меньше тут нет"));
                        }
                        Type::Bool
                    }
                    o => self.arithmetic(o, &x, &y, e.span),
                }
            }
            ExprKind::Call(o, n, args) => self.call(o.as_deref(), n, args),
        }
    }

    fn ident(&mut self, n: &Name) -> Type {
        self.meet(n, || On::Names);
        let key = n.key();
        if key == "self" || key == "parent" {
            if self.global {
                self.err(Kind::UndefinedVariable, n.span, &tr!("a global function has no {}",
                    "в глобальной функции нет {}", n.text));
                return Type::Unknown;
            }
            return match key == "self" {
                true => Type::Object(self.name.clone()),
                false => match self.chain.get(1) {
                    Some(p) => Type::Object(p.script.name.key()),
                    None => {
                        self.err(Kind::UndefinedVariable, n.span, pick("the script has no parent",
                            "у скрипта нет родителя"));
                        Type::Unknown
                    }
                },
            };
        }
        if let Some(l) = self.local(n) {
            let (t, d) = (l.ty.clone(), l.def.clone());
            self.refer(n.span, d);
            return t;
        }
        if !self.global {
            if let Some(v) = self.src.clone().script.variables.iter().find(|v| v.name.key() == key) {
                self.refer(n.span, Def { script: self.name.clone(), span: v.name.span, kind: DefKind::Variable });
                return self.type_of(&v.ty, false);
            }
            if let Some((p, home)) = self.find_property(&self.name.clone(), &key) {
                self.refer(n.span, Def { script: home, span: p.name.span, kind: DefKind::Property });
                if !self.writing && p.auto == Auto::No && p.get.is_none() {
                    self.err(Kind::ReadOnly, n.span, &tr!("property {} is write-only",
                        "свойство {} только для записи", n.text));
                }
                return self.type_of(&p.ty, false);
            }
        }
        // The variable is declared further down in the same block: the compiler finds it too.
        if let Some((t, d)) = self.later.iter().rev().find_map(|l| l.get(&key)).cloned() {
            self.warn(Kind::UndefinedVariable, n.span, &tr!("variable {} is declared below",
                "переменная {} объявлена ниже", n.text));
            self.refer(n.span, d);
            return t;
        }
        self.err(Kind::UndefinedVariable, n.span, &tr!("no variable {}", "нет переменной {}", n.text));
        Type::Unknown
    }

    fn member(&mut self, t: &Type, n: &Name) -> Type {
        match t {
            Type::Unknown => Type::Unknown,
            Type::Array(_) if n.key() == "length" => Type::Int,
            Type::Object(s) => match self.find_property(s, &n.key()) {
                Some((p, home)) => {
                    self.refer(n.span, Def { script: home, span: p.name.span, kind: DefKind::Property });
                    if p.auto == Auto::No && p.get.is_none() {
                        self.err(Kind::ReadOnly, n.span, &tr!("property {} is write-only",
                            "свойство {} только для записи", n.text));
                    }
                    self.type_of(&p.ty, false)
                }
                None => {
                    self.err(Kind::UnknownMember, n.span, &tr!("{t} has no property {}",
                        "у {t} нет свойства {}", n.text));
                    Type::Unknown
                }
            },
            t => {
                self.err(Kind::UnknownMember, n.span, &tr!("{t} has no {}", "у {t} нет {}", n.text));
                Type::Unknown
            }
        }
    }

    /// A name before a dot that is not a variable is a script: a global function call.
    fn static_owner(&self, o: &Expr) -> Option<Name> {
        let ExprKind::Ident(n) = &o.kind else { return None };
        let key = n.key();
        let own = !self.global && (self.src.script.variables.iter().any(|v| v.name.key() == key) || self.find_property(&self.name, &key).is_some());
        let word = key == "self" || key == "parent";
        (!word && !own && self.local(n).is_none() && self.lib.contains(&key)).then(|| n.clone())
    }

    /// `GoToState` and `GetState`: built in, they are not in the sources.
    fn builtin(&mut self, n: &Name, args: &[Arg]) -> Option<Type> {
        let (want, ret) = match &*n.key() {
            "gotostate" => (1, Type::Void),
            "getstate" => (0, Type::Str),
            _ => return None,
        };
        let got: Vec<Type> = args.iter().map(|a| self.expr(&a.value)).collect();
        match got.len() == want {
            true => got.iter().zip(args).for_each(|(g, a)| self.assignable(g, &Type::Str, a.value.span)),
            false => self.err(Kind::Arguments, n.span, &tr!("the number of arguments of {} is {want}",
                "у {} аргументов {want}", n.text)),
        }
        Some(ret)
    }

    fn call(&mut self, o: Option<&Expr>, n: &Name, args: &[Arg]) -> Type {
        let key = n.key();
        if let Some(owner) = o.and_then(|o| self.static_owner(o)) {
            self.script_ref(&owner);
            self.meet(n, || On::Script(owner.key()));
            // Global functions are not inherited.
            return match self.lib.get(&owner.text).and_then(|s| Fun::find(&s, &key)) {
                Some(f) if f.f().global => self.invoke(&f, n, args),
                Some(_) => self.missing(n, args, &tr!("{} is not a global function, an object is needed",
                    "{} — не глобальная функция, нужен объект", n.text)),
                None => self.missing(n, args, &tr!("{} has no global function {}",
                    "в {} нет глобальной функции {}", owner.text, n.text)),
            };
        }
        let Some(o) = o else {
            self.meet(n, || On::Names);
            if let Some(f) = self.find_function(&self.name.clone(), &key) {
                if self.global && !f.f().global {
                    return self.missing(n, args, &tr!("{} cannot be called from a global function",
                        "из глобальной функции {} не вызвать", n.text));
                }
                // An ancestor's global functions are not visible without the script name.
                if !f.f().global || f.home() == self.name {
                    return self.invoke(&f, n, args);
                }
            }
            if !self.global
                && let Some(t) = self.builtin(n, args)
            {
                return t;
            }
            for i in self.src.clone().script.imports.clone() {
                let f = self.lib.get(&i.text).and_then(|s| Fun::find(&s, &key)).filter(|f| f.f().global);
                if let Some(f) = f {
                    return self.invoke(&f, n, args);
                }
            }
            return self.missing(n, args, &tr!("no function {}", "нет функции {}", n.text));
        };
        let t = self.expr(o);
        self.meet(n, || On::Of(t.clone()));
        match &t {
            Type::Unknown => {
                args.iter().for_each(|a| {
                    self.expr(&a.value);
                });
                Type::Unknown
            }
            Type::Array(el) if key == "find" || key == "rfind" => {
                let el = (**el).clone();
                let got: Vec<Type> = args.iter().map(|a| self.expr(&a.value)).collect();
                if got.is_empty() || got.len() > 2 {
                    self.err(Kind::Arguments, n.span, &tr!("{} has one or two arguments",
                        "у {} один или два аргумента", n.text));
                } else {
                    self.assignable(&got[0], &el, args[0].value.span);
                    if let Some(g) = got.get(1) {
                        self.assignable(g, &Type::Int, args[1].value.span);
                    }
                }
                Type::Int
            }
            Type::Object(s) => match self.find_function(s, &key) {
                Some(f) if !f.f().global => self.invoke(&f, n, args),
                Some(_) => self.missing(n, args, &tr!("{} is a global function, no object is needed",
                    "{} — глобальная функция, объект не нужен", n.text)),
                None => match self.builtin(n, args) {
                    Some(t) => t,
                    None => self.missing(n, args, &tr!("{t} has no function {}", "у {t} нет функции {}", n.text)),
                },
            },
            t => self.missing(n, args, &tr!("{t} has no function {}", "у {t} нет функции {}", n.text)),
        }
    }

    fn missing(&mut self, n: &Name, args: &[Arg], text: &str) -> Type {
        self.err(Kind::UnknownMember, n.span, text);
        for a in args {
            self.expr(&a.value);
        }
        Type::Unknown
    }

    fn invoke(&mut self, f: &Fun, n: &Name, args: &[Arg]) -> Type {
        self.refer(n.span, Def { script: f.home(), span: f.f().name.span, kind: DefKind::Function });
        let mut given = vec![false; f.f().params.len()];
        let mut named = false;
        for (i, a) in args.iter().enumerate() {
            let got = self.expr(&a.value);
            named |= a.name.is_some();
            if named && a.name.is_none() {
                self.err(Kind::Arguments, a.value.span, pick("after an argument with a name the rest must have names too",
                    "после аргумента с именем остальные — тоже с именами"));
            }
            let at = match &a.name {
                Some(x) => f.f().params.iter().position(|p| p.name.key() == x.key()),
                None => Some(i).filter(|i| *i < given.len()),
            };
            let Some(at) = at else {
                let t = match &a.name {
                    Some(x) => tr!("{} has no parameter {}", "у {} нет параметра {}", n.text, x.text),
                    None => tr!("{} is given too many arguments: {}", "у {} параметров {}", n.text, given.len()),
                };
                self.err(Kind::Arguments, a.value.span, &t);
                continue;
            };
            if std::mem::replace(&mut given[at], true) {
                self.err(Kind::Arguments, a.value.span, pick("the parameter is already given", "параметр уже задан"));
            }
            let want = self.type_of(&f.f().params[at].ty, false);
            self.assignable(&got, &want, a.value.span);
        }
        let lack: Vec<&str> = f.f().params.iter().zip(&given).filter(|(p, g)| !**g && p.default.is_none()).map(|(p, _)| &*p.name.text).collect();
        if !lack.is_empty() {
            self.err(Kind::Arguments, n.span, &tr!("{}: missing {}",
                "{}: не хватает {}", n.text, lack.join(", ")));
        }
        match &f.f().ret {
            Some(t) => self.type_of(t, false),
            None => Type::Void,
        }
    }
}
