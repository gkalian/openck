//! A parser for Pascal expressions and statements (the subset that occurs in xEdit definitions).
//! An unfamiliar construct is an error with its place in the file, not a skip.

use crate::lex::{Pos, Tok, Token};

#[derive(Clone, Debug)]
pub enum Expr {
    Int(i64),
    Float(f64),
    Str(String),
    Ident(String, Pos),
    Call(Box<Expr>, Vec<Expr>, Pos),
    Member(Box<Expr>, String, Pos),
    Index(Box<Expr>, Vec<Expr>, Pos),
    /// `[a, b, c..d]`: an open array or a set.
    Set(Vec<Expr>, Pos),
    Range(Box<Expr>, Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>, Pos),
    Un(&'static str, Box<Expr>, Pos),
    /// `e as IwbType`: an identity for us.
    As(Box<Expr>),
    /// An anonymous function: parameters and body, if the body parsed (otherwise it is an opaque callback).
    Lambda(Pos, std::rc::Rc<Option<(Vec<String>, Stmt)>>),
}

impl Expr {
    pub fn pos(&self) -> Option<&Pos> {
        match self {
            Expr::Ident(_, p)
            | Expr::Call(_, _, p)
            | Expr::Member(_, _, p)
            | Expr::Index(_, _, p)
            | Expr::Set(_, p)
            | Expr::Bin(_, _, _, p)
            | Expr::Un(_, _, p) => Some(p),
            Expr::Range(a, _) | Expr::As(a) => a.pos(),
            Expr::Lambda(p, _) => Some(p),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Assign(Expr, Expr, Pos),
    Call(Expr, Pos),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>, Pos),
    Block(Vec<Stmt>),
    Case(Expr, Vec<(Vec<Expr>, Stmt)>, Vec<Stmt>, Pos),
    For(String, Expr, Expr, bool, Box<Stmt>, Pos),
    /// `try ... except/finally ... end`: only the first part is executed.
    Try(Vec<Stmt>),
    /// `var x [: T] [:= e];` inside a block (Delphi 10.3+).
    Var(String, Option<Expr>, Pos),
    Empty,
}

pub struct Parser<'a> {
    t: &'a [Token],
    pub i: usize,
}

pub type PResult<T> = Result<T, String>;

fn kw(t: &Token) -> Option<String> {
    match &t.tok {
        Tok::Ident(s) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

const RESERVED: &[&str] = &[
    "except",
    "finally",
    "begin",
    "end",
    "if",
    "then",
    "else",
    "case",
    "of",
    "for",
    "to",
    "downto",
    "do",
    "while",
    "repeat",
    "until",
    "try",
    "except",
    "finally",
    "var",
    "const",
    "function",
    "procedure",
    "and",
    "or",
    "not",
    "xor",
    "div",
    "mod",
    "shl",
    "shr",
    "in",
    "is",
    "as",
    "with",
    "raise",
    "type",
];

impl<'a> Parser<'a> {
    pub fn new(t: &'a [Token], i: usize) -> Self {
        Parser { t, i }
    }

    pub fn peek(&self) -> PResult<&'a Token> {
        self.t
            .get(self.i)
            .ok_or_else(|| "неожиданный конец файла".to_string())
    }

    pub fn pos(&self) -> Pos {
        self.t
            .get(self.i)
            .or(self.t.last())
            .map(|t| t.pos.clone())
            .unwrap()
    }

    pub fn err<T>(&self, m: &str) -> PResult<T> {
        let tok = self
            .t
            .get(self.i)
            .map(|t| format!("{:?}", t.tok))
            .unwrap_or_default();
        Err(format!("{}: {m} (у токена {tok})", self.pos()))
    }

    pub fn next(&mut self) -> PResult<&'a Token> {
        let t = self.peek()?;
        self.i += 1;
        Ok(t)
    }

    pub fn at_kw(&self, k: &str) -> bool {
        self.t.get(self.i).is_some_and(|t| t.is(k))
    }

    pub fn at_sym(&self, s: &str) -> bool {
        self.t.get(self.i).is_some_and(|t| t.is_sym(s))
    }

    pub fn eat_kw(&mut self, k: &str) -> bool {
        let r = self.at_kw(k);
        self.i += r as usize;
        r
    }

    pub fn eat_sym(&mut self, s: &str) -> bool {
        let r = self.at_sym(s);
        self.i += r as usize;
        r
    }

    pub fn expect_kw(&mut self, k: &str) -> PResult<()> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            self.err(&format!("ожидалось {k}"))
        }
    }

    pub fn expect_sym(&mut self, s: &str) -> PResult<()> {
        if self.eat_sym(s) {
            Ok(())
        } else {
            self.err(&format!("ожидалось {s}"))
        }
    }

    pub fn ident(&mut self) -> PResult<String> {
        match &self.peek()?.tok {
            Tok::Ident(s) => {
                self.i += 1;
                Ok(s.clone())
            }
            _ => self.err("ожидался идентификатор"),
        }
    }

    // ---------- expressions ----------

    pub fn expr(&mut self) -> PResult<Expr> {
        let a = self.simple()?;
        let pos = self.pos();
        let Some(tk) = self.t.get(self.i) else {
            return Ok(a);
        };
        let op = match &tk.tok {
            Tok::Sym(s @ ("=" | "<>" | "<" | ">" | "<=" | ">=")) => *s,
            Tok::Ident(s) if s.eq_ignore_ascii_case("in") => "in",
            Tok::Ident(s) if s.eq_ignore_ascii_case("is") => "is",
            _ => return Ok(a),
        };
        self.i += 1;
        let b = self.simple()?;
        Ok(Expr::Bin(op, Box::new(a), Box::new(b), pos))
    }

    fn simple(&mut self) -> PResult<Expr> {
        let mut a = self.term()?;
        loop {
            let pos = self.pos();
            let Some(tk) = self.t.get(self.i) else {
                return Ok(a);
            };
            let op = match &tk.tok {
                Tok::Sym(s @ ("+" | "-")) => *s,
                Tok::Ident(s) if s.eq_ignore_ascii_case("or") => "or",
                Tok::Ident(s) if s.eq_ignore_ascii_case("xor") => "xor",
                _ => return Ok(a),
            };
            self.i += 1;
            let b = self.term()?;
            a = Expr::Bin(op, Box::new(a), Box::new(b), pos);
        }
    }

    fn term(&mut self) -> PResult<Expr> {
        let mut a = self.factor()?;
        loop {
            let pos = self.pos();
            let Some(tk) = self.t.get(self.i) else {
                return Ok(a);
            };
            let op = match &tk.tok {
                Tok::Sym(s @ ("*" | "/")) => *s,
                Tok::Ident(s) => match s.to_ascii_lowercase().as_str() {
                    "div" => "div",
                    "mod" => "mod",
                    "and" => "and",
                    "shl" => "shl",
                    "shr" => "shr",
                    "as" => {
                        self.i += 1;
                        self.ident()?;
                        a = Expr::As(Box::new(a));
                        continue;
                    }
                    _ => return Ok(a),
                },
                _ => return Ok(a),
            };
            self.i += 1;
            let b = self.factor()?;
            a = Expr::Bin(op, Box::new(a), Box::new(b), pos);
        }
    }

    fn factor(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        let t = self.peek()?;
        let base = match &t.tok {
            Tok::Int(v) => {
                self.i += 1;
                Expr::Int(*v)
            }
            Tok::Float(v) => {
                self.i += 1;
                Expr::Float(*v)
            }
            Tok::Str(s) => {
                self.i += 1;
                Expr::Str(s.clone())
            }
            Tok::Sym("(") => {
                self.i += 1;
                let e = self.expr()?;
                self.expect_sym(")")?;
                e
            }
            Tok::Sym("[") => {
                self.i += 1;
                let mut items = Vec::new();
                if !self.eat_sym("]") {
                    loop {
                        let a = self.expr()?;
                        items.push(if self.eat_sym("..") {
                            Expr::Range(Box::new(a), Box::new(self.expr()?))
                        } else {
                            a
                        });
                        if self.eat_sym("]") {
                            break;
                        }
                        self.expect_sym(",")?;
                    }
                }
                Expr::Set(items, pos.clone())
            }
            Tok::Sym(s @ ("-" | "+" | "@")) => {
                let s = *s;
                self.i += 1;
                return Ok(Expr::Un(s, Box::new(self.factor()?), pos));
            }
            Tok::Ident(s) if s.eq_ignore_ascii_case("not") => {
                self.i += 1;
                return Ok(Expr::Un("not", Box::new(self.factor()?), pos));
            }
            Tok::Ident(s) => {
                let l = s.to_ascii_lowercase();
                if l == "function" || l == "procedure" {
                    return self.lambda();
                }
                if RESERVED.contains(&l.as_str()) {
                    return self.err("ожидалось выражение");
                }
                self.i += 1;
                // A generic type `wb<string>.Iff(...)`: `<T>` right after the name and before `.`.
                if self.at_sym("<")
                    && matches!(self.t.get(self.i + 1).map(|t| &t.tok), Some(Tok::Ident(_)))
                    && self.t.get(self.i + 2).is_some_and(|t| t.is_sym(">"))
                    && self.t.get(self.i + 3).is_some_and(|t| t.is_sym("."))
                {
                    let Tok::Ident(arg) = &self.t[self.i + 1].tok else {
                        unreachable!()
                    };
                    let name = format!("{s}<{}>", arg.to_ascii_lowercase());
                    self.i += 3;
                    Expr::Ident(name, pos.clone())
                } else {
                    Expr::Ident(s.clone(), pos.clone())
                }
            }
            _ => return self.err("ожидалось выражение"),
        };
        self.postfix(base)
    }

    /// Skip an anonymous function: header, declarations and `begin ... end`.
    fn lambda(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        self.i += 1;
        let mut params = Vec::new();
        let mut params_ok = true;
        if self.eat_sym("(") {
            let mut depth = 1;
            let mut expect_name = true;
            while depth > 0 {
                let t = self.next()?;
                depth += t.is_sym("(") as i32 - t.is_sym(")") as i32;
                match &t.tok {
                    Tok::Ident(n) if expect_name && depth == 1 => {
                        let l = n.to_ascii_lowercase();
                        if !matches!(l.as_str(), "const" | "var" | "out") {
                            params.push(l);
                        }
                    }
                    Tok::Sym(":") if depth == 1 => expect_name = false,
                    Tok::Sym(";") if depth == 1 => expect_name = true,
                    Tok::Sym(",") if depth == 1 && expect_name => {}
                    Tok::Sym("=") if depth == 1 => params_ok = false,
                    _ => {}
                }
            }
        }
        if self.eat_sym(":") {
            self.type_name()?;
        }
        let mut has_decls = false;
        while !self.at_kw("begin") {
            has_decls = true;
            self.next()?;
        }
        // Try to parse the body; if that fails, skip to the matching end.
        let start = self.i;
        if params_ok
            && !has_decls
            && let Ok(body) = self.block()
        {
            return Ok(Expr::Lambda(pos, std::rc::Rc::new(Some((params, body)))));
        }
        self.i = start;
        let mut depth = 0;
        loop {
            let t = self.next()?;
            if t.is("begin") || t.is("case") || t.is("try") {
                depth += 1;
            } else if t.is("end") {
                depth -= 1;
                if depth == 0 {
                    return Ok(Expr::Lambda(pos, std::rc::Rc::new(None)));
                }
            }
        }
    }

    fn postfix(&mut self, mut e: Expr) -> PResult<Expr> {
        loop {
            let pos = self.pos();
            if self.eat_sym("(") {
                let mut args = Vec::new();
                if !self.eat_sym(")") {
                    loop {
                        args.push(self.expr()?);
                        if self.eat_sym(")") {
                            break;
                        }
                        self.expect_sym(",")?;
                    }
                }
                e = Expr::Call(Box::new(e), args, pos);
            } else if self.eat_sym(".") {
                let name = self.ident()?;
                e = Expr::Member(Box::new(e), name, pos);
            } else if self.at_sym("[") && !matches!(e, Expr::Set(..)) {
                self.i += 1;
                let mut idx = vec![self.expr()?];
                while self.eat_sym(",") {
                    idx.push(self.expr()?);
                }
                self.expect_sym("]")?;
                e = Expr::Index(Box::new(e), idx, pos);
            } else if self.eat_sym("^") {
                // dereference: an identity for us
            } else {
                return Ok(e);
            }
        }
    }

    // ---------- statements ----------

    /// `begin ... end` (the begin keyword is the current token).
    pub fn block(&mut self) -> PResult<Stmt> {
        self.expect_kw("begin")?;
        let mut v = Vec::new();
        loop {
            if self.eat_kw("end") {
                return Ok(Stmt::Block(v));
            }
            v.push(self.stmt()?);
            if self.eat_kw("end") {
                return Ok(Stmt::Block(v));
            }
            self.expect_sym(";")?;
        }
    }

    pub fn stmt(&mut self) -> PResult<Stmt> {
        let pos = self.pos();
        let t = self.peek()?;
        if t.is_sym(";") || t.is("end") || t.is("else") {
            return Ok(Stmt::Empty);
        }
        if t.is("begin") {
            return self.block();
        }
        if self.eat_kw("if") {
            let c = self.expr()?;
            self.expect_kw("then")?;
            let a = self.stmt()?;
            let b = if self.eat_kw("else") {
                Some(Box::new(self.stmt()?))
            } else {
                None
            };
            return Ok(Stmt::If(c, Box::new(a), b, pos));
        }
        if self.eat_kw("var") {
            let name = self.ident()?;
            if self.eat_sym(":") {
                self.type_name()?;
            }
            let v = if self.eat_sym(":=") {
                Some(self.expr()?)
            } else {
                None
            };
            return Ok(Stmt::Var(name, v, pos));
        }
        if self.eat_kw("case") {
            let e = self.expr()?;
            self.expect_kw("of")?;
            let mut arms = Vec::new();
            let mut els = Vec::new();
            loop {
                if self.eat_kw("end") {
                    break;
                }
                if self.eat_kw("else") {
                    loop {
                        if self.eat_kw("end") {
                            break;
                        }
                        els.push(self.stmt()?);
                        if !self.eat_sym(";") {
                            self.expect_kw("end")?;
                            break;
                        }
                    }
                    break;
                }
                let mut labels = Vec::new();
                loop {
                    let a = self.expr()?;
                    labels.push(if self.eat_sym("..") {
                        Expr::Range(Box::new(a), Box::new(self.expr()?))
                    } else {
                        a
                    });
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                self.expect_sym(":")?;
                arms.push((labels, self.stmt()?));
                if !self.eat_sym(";") {
                    if self.at_kw("else") {
                        continue;
                    }
                    self.expect_kw("end")?;
                    break;
                }
            }
            return Ok(Stmt::Case(e, arms, els, pos));
        }
        if self.eat_kw("try") {
            let mut body = Vec::new();
            loop {
                if self.at_kw("except") || self.at_kw("finally") {
                    break;
                }
                body.push(self.stmt()?);
                if !self.eat_sym(";") && !(self.at_kw("except") || self.at_kw("finally")) {
                    return self.err("ожидалось ; в try");
                }
            }
            self.i += 1;
            let mut depth = 1;
            while depth > 0 {
                let t = self.next()?;
                if t.is("begin") || t.is("case") || t.is("try") {
                    depth += 1;
                } else if t.is("end") {
                    depth -= 1;
                }
            }
            return Ok(Stmt::Try(body));
        }
        if self.eat_kw("for") {
            self.eat_kw("var");
            let v = self.ident()?;
            if self.eat_sym(":") {
                self.type_name()?;
            }
            self.expect_sym(":=")?;
            let a = self.expr()?;
            let down = if self.eat_kw("downto") {
                true
            } else {
                self.expect_kw("to")?;
                false
            };
            let b = self.expr()?;
            self.expect_kw("do")?;
            let body = self.stmt()?;
            return Ok(Stmt::For(v, a, b, down, Box::new(body), pos));
        }
        if let Some(k) = kw(t)
            && matches!(
                k.as_str(),
                "while" | "repeat" | "with" | "raise" | "goto" | "asm"
            )
        {
            return self.err(&format!("оператор {k} не поддерживается"));
        }
        let lhs = self.expr()?;
        if self.eat_sym(":=") {
            let rhs = self.expr()?;
            return Ok(Stmt::Assign(lhs, rhs, pos));
        }
        Ok(Stmt::Call(lhs, pos))
    }

    /// A type name in a declaration: a dotted identifier, `array of X`, `set of X`.
    pub fn type_name(&mut self) -> PResult<String> {
        let mut parts = Vec::new();
        loop {
            let id = self.ident()?;
            let l = id.to_ascii_lowercase();
            parts.push(l.clone());
            if l == "array" || l == "set" {
                if self.eat_sym("[") {
                    while !self.eat_sym("]") {
                        self.next()?;
                    }
                }
                self.expect_kw("of")?;
                parts.push("of".into());
                continue;
            }
            if self.eat_sym(".") {
                continue;
            }
            return Ok(parts.join(" "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lex::lex;

    #[test]
    fn precedence_and_calls() {
        let t = lex("t", "a.B(1, [2, 3..4]).C or x = y").unwrap();
        let mut p = Parser::new(&t, 0);
        let e = p.expr().unwrap();
        assert!(matches!(e, Expr::Bin("=", ..)));
        assert_eq!(p.i, t.len());
    }

    #[test]
    fn statements() {
        let src = "begin if GameMode = gmSSE then x := 1 else begin y := 2; end; case a of 1, 2: z := 3; else w := 4; end; end";
        let t = lex("t", src).unwrap();
        let mut p = Parser::new(&t, 0);
        let Stmt::Block(v) = p.block().unwrap() else {
            panic!()
        };
        assert_eq!(v.len(), 2);
        assert_eq!(p.i, t.len());
    }
}
