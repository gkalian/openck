//! The xEdit definition evaluator.
//!
//! The body of `TwbGameDefTES5.Define` is a sequence of assignments `wbX := <expression>` and calls
//! `RegisterRecordDef(...)`. Assignments are not executed right away: the expression and place are remembered, and the
//! value is computed on demand (only what the chosen records need). An identifier in an
//! expression refers to the last assignment before that place.
//!
//! Helper functions from the definition units are inlined with their arguments; `wbInterface` functions
//! are inlined only if the body is a single `Result := <call>` without `.Create`; the others are "leaves":
//! they become [`Def`] nodes with the constructor name and arguments by parameter name. `convert`
//! understands their meaning.
//!
//! An evaluation error is a [`V::Err`] value (with a place). It propagates and becomes a real
//! error where the value is needed: in an `if` condition, in a record signature, in the converter. This way arguments
//! we do not need (display flags and the like) do not get in the way, and needed ones are not silently lost.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::lex::Pos;
use crate::parse::{Expr, Stmt};
use crate::units::{Func, World};

#[derive(Clone, Debug)]
pub enum V {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Sig([u8; 4]),
    Arr(Vec<V>),
    /// A value of an enumerated type: type, name (lowercase), ordinal.
    Enum(String, String, i64),
    /// A function reference (a callback).
    Func(String),
    /// A parsed anonymous function with captured local variables.
    Lambda(Rc<Closure>),
    Def(Rc<Def>),
    Err(Rc<str>),
}

#[derive(Debug)]
pub struct Closure {
    pub name: String,
    pub params: Vec<String>,
    pub body: Stmt,
    pub captured: HashMap<String, V>,
}

/// A leaf node: a call of a `wbInterface` constructor.
#[derive(Debug)]
pub struct Def {
    /// The constructor name in lowercase (`wbsubrecord`, `wbinteger`…).
    pub ctor: String,
    /// Overload parameters and values (with defaults filled in).
    pub args: Vec<(String, V)>,
    /// Chained method calls: `.SetRequired`, `.IncludeFlag(...)`.
    pub calls: Vec<(String, Vec<V>)>,
    pub pos: Pos,
}

impl Def {
    pub fn arg(&self, name: &str) -> Option<&V> {
        self.args.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
}

fn err(pos: Option<&Pos>, m: impl std::fmt::Display) -> V {
    match pos {
        Some(p) => V::Err(Rc::from(format!("{p}: {m}"))),
        None => V::Err(Rc::from(m.to_string())),
    }
}

/// A record registration in `Define`.
pub struct Reg {
    /// The place in `Define`.
    pub at: usize,
    pub sig: [u8; 4],
    /// A RegisterRecordDef call with a method chain.
    pub call: Expr,
    /// The method's arguments, if the registration is inside a method like `ReferenceRecord`.
    pub locals: HashMap<String, V>,
}

/// Remembered assignments and record registrations from `Define`.
#[derive(Default)]
pub struct DefineTable {
    vars: HashMap<String, Vec<(usize, Expr)>>,
    pub records: Vec<Reg>,
    /// Statements we do not execute (for the report).
    pub skipped: Vec<String>,
}

pub struct Eval<'w> {
    w: &'w World,
    /// Index of the `wbInterface` unit (only simple bodies of its functions are inlined).
    iface_unit: usize,
    table: RefCell<DefineTable>,
    memo: RefCell<HashMap<(String, usize), V>>,
    bodies: RefCell<HashMap<usize, Rc<Result<Stmt, String>>>>,
    depth: RefCell<u32>,
    /// Game capabilities for gmSSE (`caps::compute`).
    caps: Vec<String>,
}

struct Env {
    locals: HashMap<String, V>,
    /// The place in `Define` relative to which global variables are looked up.
    dpos: usize,
}

enum Flow {
    Normal,
    Exit,
}

/// Flow in `Stmt::Call`: the root of the method chain `x.A(...).B`, if it is a variable.
fn chain_root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Call(f, _, _) => match f.as_ref() {
            Expr::Member(o, _, _) => chain_root_inner(o),
            _ => None,
        },
        Expr::Member(o, _, _) => chain_root_inner(o),
        _ => None,
    }
}

fn chain_root_inner(e: &Expr) -> Option<&str> {
    match e {
        Expr::Ident(n, _) => Some(n),
        Expr::Call(f, _, _) => match f.as_ref() {
            Expr::Member(o, _, _) => chain_root_inner(o),
            _ => None,
        },
        Expr::Member(o, _, _) => chain_root_inner(o),
        _ => None,
    }
}

/// The innermost call of the chain `F(args).M1(..).M2`: `F` and its arguments.
/// A body of a single `RegisterRecordDef`/`RegisterRefRecordDef` call: that call.
fn single_register(body: &Stmt) -> Option<Expr> {
    let mut calls = Vec::new();
    fn collect<'a>(s: &'a Stmt, out: &mut Vec<&'a Stmt>) {
        match s {
            Stmt::Block(v) => v.iter().for_each(|x| collect(x, out)),
            Stmt::Empty => {}
            other => out.push(other),
        }
    }
    collect(body, &mut calls);
    match calls.as_slice() {
        [Stmt::Call(e, _)]
            if chain_head(e).is_some_and(|(f, _)| {
                f.eq_ignore_ascii_case("RegisterRecordDef")
                    || f.eq_ignore_ascii_case("RegisterRefRecordDef")
            }) =>
        {
            Some(e.clone())
        }
        _ => None,
    }
}

fn chain_head(e: &Expr) -> Option<(&str, &[Expr])> {
    match e {
        Expr::Call(f, args, _) => match f.as_ref() {
            Expr::Ident(n, _) => Some((n, args)),
            Expr::Member(o, _, _) => chain_head(o),
            _ => None,
        },
        Expr::Member(o, _, _) => chain_head(o),
        Expr::As(o) => chain_head(o),
        _ => None,
    }
}

impl<'w> Eval<'w> {
    pub fn new(w: &'w World, iface_unit: usize, define: &Func) -> Result<Self, String> {
        let ev = Eval {
            w,
            iface_unit,
            table: RefCell::new(DefineTable::default()),
            memo: RefCell::new(HashMap::new()),
            bodies: RefCell::new(HashMap::new()),
            depth: RefCell::new(0),
            caps: crate::caps::compute(w, "gmSSE")?,
        };
        let body = w.parse_body(define)?;
        let mut seq = 0usize;
        ev.walk_define(&body, &mut seq)?;
        Ok(ev)
    }

    /// The game capabilities `Define` was evaluated with.
    pub fn caps(&self) -> &[String] {
        &self.caps
    }

    pub fn skipped(&self) -> Vec<String> {
        self.table.borrow().skipped.clone()
    }

    fn walk_define(&self, s: &Stmt, seq: &mut usize) -> Result<(), String> {
        *seq += 1;
        let here = *seq;
        match s {
            Stmt::Empty => {}
            Stmt::Block(v) => {
                for x in v {
                    self.walk_define(x, seq)?;
                }
            }
            Stmt::Assign(Expr::Ident(n, _), e, _) | Stmt::Var(n, Some(e), _) => {
                self.table
                    .borrow_mut()
                    .vars
                    .entry(n.to_ascii_lowercase())
                    .or_default()
                    .push((here, e.clone()));
            }
            Stmt::Assign(_, _, pos) => self.skip(format!("{pos}: присваивание не переменной")),
            Stmt::Var(..) => {}
            Stmt::Call(e, pos) => {
                if let Some((f, args)) = chain_head(e)
                    && (f.eq_ignore_ascii_case("RegisterRecordDef")
                        || f.eq_ignore_ascii_case("RegisterRefRecordDef"))
                {
                    let env = Env {
                        locals: HashMap::new(),
                        dpos: here,
                    };
                    let sig = match args.first().map(|a| self.eval(a, &env)) {
                        Some(V::Sig(s)) => s,
                        other => {
                            return Err(format!(
                                "{pos}: сигнатура записи не вычислилась: {other:?}"
                            ));
                        }
                    };
                    self.table.borrow_mut().records.push(Reg {
                        at: here,
                        sig,
                        call: e.clone(),
                        locals: HashMap::new(),
                    });
                } else if let Some((f, args)) = chain_head(e)
                    && let Some(m) = self.w.find_method("TwbGameDefTES5", f)
                    && let Ok(body) = self.w.parse_body(m)
                    && let Some(call) = single_register(&body)
                {
                    // A game method whose body is a single registration (`ReferenceRecord(PGRE, ...)`):
                    // a registration with the call's arguments as parameters.
                    let env = Env {
                        locals: HashMap::new(),
                        dpos: here,
                    };
                    let locals: HashMap<String, V> = m
                        .params
                        .iter()
                        .zip(args)
                        .map(|(p, a)| (p.name.clone(), self.eval(a, &env)))
                        .collect();
                    let env = Env {
                        locals: locals.clone(),
                        dpos: here,
                    };
                    let sig = match chain_head(&call)
                        .and_then(|(_, a)| a.first())
                        .map(|a| self.eval(a, &env))
                    {
                        Some(V::Sig(s)) => s,
                        other => {
                            return Err(format!(
                                "{pos}: сигнатура записи не вычислилась: {}",
                                other.as_ref().map(brief).unwrap_or_default()
                            ));
                        }
                    };
                    self.table.borrow_mut().records.push(Reg {
                        at: here,
                        sig,
                        call,
                        locals,
                    });
                } else if let Some(root) = chain_root(e) {
                    // `wbX.SetRequired;` is treated as the assignment `wbX := wbX.SetRequired`.
                    self.table
                        .borrow_mut()
                        .vars
                        .entry(root.to_ascii_lowercase())
                        .or_default()
                        .push((here, e.clone()));
                } else {
                    self.skip(format!("{pos}: вызов {:?}", chain_head(e).map(|h| h.0)));
                }
            }
            Stmt::If(c, a, b, pos) => {
                let env = Env {
                    locals: HashMap::new(),
                    dpos: here,
                };
                match self.eval(c, &env) {
                    V::Bool(true) => self.walk_define(a, seq)?,
                    V::Bool(false) => {
                        if let Some(b) = b {
                            self.walk_define(b, seq)?;
                        }
                    }
                    other => {
                        return Err(format!("{pos}: условие не вычислилось: {}", brief(&other)));
                    }
                }
            }
            Stmt::Case(e, arms, els, pos) => {
                let env = Env {
                    locals: HashMap::new(),
                    dpos: here,
                };
                let v = self.eval(e, &env);
                if let V::Err(m) = v {
                    return Err(format!("{pos}: case: {m}"));
                }
                let mut hit = None;
                'arms: for (labels, st) in arms {
                    for l in labels {
                        if self.case_match(&v, l, &env)? {
                            hit = Some(st);
                            break 'arms;
                        }
                    }
                }
                match hit {
                    Some(st) => self.walk_define(st, seq)?,
                    None => {
                        for st in els {
                            self.walk_define(st, seq)?;
                        }
                    }
                }
            }
            Stmt::For(_, _, _, _, _, pos) => self.skip(format!("{pos}: цикл for")),
            Stmt::Try(v) => {
                for x in v {
                    self.walk_define(x, seq)?;
                }
            }
        }
        Ok(())
    }

    fn skip(&self, m: String) {
        self.table.borrow_mut().skipped.push(m);
    }

    fn case_match(&self, v: &V, label: &Expr, env: &Env) -> Result<bool, String> {
        if let Expr::Range(a, b) = label {
            let (V::Int(a), V::Int(b), V::Int(x)) =
                (self.eval(a, env), self.eval(b, env), v.clone())
            else {
                return Err(format!("{:?}: диапазон case не целый", label.pos()));
            };
            return Ok(a <= x && x <= b);
        }
        let l = self.eval(label, env);
        match eq(v, &l) {
            Some(b) => Ok(b),
            None => Err(format!("{:?}: метка case не сравнилась", label.pos())),
        }
    }

    /// Signatures of all registered records in registration order (repeated ones once).
    pub fn record_sigs(&self) -> Vec<[u8; 4]> {
        let mut v: Vec<[u8; 4]> = Vec::new();
        for r in &self.table.borrow().records {
            if !v.contains(&r.sig) {
                v.push(r.sig);
            }
        }
        v
    }

    /// Evaluate a record registration.
    pub fn record(&self, sig: [u8; 4]) -> Option<V> {
        let (here, e, locals) = {
            let t = self.table.borrow();
            let r = t.records.iter().rev().find(|r| r.sig == sig)?;
            (r.at, r.call.clone(), r.locals.clone())
        };
        let env = Env { locals, dpos: here };
        Some(self.eval(&e, &env))
    }

    fn global(&self, name: &str, dpos: usize, pos: &Pos) -> Option<V> {
        let (at, e) = {
            let t = self.table.borrow();
            let v = t.vars.get(name)?;
            let (at, e) = v.iter().rev().find(|(s, _)| *s < dpos)?;
            (*at, e.clone())
        };
        let key = (name.to_string(), at);
        if let Some(v) = self.memo.borrow().get(&key) {
            return Some(v.clone());
        }
        self.memo.borrow_mut().insert(
            key.clone(),
            err(Some(pos), format!("циклическая ссылка на {name}")),
        );
        let env = Env {
            locals: HashMap::new(),
            dpos: at,
        };
        let r = self.eval(&e, &env);
        self.memo.borrow_mut().insert(key, r.clone());
        Some(r)
    }

    fn eval(&self, e: &Expr, env: &Env) -> V {
        match e {
            Expr::Int(v) => V::Int(*v),
            Expr::Float(v) => V::Float(*v),
            Expr::Str(s) => V::Str(s.clone()),
            Expr::Ident(n, pos) => self.ident(n, env, pos),
            Expr::As(e) => self.eval(e, env),
            Expr::Lambda(p, parsed) => match parsed.as_ref() {
                Some((params, body)) => V::Lambda(Rc::new(Closure {
                    name: format!("<анонимная функция {p}>"),
                    params: params.clone(),
                    body: body.clone(),
                    captured: env.locals.clone(),
                })),
                None => V::Func(format!("<анонимная функция {p}>")),
            },
            Expr::Set(items, _) => {
                let mut out = Vec::new();
                for it in items {
                    match it {
                        Expr::Range(a, b) => match (self.eval(a, env), self.eval(b, env)) {
                            (V::Int(a), V::Int(b)) => out.extend((a..=b).map(V::Int)),
                            _ => return err(it.pos(), "диапазон в [...] не целый"),
                        },
                        _ => out.push(self.eval(it, env)),
                    }
                }
                V::Arr(out)
            }
            Expr::Range(..) => err(e.pos(), "диапазон вне [...]"),
            Expr::Call(f, args, pos) => match f.as_ref() {
                // `Assigned(wbX)`: whether there was an assignment before this place.
                Expr::Ident(n, _) if n.eq_ignore_ascii_case("assigned") => match args.as_slice() {
                    [Expr::Ident(v, vpos)] => {
                        let l = v.to_ascii_lowercase();
                        let val = match env.locals.get(&l) {
                            Some(x) => x.clone(),
                            None => self.global(&l, env.dpos, vpos).unwrap_or(V::Nil),
                        };
                        match val {
                            V::Nil => V::Bool(false),
                            V::Err(m) => V::Err(m),
                            _ => V::Bool(true),
                        }
                    }
                    _ => err(Some(pos), "Assigned не от переменной"),
                },
                Expr::Ident(n, _) => {
                    let args: Vec<V> = args.iter().map(|a| self.eval(a, env)).collect();
                    if let Some(V::Lambda(c)) = env.locals.get(&n.to_ascii_lowercase()) {
                        return self.call_closure(c, args, env, pos);
                    }
                    self.call(n, args, env, pos)
                }
                // `wb<T>.Iff(condition, a, b)`.
                Expr::Member(o, m, _)
                    if m.eq_ignore_ascii_case("iff")
                        && matches!(o.as_ref(), Expr::Ident(n, _) if n.to_ascii_lowercase().starts_with("wb<")) =>
                {
                    match args.as_slice() {
                        [c, a, b] => match self.eval(c, env) {
                            V::Bool(true) => self.eval(a, env),
                            V::Bool(false) => self.eval(b, env),
                            V::Err(m) => V::Err(m),
                            other => err(Some(pos), format!("Iff: условие {}", brief(&other))),
                        },
                        _ => err(Some(pos), "Iff: нужно 3 аргумента"),
                    }
                }
                Expr::Member(o, m, _) => {
                    let obj = self.eval(o, env);
                    let args: Vec<V> = args.iter().map(|a| self.eval(a, env)).collect();
                    self.method(obj, m, args, pos)
                }
                _ => err(Some(pos), "вызов не по имени"),
            },
            // `DefineOptions.X` is xEdit's TwbGameDefineOptions.Defaults: SimpleRecords, HideLargeSubrecords,
            // DecodeTextureHashes are true, the rest false; Collapse (display only) is empty.
            Expr::Member(o, m, pos) if matches!(o.as_ref(), Expr::Ident(n, _) if n.eq_ignore_ascii_case("defineoptions")) => {
                match m.to_ascii_lowercase().as_str() {
                    "collapse" => V::Arr(vec![]),
                    "simplerecords" | "hidelargesubrecords" | "decodetexturehashes" => {
                        V::Bool(true)
                    }
                    "allowedithedrversion" => V::Bool(false),
                    other => err(Some(pos), format!("DefineOptions.{other}")),
                }
            }
            Expr::Member(o, m, pos) => {
                let obj = self.eval(o, env);
                self.method(obj, m, vec![], pos)
            }
            Expr::Index(o, idx, pos) => match (self.eval(o, env), idx.as_slice()) {
                (V::Arr(a), [i]) => match self.eval(i, env) {
                    V::Int(i) => a
                        .get(i as usize)
                        .cloned()
                        .unwrap_or_else(|| err(Some(pos), "индекс вне массива")),
                    _ => err(Some(pos), "индекс не целый"),
                },
                (V::Err(m), _) => V::Err(m),
                _ => err(Some(pos), "индексирование не поддерживается"),
            },
            Expr::Un(op, a, pos) => {
                if *op == "@" {
                    return match a.as_ref() {
                        Expr::Ident(n, _) => V::Func(n.to_ascii_lowercase()),
                        _ => err(Some(pos), "@ не от имени"),
                    };
                }
                match (*op, self.eval(a, env)) {
                    (_, V::Err(m)) => V::Err(m),
                    ("-", V::Int(v)) => V::Int(-v),
                    ("-", V::Float(v)) => V::Float(-v),
                    ("+", v @ (V::Int(_) | V::Float(_))) => v,
                    ("not", V::Bool(b)) => V::Bool(!b),
                    ("not", V::Int(v)) => V::Int(!v),
                    (op, v) => err(Some(pos), format!("унарный {op} к {}", brief(&v))),
                }
            }
            Expr::Bin(op, a, b, pos) => self.bin(op, self.eval(a, env), self.eval(b, env), pos),
        }
    }

    fn bin(&self, op: &str, a: V, b: V, pos: &Pos) -> V {
        use V::*;
        match (op, a, b) {
            (_, Err(m), _) | (_, _, Err(m)) => Err(m),
            ("+", Int(a), Int(b)) => Int(a + b),
            ("-", Int(a), Int(b)) => Int(a - b),
            ("*", Int(a), Int(b)) => Int(a * b),
            ("div", Int(a), Int(b)) if b != 0 => Int(a / b),
            ("mod", Int(a), Int(b)) if b != 0 => Int(a % b),
            ("shl", Int(a), Int(b)) => Int(a << b),
            ("shr", Int(a), Int(b)) => Int(((a as u64) >> b) as i64),
            ("and", Int(a), Int(b)) => Int(a & b),
            ("or", Int(a), Int(b)) => Int(a | b),
            ("xor", Int(a), Int(b)) => Int(a ^ b),
            ("and", Bool(a), Bool(b)) => Bool(a && b),
            ("or", Bool(a), Bool(b)) => Bool(a || b),
            ("xor", Bool(a), Bool(b)) => Bool(a ^ b),
            ("+", Str(a), Str(b)) => Str(a + &b),
            ("+", Float(a), Float(b)) => Float(a + b),
            ("-", Float(a), Float(b)) => Float(a - b),
            ("*", Float(a), Float(b)) => Float(a * b),
            ("/", Float(a), Float(b)) => Float(a / b),
            ("/", Int(a), Int(b)) => Float(a as f64 / b as f64),
            ("in", x, Arr(set)) => {
                let mut found = false;
                for s in &set {
                    match eq(&x, s) {
                        Some(true) => found = true,
                        Some(false) => {}
                        None => return err(Some(pos), "in: несравнимые значения"),
                    }
                }
                Bool(found)
            }
            (op @ ("=" | "<>"), a, b) => match eq(&a, &b) {
                Some(r) => Bool(r == (op == "=")),
                None => err(
                    Some(pos),
                    format!("сравнение {} {op} {}", brief(&a), brief(&b)),
                ),
            },
            (op @ ("<" | ">" | "<=" | ">="), Int(a), Int(b)) => Bool(match op {
                "<" => a < b,
                ">" => a > b,
                "<=" => a <= b,
                _ => a >= b,
            }),
            (op, a, b) => err(
                Some(pos),
                format!("операция {} {op} {}", brief(&a), brief(&b)),
            ),
        }
    }

    fn ident(&self, n: &str, env: &Env, pos: &Pos) -> V {
        let l = n.trim_start_matches('&').to_ascii_lowercase();
        if let Some(v) = env.locals.get(&l) {
            return v.clone();
        }
        match l.as_str() {
            "true" => return V::Bool(true),
            "false" => return V::Bool(false),
            "nil" => return V::Nil,
            // The game mode is fixed (ADR-0012): Skyrim Special Edition.
            "gamemode" | "wbgamemode" => {
                return match self.w.enums.get("gmsse") {
                    Some((ty, o)) => V::Enum(ty.clone(), "gmsse".into(), *o),
                    None => err(Some(pos), "нет значения gmSSE"),
                };
            }
            // TwbGameDef properties for SSE (GetIsSkyrim/GetIsSkyrimSE in wbInterface).
            "isskyrim" | "isskyrimse" => return V::Bool(true),
            "ismorrowind" | "isoblivion" | "isoblivionr" | "isfallout3" | "isfalloutnv"
            | "isfallout4" | "isfallout76" | "isstarfield" => return V::Bool(false),
            // TwbGameDef.ComputeCapabilities(gmSSE) without user settings.
            "capabilities" | "gdcapabilities" => {
                let mut v = Vec::new();
                for c in &self.caps {
                    match self.w.enums.get(c) {
                        Some((ty, o)) => v.push(V::Enum(ty.clone(), c.clone(), *o)),
                        None => return err(Some(pos), format!("нет значения {c}")),
                    }
                }
                return V::Arr(v);
            }
            _ => {}
        }
        if let Some(v) = self.global(&l, env.dpos, pos) {
            return v;
        }
        if let Some((ty, e)) = self.w.consts.get(&l) {
            let v = self.eval(e, env);
            return match (ty.as_deref(), v) {
                (Some("twbsignature"), V::Str(s)) => match sig_of(&s) {
                    Some(s) => V::Sig(s),
                    None => err(Some(pos), format!("сигнатура {n} не из 4 байт")),
                },
                (_, v) => v,
            };
        }
        if let Some((ty, o)) = self.w.enums.get(&l) {
            return V::Enum(ty.clone(), l, *o);
        }
        // `property ActorValueEnum: IwbEnumDef read gdActorValueEnum;`: read the field or getter.
        if let Some(target) = self.w.props.get(&l)
            && *target != l
        {
            return self.ident(target, env, pos);
        }
        if let Some(cands) = self.w.by_name.get(&l) {
            // A function without parentheses: a call, if it can be called without arguments and is not a callback.
            let callable = cands.iter().any(|&i| {
                let f = &self.w.funcs[i];
                f.is_function && f.params.iter().all(|p| p.default.is_some())
            });
            if callable {
                return self.call(n, vec![], env, pos);
            }
            return V::Func(l);
        }
        err(Some(pos), format!("неизвестный идентификатор {n}"))
    }

    fn method(&self, obj: V, m: &str, args: Vec<V>, pos: &Pos) -> V {
        match obj {
            // A definition's `.Name` property is its name.
            V::Def(d) if m.eq_ignore_ascii_case("name") && args.is_empty() => {
                match d.arg("aname") {
                    Some(v @ V::Str(_)) => v.clone(),
                    _ => V::Str(String::new()),
                }
            }
            V::Def(d) => {
                let mut calls = d.calls.clone();
                calls.push((m.to_ascii_lowercase(), args));
                V::Def(Rc::new(Def {
                    ctor: d.ctor.clone(),
                    args: d.args.clone(),
                    calls,
                    pos: d.pos.clone(),
                }))
            }
            V::Err(e) => V::Err(e),
            other => err(Some(pos), format!(".{m} у значения {}", brief(&other))),
        }
    }

    fn call(&self, name: &str, args: Vec<V>, env: &Env, pos: &Pos) -> V {
        let l = name.to_ascii_lowercase();
        if let Some(v) = self.native(&l, &args, pos) {
            return v;
        }
        let Some(cands) = self.w.by_name.get(&l) else {
            return err(Some(pos), format!("неизвестная функция {name}"));
        };
        let mut best: Option<(i32, usize)> = None;
        for &i in cands {
            if let Some(s) = self.score(&self.w.funcs[i], &args)
                && best.is_none_or(|(b, _)| s > b)
            {
                best = Some((s, i));
            }
        }
        let Some((_, fi)) = best else {
            return err(
                Some(pos),
                format!("нет подходящей перегрузки {name} для {}", brief_list(&args)),
            );
        };
        let f = &self.w.funcs[fi];
        // Binding arguments to parameters; defaults are evaluated in the global context.
        let mut bound = Vec::with_capacity(f.params.len());
        for (k, p) in f.params.iter().enumerate() {
            let v = match args.get(k) {
                Some(v) => v.clone(),
                None => self.eval(
                    p.default.as_ref().unwrap(),
                    &Env {
                        locals: HashMap::new(),
                        dpos: env.dpos,
                    },
                ),
            };
            bound.push((p.name.clone(), v));
        }
        if let Some(body) = self.inline_body(fi) {
            let mut d = self.depth.borrow_mut();
            *d += 1;
            if *d > 200 {
                *d -= 1;
                return err(Some(pos), "слишком глубокая подстановка");
            }
            drop(d);
            let mut local = Env {
                locals: bound.into_iter().collect(),
                dpos: env.dpos,
            };
            local.locals.insert("result".into(), V::Nil);
            let r = match self.exec(&body, &mut local) {
                Ok(_) => local.locals.remove("result").unwrap_or(V::Nil),
                Err(m) => V::Err(Rc::from(format!("{m}\n  при подстановке {name} из {pos}"))),
            };
            *self.depth.borrow_mut() -= 1;
            return r;
        }
        V::Def(Rc::new(Def {
            ctor: l,
            args: bound,
            calls: vec![],
            pos: pos.clone(),
        }))
    }

    fn call_closure(&self, c: &Closure, args: Vec<V>, env: &Env, pos: &Pos) -> V {
        if args.len() != c.params.len() {
            return err(
                Some(pos),
                format!(
                    "{}: {} аргументов вместо {}",
                    c.name,
                    args.len(),
                    c.params.len()
                ),
            );
        }
        let mut local = Env {
            locals: c.captured.clone(),
            dpos: env.dpos,
        };
        for (p, a) in c.params.iter().zip(args) {
            local.locals.insert(p.clone(), a);
        }
        local.locals.insert("result".into(), V::Nil);
        match self.exec(&c.body, &mut local) {
            Ok(_) => local.locals.remove("result").unwrap_or(V::Nil),
            Err(m) => V::Err(Rc::from(format!("{m}\n  в {}", c.name))),
        }
    }

    /// A body to inline, or `None` (a leaf).
    fn inline_body(&self, fi: usize) -> Option<Rc<Stmt>> {
        let f = &self.w.funcs[fi];
        f.body?;
        let cached = self.bodies.borrow().get(&fi).cloned();
        let parsed = match cached {
            Some(p) => p,
            None => {
                let p = Rc::new(self.w.parse_body(f));
                self.bodies.borrow_mut().insert(fi, p.clone());
                p
            }
        };
        let body = match parsed.as_ref() {
            Ok(b) => b,
            // A definition unit body we did not parse cannot be inlined, and a leaf
            // is wrong too: let the converter say "unknown constructor" with this name.
            Err(_) => return None,
        };
        if f.unit == self.iface_unit {
            // Only `Result := <call>` without `.Create` is inlined.
            let Stmt::Block(v) = body else { return None };
            let v: Vec<&Stmt> = v.iter().filter(|s| !matches!(s, Stmt::Empty)).collect();
            let [Stmt::Assign(Expr::Ident(r, _), e, _)] = v.as_slice() else {
                return None;
            };
            if !r.eq_ignore_ascii_case("result") || has_create(e) || chain_head(e).is_none() {
                return None;
            }
        }
        Some(Rc::new(body.clone()))
    }

    fn exec(&self, s: &Stmt, env: &mut Env) -> Result<Flow, String> {
        match s {
            Stmt::Empty => {}
            Stmt::Block(v) => {
                for x in v {
                    if let Flow::Exit = self.exec(x, env)? {
                        return Ok(Flow::Exit);
                    }
                }
            }
            Stmt::Assign(Expr::Ident(n, _), e, pos) | Stmt::Var(n, Some(e), pos) => {
                let l = n.to_ascii_lowercase();
                // We do not parse a function's `var` section: the first assignment creates the variable.
                let _ = pos;
                let v = self.eval(e, env);
                env.locals.insert(l, v);
            }
            Stmt::Var(n, None, _) => {
                env.locals.insert(n.to_ascii_lowercase(), V::Nil);
            }
            Stmt::Assign(Expr::Index(arr, idx, _), e, pos) => {
                let (Expr::Ident(n, _), [i]) = (arr.as_ref(), idx.as_slice()) else {
                    return Err(format!("{pos}: сложное присваивание элементу"));
                };
                let l = n.to_ascii_lowercase();
                let V::Int(i) = self.eval(i, env) else {
                    return Err(format!("{pos}: индекс не целый"));
                };
                let v = self.eval(e, env);
                match env.locals.get_mut(&l) {
                    Some(V::Arr(a)) if (i as usize) < a.len() => a[i as usize] = v,
                    _ => return Err(format!("{pos}: {n}[{i}] вне массива")),
                }
            }
            Stmt::Assign(_, _, pos) => return Err(format!("{pos}: сложное присваивание")),
            Stmt::Call(e, pos) => {
                if let Expr::Ident(n, _) = e
                    && n.eq_ignore_ascii_case("exit")
                {
                    return Ok(Flow::Exit);
                }
                if let Expr::Call(f, a, _) = e
                    && let Expr::Ident(n, _) = f.as_ref()
                    && n.eq_ignore_ascii_case("setlength")
                    && let [Expr::Ident(v, _), len] = a.as_slice()
                {
                    let V::Int(len) = self.eval(len, env) else {
                        return Err(format!("{pos}: SetLength не от целого"));
                    };
                    let l = v.to_ascii_lowercase();
                    let mut arr = match env.locals.remove(&l) {
                        Some(V::Arr(a)) => a,
                        _ => Vec::new(),
                    };
                    arr.resize(len.max(0) as usize, V::Nil);
                    env.locals.insert(l, V::Arr(arr));
                    return Ok(Flow::Normal);
                }
                if let Expr::Call(f, a, _) = e
                    && let Expr::Ident(n, _) = f.as_ref()
                    && n.eq_ignore_ascii_case("exit")
                {
                    let v = a.first().map(|x| self.eval(x, env)).unwrap_or(V::Nil);
                    env.locals.insert("result".into(), v);
                    return Ok(Flow::Exit);
                }
                // Assert(condition, message): a false condition is an error in the xEdit definition.
                if let Expr::Call(f, a, _) = e
                    && let Expr::Ident(n, _) = f.as_ref()
                    && n.eq_ignore_ascii_case("assert")
                {
                    return match a.first().map(|x| self.eval(x, env)) {
                        Some(V::Bool(true)) => Ok(Flow::Normal),
                        other => Err(format!(
                            "{pos}: Assert не выполнен: {}",
                            other.as_ref().map(brief).unwrap_or_default()
                        )),
                    };
                }
                match chain_root(e) {
                    Some(r) if env.locals.contains_key(&r.to_ascii_lowercase()) => {
                        let v = self.eval(e, env);
                        env.locals.insert(r.to_ascii_lowercase(), v);
                    }
                    _ => return Err(format!("{pos}: вызов процедуры не поддерживается")),
                }
            }
            Stmt::If(c, a, b, pos) => match self.eval(c, env) {
                V::Bool(true) => return self.exec(a, env),
                V::Bool(false) => {
                    if let Some(b) = b {
                        return self.exec(b, env);
                    }
                }
                other => return Err(format!("{pos}: условие не вычислилось: {}", brief(&other))),
            },
            Stmt::Case(e, arms, els, pos) => {
                let v = self.eval(e, env);
                if let V::Err(m) = v {
                    return Err(format!("{pos}: case: {m}"));
                }
                for (labels, st) in arms {
                    for l in labels {
                        if self.case_match(&v, l, env)? {
                            return self.exec(st, env);
                        }
                    }
                }
                for st in els {
                    if let Flow::Exit = self.exec(st, env)? {
                        return Ok(Flow::Exit);
                    }
                }
            }
            Stmt::Try(v) => {
                for x in v {
                    if let Flow::Exit = self.exec(x, env)? {
                        return Ok(Flow::Exit);
                    }
                }
            }
            Stmt::For(var, a, b, down, body, pos) => {
                let (V::Int(a), V::Int(b)) = (self.eval(a, env), self.eval(b, env)) else {
                    return Err(format!("{pos}: границы for не целые"));
                };
                let l = var.to_ascii_lowercase();
                let range: Vec<i64> = if *down {
                    (b..=a).rev().collect()
                } else {
                    (a..=b).collect()
                };
                for i in range {
                    env.locals.insert(l.clone(), V::Int(i));
                    if let Flow::Exit = self.exec(body, env)? {
                        return Ok(Flow::Exit);
                    }
                }
            }
        }
        Ok(Flow::Normal)
    }

    /// Built-in functions that are easier to evaluate here than to inline.
    fn native(&self, l: &str, args: &[V], pos: &Pos) -> Option<V> {
        Some(match (l, args) {
            ("ord", [V::Str(s)]) if s.chars().count() == 1 => {
                V::Int(s.chars().next().unwrap() as i64)
            }
            ("ord", [V::Enum(_, _, o)]) => V::Int(*o),
            ("ord", [V::Bool(b)]) => V::Int(*b as i64),
            ("ord", [V::Int(v)]) => V::Int(*v),
            ("chr", [V::Int(v)]) => V::Str(char::from_u32(*v as u32)?.to_string()),
            ("inttostr", [V::Int(v)]) => V::Str(v.to_string()),
            ("sametext", [V::Str(a), V::Str(b)]) => V::Bool(a.eq_ignore_ascii_case(b)),
            ("ifthen", [V::Bool(c), a, b]) => {
                if *c {
                    a.clone()
                } else {
                    b.clone()
                }
            }
            ("length", [V::Arr(a)]) => V::Int(a.len() as i64),
            ("length", [V::Str(a)]) => V::Int(a.chars().count() as i64),
            ("low", [V::Arr(_)]) => V::Int(0),
            ("high", [V::Arr(a)]) => V::Int(a.len() as i64 - 1),
            ("wbsparseflags", [V::Arr(list), rest @ ..]) => {
                let unknowns = matches!(rest.first(), Some(V::Bool(true)));
                let size = match rest.get(1) {
                    Some(V::Int(n)) => *n as usize,
                    _ => 32,
                };
                sparse_flags(list, unknowns, size).unwrap_or_else(|m| err(Some(pos), m))
            }
            // External files (for example, `...MapMarkers.txt`) are not read: the import is reproducible.
            ("fileexists", [_]) => V::Bool(false),
            // Branches by game: we are always SSE (ADR-0012).
            ("issse" | "istes5", [a, _]) => a.clone(),
            (
                "iscs" | "ishnvse" | "istes3" | "istes4" | "istes4r" | "istes4fo3" | "isfo3"
                | "isfnv" | "isfo4plus" | "isfo76" | "issf1" | "isfo76sf1",
                [_, b],
            ) => b.clone(),
            // Type casts: `Int64(x)`, `Cardinal(x)`…
            (
                "int64" | "uint64" | "cardinal" | "integer" | "byte" | "word" | "int32" | "uint32"
                | "smallint" | "shortint" | "longint" | "longword",
                [V::Int(v)],
            ) => V::Int(*v),
            ("sig2int", [V::Sig(s)]) => V::Int(u32::from_le_bytes(*s) as i64),
            ("sig2int", [V::Str(s)]) => match sig_of(s) {
                Some(s) => V::Int(u32::from_le_bytes(s) as i64),
                None => err(Some(pos), "Sig2Int не от 4 байт"),
            },
            // Decider factories (wbDefinitionsCommon): the model has its own implementations under these names.
            ("wbformversiondecider" | "wbrecordsizedecider", a)
                if a.iter().all(|x| matches!(x, V::Int(_))) =>
            {
                let args: Vec<String> = a
                    .iter()
                    .map(|x| match x {
                        V::Int(v) => v.to_string(),
                        _ => unreachable!(),
                    })
                    .collect();
                V::Func(format!("{l}({})", args.join(",")))
            }
            // An `array of const` value array as is (a table of "number, name" pairs).
            ("wbmakevarrecs", [V::Arr(list)]) => V::Arr(list.clone()),
            ("wbflagslist", [V::Arr(list), rest @ ..]) => {
                let deleted = !matches!(rest.first(), Some(V::Bool(false)));
                let unknowns = matches!(rest.get(1), Some(V::Bool(true)));
                flags_list(list, deleted, unknowns).unwrap_or_else(|m| err(Some(pos), m))
            }
            _ => return None,
        })
    }

    /// Whether an overload fits the arguments; higher means more precise.
    fn score(&self, f: &Func, args: &[V]) -> Option<i32> {
        if args.len() > f.params.len() {
            return None;
        }
        if f.params[args.len()..].iter().any(|p| p.default.is_none()) {
            return None;
        }
        let mut s = 0;
        for (p, a) in f.params.iter().zip(args) {
            s += self.type_score(&p.ty, a)?;
        }
        Some(s)
    }

    fn type_score(&self, ty: &str, v: &V) -> Option<i32> {
        if let V::Err(_) = v {
            return Some(0);
        }
        let is_enum_type = self.w.enums.values().any(|(t, _)| t == ty);
        let r = match ty {
            "twbsignature" => match v {
                V::Sig(_) => 3,
                V::Str(s) if s.len() == 4 => 1,
                _ => return None,
            },
            "string" | "ansistring" => match v {
                V::Str(_) => 3,
                _ => return None,
            },
            "twbsignatures" => match v {
                V::Arr(a) if a.iter().all(|x| matches!(x, V::Sig(_))) => 3,
                V::Nil => 1,
                _ => return None,
            },
            "integer" | "int64" | "cardinal" | "byte" | "word" | "shortint" | "smallint"
            | "longint" | "uint64" | "nativeint" | "uint32" | "int32" => match v {
                V::Int(_) => 3,
                _ => return None,
            },
            "extended" | "double" | "single" | "real" => match v {
                V::Float(_) => 3,
                V::Int(_) => 2,
                _ => return None,
            },
            "boolean" => match v {
                V::Bool(_) => 3,
                _ => return None,
            },
            "variant" | "" => 1,
            t if t.starts_with("array of") => match v {
                V::Arr(_) => 2,
                _ => return None,
            },
            t if t.starts_with("iwb") => match v {
                V::Def(_) => 2,
                V::Nil => 1,
                _ => return None,
            },
            t if t.ends_with("callback") || t.ends_with("decider") => match v {
                V::Func(_) | V::Lambda(_) => 3,
                V::Nil => 1,
                _ => return None,
            },
            t if is_enum_type => match v {
                V::Enum(et, _, _) if et == t => 3,
                _ => return None,
            },
            // Sets and dynamic arrays (TwbDefFlags, TDynCardinalArray…).
            t if t.starts_with("twb") && t.ends_with("flags") || t.starts_with("tdyn") => match v {
                V::Arr(_) => 2,
                V::Nil => 1,
                _ => return None,
            },
            _ => 0,
        };
        Some(r)
    }
}

/// A short description of a value for error messages (the full Debug of the tree can be huge).
pub fn brief(v: &V) -> String {
    match v {
        V::Def(d) => format!("<{}>", d.ctor),
        V::Arr(a) if a.len() > 4 => format!("[{}, … всего {}]", brief_list(&a[..4]), a.len()),
        V::Arr(a) => format!("[{}]", brief_list(a)),
        V::Err(m) => {
            let m = m.lines().next().unwrap_or("");
            let cut: String = m.chars().take(160).collect();
            format!("Err({cut})")
        }
        V::Str(s) => format!("{s:?}"),
        other => format!("{other:?}"),
    }
}

pub fn brief_list(a: &[V]) -> String {
    a.iter().map(brief).collect::<Vec<_>>().join(", ")
}

fn has_create(e: &Expr) -> bool {
    match e {
        Expr::Member(o, m, _) => m.eq_ignore_ascii_case("create") || has_create(o),
        Expr::Call(f, a, _) => has_create(f) || a.iter().any(has_create),
        Expr::Index(o, a, _) => has_create(o) || a.iter().any(has_create),
        Expr::Set(a, _) => a.iter().any(has_create),
        Expr::Range(a, b) | Expr::Bin(_, a, b, _) => has_create(a) || has_create(b),
        Expr::Un(_, a, _) | Expr::As(a) => has_create(a),
        _ => false,
    }
}

pub fn sig_of(s: &str) -> Option<[u8; 4]> {
    let b: Vec<u8> = s
        .chars()
        .map(|c| c as u32)
        .map(|c| if c < 256 { Some(c as u8) } else { None })
        .collect::<Option<_>>()?;
    b.try_into().ok()
}

fn eq(a: &V, b: &V) -> Option<bool> {
    Some(match (a, b) {
        (V::Int(a), V::Int(b)) => a == b,
        (V::Bool(a), V::Bool(b)) => a == b,
        (V::Str(a), V::Str(b)) => a == b,
        (V::Sig(a), V::Sig(b)) => a == b,
        (V::Enum(t1, _, a), V::Enum(t2, _, b)) if t1 == t2 => a == b,
        (V::Nil, V::Nil) => true,
        _ => return None,
    })
}

/// `wbSparseFlags([bit, 'Name', ...], aUnknowns, aSize)` → `aSize` names.
fn sparse_flags(list: &[V], unknowns: bool, size: usize) -> Result<V, String> {
    let mut names = vec![String::new(); size];
    for pair in list.chunks(2) {
        match pair {
            [V::Int(b), V::Str(n)] if (0..size as i64).contains(b) => {
                names[*b as usize] = n.clone()
            }
            _ => return Err(format!("wbSparseFlags: плохая пара {pair:?}")),
        }
    }
    if unknowns {
        for (i, n) in names.iter_mut().enumerate() {
            if n.is_empty() {
                *n = format!("Unknown {i}");
            }
        }
    }
    Ok(V::Arr(names.into_iter().map(V::Str).collect()))
}

/// `wbFlagsList([bit, 'Name', ...])` → 32 names (Deleted at 5 and Ignored at 12, as in xEdit).
fn flags_list(list: &[V], deleted: bool, unknowns: bool) -> Result<V, String> {
    let mut names = vec![String::new(); 32];
    for pair in list.chunks(2) {
        match pair {
            [V::Int(b), V::Str(n)] if (0..32).contains(b) => names[*b as usize] = n.clone(),
            _ => return Err(format!("wbFlagsList: плохая пара {pair:?}")),
        }
    }
    for (i, n) in names.iter_mut().enumerate() {
        if i == 12 {
            *n = "Ignored".into();
        } else if deleted && i == 5 {
            *n = "Deleted".into();
        } else if n.is_empty() && unknowns {
            *n = format!("Unknown {i}");
        }
    }
    Ok(V::Arr(names.into_iter().map(V::Str).collect()))
}
