//! Parsing. An error in a line does not prevent parsing the others: parsing continues from the next line.

use crate::psc::ast::*;
use crate::psc::lexer::{Tok, Token, lex};
use crate::psc::{Error, Kind};
use openck_lang::{pick, tr};

/// Words that are never names.
pub(super) const KEYWORDS: [&str; 40] = [
    "as", "auto", "autoreadonly", "bool", "else", "elseif", "endevent", "endfunction", "endif", "endproperty", "endstate", "endwhile",
    "event", "extends", "false", "float", "function", "global", "if", "import", "int", "length", "native", "new", "none", "parent",
    "property", "return", "scriptname", "self", "state", "string", "true", "while", "endif", "endwhile", "endstate", "endevent",
    "endfunction", "endproperty",
];

/// Expressions and nested blocks deeper than this are not parsed: stack protection.
const MAX_DEPTH: usize = 200;

struct Fail;
type Res<T> = Result<T, Fail>;

struct Parser<'a> {
    src: &'a [u8],
    t: Vec<Token>,
    i: usize,
    depth: usize,
    errors: &'a mut Vec<Error>,
}

/// Parse a source. There is always a tree; errors are separate.
pub fn parse(src: &[u8]) -> (Script, Vec<Error>) {
    let mut errors = Vec::new();
    let t = lex(src, &mut errors);
    let mut p = Parser { src, t, i: 0, depth: 0, errors: &mut errors };
    let s = p.script();
    errors.sort_by_key(|e| e.span);
    (s, errors)
}

impl Parser<'_> {
    fn tok(&self) -> Tok {
        self.t[self.i].tok
    }

    fn span(&self) -> Span {
        self.t[self.i].span
    }

    fn next(&mut self) -> Token {
        let t = self.t[self.i];
        if self.i + 1 < self.t.len() {
            self.i += 1;
        }
        t
    }

    fn text(&self, s: Span) -> &[u8] {
        &self.src[s.from as usize..s.to as usize]
    }

    fn word(&self, k: usize) -> String {
        match self.t.get(self.i + k) {
            Some(t) if t.tok == Tok::Ident => String::from_utf8_lossy(self.text(t.span)).to_ascii_lowercase(),
            _ => String::new(),
        }
    }

    fn is(&self, w: &str) -> bool {
        matches!(self.t[self.i].tok, Tok::Ident) && self.text(self.span()).eq_ignore_ascii_case(w.as_bytes())
    }

    fn eat(&mut self, w: &str) -> bool {
        let y = self.is(w);
        if y {
            self.next();
        }
        y
    }

    fn op(&self, o: &str) -> bool {
        matches!(self.tok(), Tok::Op(x) if x == o)
    }

    fn eat_op(&mut self, o: &str) -> bool {
        let y = self.op(o);
        if y {
            self.next();
        }
        y
    }

    fn fail<T>(&mut self, what: &str) -> Res<T> {
        let got = match self.tok() {
            Tok::Newline => pick("the end of the line", "конец строки").into(),
            Tok::End => pick("the end of the file", "конец файла").into(),
            _ => format!("«{}»", String::from_utf8_lossy(self.text(self.span()))),
        };
        let e = Error::new(Kind::Syntax, self.span(), &tr!("expected {what}, found {got}",
            "ждали {what}, а здесь {got}"));
        self.errors.push(e);
        Err(Fail)
    }

    fn want_op(&mut self, o: &str) -> Res<()> {
        if self.eat_op(o) { Ok(()) } else { self.fail(&format!("«{o}»")) }
    }

    /// Up to the start of the next line.
    fn skip_line(&mut self) {
        while !matches!(self.tok(), Tok::Newline | Tok::End) {
            self.next();
        }
        self.newlines();
    }

    fn newlines(&mut self) {
        while self.tok() == Tok::Newline {
            self.next();
        }
    }

    fn end_line(&mut self) -> Res<()> {
        match self.tok() {
            Tok::Newline => {
                self.newlines();
                Ok(())
            }
            Tok::End => Ok(()),
            _ => self.fail(pick("the end of the line", "конец строки")),
        }
    }

    fn any_name(&mut self) -> Res<Name> {
        if self.tok() != Tok::Ident {
            return self.fail(pick("a name", "имя"));
        }
        let span = self.next().span;
        Ok(Name { text: String::from_utf8_lossy(self.text(span)).into_owned(), span })
    }

    fn name(&mut self) -> Res<Name> {
        if KEYWORDS.contains(&&*self.word(0)) {
            return self.fail(pick("a name", "имя"));
        }
        self.any_name()
    }

    fn type_name(&mut self) -> Res<TypeName> {
        let w = self.word(0);
        let simple = ["int", "float", "bool", "string"].contains(&&*w);
        let name = if simple { self.any_name()? } else { self.name()? };
        let array = self.op("[") && matches!(self.t.get(self.i + 1).map(|t| t.tok), Some(Tok::Op("]")));
        if array {
            self.next();
            self.next();
        }
        Ok(TypeName { name, array })
    }

    /// Flags up to the end of the line.
    fn flags(&mut self) -> Vec<Name> {
        let mut v = Vec::new();
        while self.tok() == Tok::Ident {
            match self.any_name() {
                Ok(n) => v.push(n),
                Err(_) => break,
            }
        }
        v
    }

    fn doc(&mut self) -> Option<Span> {
        // The documentation comment is on the next line or at the end of this one.
        let save = self.i;
        self.newlines();
        if self.tok() == Tok::Doc {
            let s = self.next().span;
            self.newlines();
            return Some(s);
        }
        self.i = save;
        None
    }

    fn script(&mut self) -> Script {
        let mut s = Script::default();
        self.newlines();
        while self.tok() == Tok::Doc {
            self.next();
            self.newlines();
        }
        if self.header(&mut s).is_err() {
            self.skip_line();
        }
        loop {
            self.newlines();
            if self.tok() == Tok::End {
                return s;
            }
            if self.tok() == Tok::Doc {
                self.next();
                continue;
            }
            if self.item(&mut s).is_err() {
                self.skip_line();
            }
        }
    }

    fn header(&mut self, s: &mut Script) -> Res<()> {
        if !self.eat("scriptname") {
            return self.fail("Scriptname");
        }
        s.name = self.name()?;
        if self.eat("extends") {
            s.parent = Some(self.name()?);
        }
        s.flags = self.flags();
        s.doc = self.doc();
        if s.doc.is_none() { self.end_line() } else { Ok(()) }
    }

    fn item(&mut self, s: &mut Script) -> Res<()> {
        let w = self.word(0);
        match &*w {
            "import" => {
                self.next();
                s.imports.push(self.name()?);
                self.end_line()
            }
            "state" => {
                let st = self.state(false)?;
                s.states.push(st);
                Ok(())
            }
            "auto" if self.word(1) == "state" => {
                self.next();
                let st = self.state(true)?;
                s.states.push(st);
                Ok(())
            }
            "function" | "event" => {
                let f = self.function(None)?;
                s.functions.push(f);
                Ok(())
            }
            _ => {
                let ty = self.type_name()?;
                match &*self.word(0) {
                    "function" => {
                        let f = self.function(Some(ty))?;
                        s.functions.push(f);
                        Ok(())
                    }
                    "property" => {
                        self.next();
                        let p = self.property(ty)?;
                        s.properties.push(p);
                        Ok(())
                    }
                    _ => {
                        let name = self.name()?;
                        let value = if self.eat_op("=") { Some(self.expr()?) } else { None };
                        let flags = self.flags();
                        if let Some(f) = flags.iter().find(|f| KEYWORDS.contains(&&*f.key())) {
                            self.errors.push(Error::new(Kind::Syntax, f.span, pick("a variable cannot have this word",
                                "у переменной этого слова не бывает")));
                        }
                        s.variables.push(Variable { ty, name, value, flags });
                        self.end_line()
                    }
                }
            }
        }
    }

    fn state(&mut self, auto: bool) -> Res<State> {
        self.next();
        let mut st = State { name: self.name()?, auto, functions: Vec::new() };
        self.end_line()?;
        loop {
            self.newlines();
            match &*self.word(0) {
                "endstate" => {
                    self.next();
                    if self.end_line().is_err() {
                        self.skip_line();
                    }
                    return Ok(st);
                }
                "function" | "event" => match self.function(None) {
                    Ok(f) => self.state_function(&mut st, f),
                    Err(_) => self.skip_line(),
                },
                _ if self.tok() == Tok::End => {
                    let _ = self.fail::<()>("EndState");
                    return Ok(st);
                }
                _ if self.tok() == Tok::Doc => {
                    self.next();
                }
                _ => {
                    let r = self.type_name().and_then(|t| if self.is("function") { self.function(Some(t)) } else { self.fail(pick("a function",
                        "функцию")) });
                    match r {
                        Ok(f) => self.state_function(&mut st, f),
                        Err(_) => self.skip_line(),
                    }
                }
            }
        }
    }

    fn state_function(&mut self, st: &mut State, f: Function) {
        if f.global {
            self.errors.push(Error::new(Kind::Syntax, f.name.span, pick("a function of a state cannot be Global",
                "функция состояния не бывает Global")));
        }
        st.functions.push(f);
    }

    fn property(&mut self, ty: TypeName) -> Res<Property> {
        let name = self.name()?;
        let value = if self.eat_op("=") { Some(self.expr()?) } else { None };
        let mut p = Property { ty, name, value, auto: Auto::No, flags: Vec::new(), doc: None, get: None, set: None };
        for f in self.flags() {
            match &*f.key() {
                "auto" | "autoreadonly" if p.auto != Auto::No || !p.flags.is_empty() => {
                    self.errors.push(Error::new(Kind::Syntax, f.span, pick("Auto is written once and before the flags",
                        "Auto пишут один раз и до флагов")));
                }
                "auto" => p.auto = Auto::Auto,
                "autoreadonly" => p.auto = Auto::ReadOnly,
                _ => p.flags.push(f),
            }
        }
        if p.auto == Auto::ReadOnly && p.value.is_none() {
            self.errors.push(Error::new(Kind::Syntax, p.name.span, pick("an AutoReadOnly property must have a value",
                "у свойства AutoReadOnly должно быть значение")));
        }
        p.doc = self.doc();
        if p.doc.is_none() {
            self.end_line()?;
        }
        if p.auto != Auto::No {
            return Ok(p);
        }
        loop {
            self.newlines();
            if self.eat("endproperty") {
                if self.end_line().is_err() {
                    self.skip_line();
                }
                return Ok(p);
            }
            if self.tok() == Tok::End {
                let _ = self.fail::<()>("EndProperty");
                return Ok(p);
            }
            if self.tok() == Tok::Doc {
                self.next();
                continue;
            }
            let ty = if self.is("function") { Ok(None) } else { self.type_name().map(Some) };
            match ty.and_then(|t| if self.is("function") { self.function(t) } else { self.fail(pick("Get, Set or EndProperty",
                "Get, Set или EndProperty")) }) {
                Ok(f) if f.name.key() == "get" => p.get = Some(f),
                Ok(f) if f.name.key() == "set" => p.set = Some(f),
                Ok(f) => self.errors.push(Error::new(Kind::Syntax, f.name.span, pick("a property has only Get and Set",
                    "в свойстве бывают только Get и Set"))),
                Err(_) => self.skip_line(),
            }
        }
    }

    fn function(&mut self, ret: Option<TypeName>) -> Res<Function> {
        let event = self.is("event");
        self.next();
        let mut f = Function {
            name: self.name()?,
            ret,
            params: Vec::new(),
            event,
            global: false,
            native: false,
            flags: Vec::new(),
            doc: None,
            body: Vec::new(),
        };
        self.want_op("(")?;
        while !self.op(")") {
            let ty = self.type_name()?;
            let name = self.name()?;
            let default = if self.eat_op("=") { Some(self.expr()?) } else { None };
            f.params.push(Param { ty, name, default });
            if !self.eat_op(",") {
                break;
            }
            if self.op(")") {
                return self.fail(pick("an argument after the comma", "аргумент после запятой"));
            }
        }
        self.want_op(")")?;
        for x in self.flags() {
            match &*x.key() {
                "global" if event => self.errors.push(Error::new(Kind::Syntax, x.span, pick("an event cannot be Global",
                    "событие не бывает Global"))),
                "global" if !f.global => f.global = true,
                "native" if !f.native => f.native = true,
                "global" | "native" => self.errors.push(Error::new(Kind::Syntax, x.span, pick("the flag is already there",
                    "флаг уже есть"))),
                _ => f.flags.push(x),
            }
        }
        f.doc = self.doc();
        if f.doc.is_none() {
            self.end_line()?;
        }
        if f.native {
            return Ok(f);
        }
        let end = if event { "endevent" } else { "endfunction" };
        f.body = self.block(&[end]);
        if self.eat(end) {
            if self.end_line().is_err() {
                self.skip_line();
            }
        } else {
            let _ = self.fail::<()>(if event { "EndEvent" } else { "EndFunction" });
        }
        Ok(f)
    }

    /// Lines up to one of the `end` words (the word itself stays).
    fn block(&mut self, end: &[&str]) -> Vec<Stmt> {
        let mut v = Vec::new();
        self.depth += 1;
        loop {
            self.newlines();
            let w = self.word(0);
            if self.tok() == Tok::End || end.contains(&&*w) {
                break;
            }
            // A forgotten block end: another declaration starts here.
            if ["endfunction", "endevent", "endstate", "endproperty", "function", "event", "state"].contains(&&*w) {
                break;
            }
            if self.depth > MAX_DEPTH {
                let _ = self.fail::<()>(pick("less nesting", "меньшую вложенность"));
                self.i = self.t.len() - 1;
                break;
            }
            if self.tok() == Tok::Doc {
                self.next();
                continue;
            }
            match self.stmt() {
                Ok(s) => v.push(s),
                Err(_) => self.skip_line(),
            }
        }
        self.depth -= 1;
        v
    }

    fn stmt(&mut self) -> Res<Stmt> {
        let from = self.span();
        let kind = match &*self.word(0) {
            "return" => {
                self.next();
                let e = if matches!(self.tok(), Tok::Newline | Tok::End) { None } else { Some(self.expr()?) };
                self.end_line()?;
                StmtKind::Return(e)
            }
            "if" => {
                let mut word = self.next().span;
                let mut branches = Vec::new();
                let mut other = Vec::new();
                loop {
                    let c = self.cond();
                    let b = self.block(&["elseif", "else", "endif"]);
                    branches.push((c, b, word));
                    word = self.span();
                    if self.eat("elseif") {
                        continue;
                    }
                    if self.eat("else") {
                        if self.end_line().is_err() {
                            self.skip_line();
                        }
                        other = self.block(&["endif"]);
                    }
                    break;
                }
                if self.eat("endif") {
                    if self.end_line().is_err() {
                        self.skip_line();
                    }
                } else {
                    let _ = self.fail::<()>("EndIf");
                }
                StmtKind::If { branches, other }
            }
            "while" => {
                self.next();
                let cond = self.cond();
                let body = self.block(&["endwhile"]);
                if self.eat("endwhile") {
                    if self.end_line().is_err() {
                        self.skip_line();
                    }
                } else {
                    let _ = self.fail::<()>("EndWhile");
                }
                StmtKind::While { cond, body }
            }
            _ if self.starts_local() => {
                let ty = self.type_name()?;
                let name = self.name()?;
                let value = if self.eat_op("=") { Some(self.expr()?) } else { None };
                self.end_line()?;
                StmtKind::Local(Variable { ty, name, value, flags: Vec::new() })
            }
            _ => {
                let e = self.expr()?;
                let ops = ["=", "+=", "-=", "*=", "/=", "%="];
                match self.tok() {
                    Tok::Op(o) if ops.contains(&o) => {
                        self.next();
                        let bad = match &e.kind {
                            ExprKind::Member(_, n) if n.key() == "length" => Some(pick("the length of an array cannot be changed",
                                "длину массива не меняют")),
                            ExprKind::Index(..) if o != "=" => Some(pick("an element of an array takes only '='",
                                "с элементом массива — только «=»")),
                            _ => None,
                        };
                        if let Some(t) = bad {
                            self.errors.push(Error::new(Kind::Syntax, e.span, t));
                        }
                        let value = self.expr()?;
                        self.end_line()?;
                        StmtKind::Assign { to: e, op: o, value }
                    }
                    _ => {
                        self.end_line()?;
                        StmtKind::Expr(e)
                    }
                }
            }
        };
        Ok(Stmt { span: from, kind })
    }

    /// A condition up to the end of the line; an error in it does not lose the block.
    fn cond(&mut self) -> Expr {
        let span = self.span();
        let r = self.expr().and_then(|e| self.end_line().map(|()| e));
        r.unwrap_or_else(|_| {
            self.skip_line();
            Expr { span, kind: ExprKind::Bad }
        })
    }

    fn starts_local(&self) -> bool {
        let w = self.word(0);
        if w.is_empty() {
            return false;
        }
        let simple = ["int", "float", "bool", "string"].contains(&&*w);
        let name = |k: usize| !self.word(k).is_empty() && self.word(k) != "as";
        let array = |k: usize| matches!(self.t.get(self.i + k).map(|t| t.tok), Some(Tok::Op("["))) && matches!(self.t.get(self.i + k + 1).map(|t| t.tok), Some(Tok::Op("]")));
        simple || (!KEYWORDS.contains(&&*w) && (name(1) || array(1)))
    }

    fn expr(&mut self) -> Res<Expr> {
        self.binary(0)
    }

    fn binary(&mut self, level: usize) -> Res<Expr> {
        const LEVELS: [&[&str]; 5] = [&["||"], &["&&"], &["==", "!=", "<", ">", "<=", ">="], &["+", "-"], &["*", "/", "%"]];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut a = self.binary(level + 1)?;
        let mut n = 0;
        loop {
            match self.tok() {
                Tok::Op(o) if LEVELS[level].contains(&o) => {
                    n += 1;
                    if n > 4 * MAX_DEPTH {
                        return self.fail(pick("a shorter expression", "выражение короче"));
                    }
                    let at = self.next().span;
                    let b = self.binary(level + 1)?;
                    let span = Span { from: a.span.from, to: b.span.to };
                    a = Expr { span, kind: ExprKind::Binary(o, Box::new(a), Box::new(b), at) };
                }
                _ => return Ok(a),
            }
        }
    }

    fn unary(&mut self) -> Res<Expr> {
        let from = self.span();
        for o in ["-", "!"] {
            if self.eat_op(o) {
                // One operator: "!!x" is an error.
                let e = self.cast()?;
                return Ok(Expr { span: Span { from: from.from, to: e.span.to }, kind: ExprKind::Unary(o, Box::new(e)) });
            }
        }
        self.cast()
    }

    fn enter(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            return self.fail(pick("less nesting", "меньшую вложенность"));
        }
        Ok(())
    }

    fn cast(&mut self) -> Res<Expr> {
        let mut e = self.postfix()?;
        // One cast: "a as B as C" is an error, parentheses are needed.
        if self.eat("as") {
            let t = self.type_name()?;
            let span = Span { from: e.span.from, to: t.name.span.to };
            e = Expr { span, kind: ExprKind::Cast(Box::new(e), t) };
        }
        Ok(e)
    }

    fn postfix(&mut self) -> Res<Expr> {
        let mut e = self.atom()?;
        let mut n = 0;
        loop {
            n += 1;
            if n > 4 * MAX_DEPTH {
                return self.fail(pick("a shorter expression", "выражение короче"));
            }
            if self.eat_op(".") {
                let name = if self.is("length") { self.any_name()? } else { self.name()? };
                let span = Span { from: e.span.from, to: name.span.to };
                let kind = if self.op("(") {
                    let args = self.args()?;
                    ExprKind::Call(Some(Box::new(e)), name, args)
                } else {
                    ExprKind::Member(Box::new(e), name)
                };
                e = Expr { span, kind };
            } else if self.eat_op("[") {
                self.enter()?;
                let i = self.expr();
                self.depth -= 1;
                let i = i?;
                self.want_op("]")?;
                let span = Span { from: e.span.from, to: i.span.to };
                e = Expr { span, kind: ExprKind::Index(Box::new(e), Box::new(i)) };
            } else {
                return Ok(e);
            }
        }
    }

    fn args(&mut self) -> Res<Vec<Arg>> {
        self.want_op("(")?;
        self.enter()?;
        let r = self.args_inner();
        self.depth -= 1;
        r
    }

    fn args_inner(&mut self) -> Res<Vec<Arg>> {
        let mut v = Vec::new();
        while !self.op(")") {
            let named = matches!(self.t.get(self.i + 1).map(|t| t.tok), Some(Tok::Op("="))) && self.tok() == Tok::Ident;
            let name = if named {
                let n = self.name()?;
                self.next();
                Some(n)
            } else {
                None
            };
            let value = self.expr()?;
            v.push(Arg { name, value });
            if !self.eat_op(",") {
                break;
            }
            if self.op(")") {
                return self.fail(pick("an argument after the comma", "аргумент после запятой"));
            }
        }
        self.want_op(")")?;
        Ok(v)
    }

    fn atom(&mut self) -> Res<Expr> {
        let span = self.span();
        let simple = |kind| Expr { span, kind };
        match self.tok() {
            Tok::Op("(") => {
                self.next();
                self.enter()?;
                let e = self.expr();
                self.depth -= 1;
                let e = e?;
                self.want_op(")")?;
                Ok(e)
            }
            Tok::Int => {
                self.next();
                Ok(simple(ExprKind::Int(String::from_utf8_lossy(self.text(span)).into_owned())))
            }
            Tok::Float => {
                self.next();
                Ok(simple(ExprKind::Float(String::from_utf8_lossy(self.text(span)).into_owned())))
            }
            Tok::Str => {
                self.next();
                Ok(simple(ExprKind::Str))
            }
            Tok::Ident => match &*self.word(0) {
                "none" => {
                    self.next();
                    Ok(simple(ExprKind::None))
                }
                "true" | "false" => {
                    let y = self.is("true");
                    self.next();
                    Ok(simple(ExprKind::Bool(y)))
                }
                "new" => {
                    self.next();
                    let w = self.word(0);
                    let simple = ["int", "float", "bool", "string"].contains(&&*w);
                    let name = if simple { self.any_name()? } else { self.name()? };
                    self.want_op("[")?;
                    self.enter()?;
                    let n = self.expr();
                    self.depth -= 1;
                    let n = n?;
                    let to = self.span().to;
                    self.want_op("]")?;
                    Ok(Expr { span: Span { from: span.from, to }, kind: ExprKind::New(name, Box::new(n)) })
                }
                "self" | "parent" => {
                    let n = self.any_name()?;
                    Ok(simple(ExprKind::Ident(n)))
                }
                "length" => {
                    let n = self.any_name()?;
                    Ok(simple(ExprKind::Ident(n)))
                }
                _ => {
                    let n = self.name()?;
                    if self.op("(") {
                        let args = self.args()?;
                        return Ok(simple(ExprKind::Call(None, n, args)));
                    }
                    Ok(simple(ExprKind::Ident(n)))
                }
            },
            _ => self.fail(pick("an expression", "выражение")),
        }
    }
}
