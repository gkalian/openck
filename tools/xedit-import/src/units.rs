//! Collecting declarations from xEdit units: function headers (with default parameters), bodies,
//! typed constants (signatures), enumerated type values, the body of `TwbGameDefTES5.Define`.

use std::collections::HashMap;

use crate::lex::{Pos, Token};
use crate::parse::{Expr, PResult, Parser, Stmt};

#[derive(Clone, Debug)]
pub struct Param {
    /// The name in lowercase.
    pub name: String,
    /// The type in lowercase: `string`, `twbsignature`, `array of iwbvaluedef`…
    pub ty: String,
    pub default: Option<Expr>,
}

#[derive(Debug)]
pub struct Func {
    /// The name as in the source.
    pub name: String,
    pub class: Option<String>,
    pub params: Vec<Param>,
    pub is_function: bool,
    /// The unit and the index of the body's `begin` token (if there is a body).
    pub body: Option<(usize, usize)>,
    pub unit: usize,
    pub pos: Pos,
}

pub struct Unit {
    pub tokens: Vec<Token>,
}

pub struct World {
    pub units: Vec<Unit>,
    pub funcs: Vec<Func>,
    /// Name (lowercase) → overloads in priority order.
    pub by_name: HashMap<String, Vec<usize>>,
    /// Constants: name → (type, expression, unit).
    pub consts: HashMap<String, (Option<String>, Expr)>,
    /// An enumerated type value → (type, ordinal).
    pub enums: HashMap<String, (String, i64)>,
    /// A class property → the field or getter it is read from (`property X: T read gdX`).
    pub props: HashMap<String, String>,
}

const DIRECTIVES: &[&str] = &[
    "overload",
    "virtual",
    "override",
    "reintroduce",
    "abstract",
    "inline",
    "static",
    "stdcall",
    "cdecl",
    "register",
    "dynamic",
    "forward",
    "external",
    "final",
];

impl World {
    /// `units` are in overload priority order: game definitions before common ones, common ones before
    /// `wbInterface` (the same signature in an earlier unit overrides a later one).
    pub fn load(units: Vec<Unit>) -> Result<Self, String> {
        let mut w = World {
            units,
            funcs: Vec::new(),
            by_name: HashMap::new(),
            consts: HashMap::new(),
            enums: HashMap::new(),
            props: HashMap::new(),
        };
        for u in 0..w.units.len() {
            w.scan(u)?;
        }
        // Merging duplicates (declaration + implementation, virtual + overridden) by name and
        // parameter list: keep the first one with a body, take defaults from wherever they are.
        let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for (i, f) in w.funcs.iter().enumerate() {
            let key = format!(
                "{}({})",
                f.name.to_ascii_lowercase(),
                f.params
                    .iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            let g = groups.entry(key.clone()).or_default();
            if g.is_empty() {
                order.push(key);
            }
            g.push(i);
        }
        for key in order {
            let g = &groups[&key];
            let keep = g
                .iter()
                .copied()
                .find(|&i| w.funcs[i].body.is_some())
                .unwrap_or(g[0]);
            for &other in g {
                if other == keep {
                    continue;
                }
                for k in 0..w.funcs[keep].params.len() {
                    if w.funcs[keep].params[k].default.is_none()
                        && let Some(d) =
                            w.funcs[other].params.get(k).and_then(|p| p.default.clone())
                    {
                        w.funcs[keep].params[k].default = Some(d);
                    }
                }
            }
            let name = w.funcs[keep].name.to_ascii_lowercase();
            w.by_name.entry(name).or_default().push(keep);
        }
        // Overloads in unit order (priority), within a unit by position.
        for v in w.by_name.values_mut() {
            v.sort_by_key(|&i| i);
            let f = &w.funcs;
            v.sort_by_key(|&i| f[i].unit);
        }
        Ok(w)
    }

    fn scan(&mut self, u: usize) -> Result<(), String> {
        let toks = std::mem::take(&mut self.units[u].tokens);
        let r = self.scan_tokens(u, &toks);
        self.units[u].tokens = toks;
        r
    }

    fn scan_tokens(&mut self, u: usize, t: &[Token]) -> Result<(), String> {
        let mut implementation = false;
        let mut i = 0usize;
        while i < t.len() {
            let tk = &t[i];
            if tk.is("implementation") {
                implementation = true;
                i += 1;
                continue;
            }
            // An enumerated type: `TName = (a, b, c);`
            if tk.is_sym("=")
                && i > 0
                && matches!(t[i - 1].tok, crate::lex::Tok::Ident(_))
                && t.get(i + 1).is_some_and(|x| x.is_sym("("))
                && let Some((names, end)) = enum_list(t, i + 2)
            {
                let ty = ident_lower(&t[i - 1]);
                for (k, n) in names.into_iter().enumerate() {
                    self.enums.insert(n, (ty.clone(), k as i64));
                }
                i = end;
                continue;
            }
            // `property Name[...]: Type read Target`
            if tk.is("property")
                && let Some(crate::lex::Tok::Ident(name)) = t.get(i + 1).map(|x| &x.tok)
            {
                let mut k = i + 2;
                while k < t.len() && !t[k].is_sym(";") && !t[k].is("read") {
                    k += 1;
                }
                if k + 1 < t.len()
                    && t[k].is("read")
                    && let crate::lex::Tok::Ident(target) = &t[k + 1].tok
                {
                    self.props
                        .insert(name.to_ascii_lowercase(), target.to_ascii_lowercase());
                }
                i = k;
                continue;
            }
            if tk.is("const") && !in_parens(t, i) {
                i = self.const_section(t, i + 1);
                continue;
            }
            if (tk.is("function") || tk.is("procedure"))
                && !(i > 0 && (t[i - 1].is_sym("=") || t[i - 1].is_sym(":") || t[i - 1].is("to")))
            {
                i = self.func(u, t, i, implementation)?;
                continue;
            }
            i += 1;
        }
        Ok(())
    }

    fn const_section(&mut self, t: &[Token], mut i: usize) -> usize {
        loop {
            // Ident (: type)? = expr ;
            let Some(crate::lex::Tok::Ident(name)) = t.get(i).map(|x| &x.tok) else {
                return i;
            };
            if is_section_kw(&t[i]) {
                return i;
            }
            let mut p = Parser::new(t, i + 1);
            let ty = if p.eat_sym(":") {
                match p.type_name() {
                    Ok(ty) => Some(ty),
                    Err(_) => return i,
                }
            } else {
                None
            };
            if !p.eat_sym("=") {
                return i;
            }
            let save = p.i;
            match p.expr() {
                Ok(e) if p.at_sym(";") => {
                    self.consts
                        .insert(name.trim_start_matches('&').to_ascii_lowercase(), (ty, e));
                    i = p.i + 1;
                }
                _ => {
                    // A complex constant (array, record): skip to a `;` outside parentheses.
                    let mut depth = 0i32;
                    let mut k = save;
                    while k < t.len() {
                        if t[k].is_sym("(") || t[k].is_sym("[") {
                            depth += 1;
                        } else if t[k].is_sym(")") || t[k].is_sym("]") {
                            depth -= 1;
                        } else if t[k].is_sym(";") && depth <= 0 {
                            break;
                        }
                        k += 1;
                    }
                    i = k + 1;
                }
            }
        }
    }

    /// A function header (and body, if there is one). Returns the index of the token after what was parsed.
    fn func(
        &mut self,
        u: usize,
        t: &[Token],
        start: usize,
        implementation: bool,
    ) -> Result<usize, String> {
        let is_function = t[start].is("function");
        let pos = t[start].pos.clone();
        let mut p = Parser::new(t, start + 1);
        let header = (|| -> PResult<(String, Option<String>, Vec<Param>)> {
            let mut name = p.ident()?;
            let mut class = None;
            while p.eat_sym(".") {
                class = Some(name);
                name = p.ident()?;
            }
            let mut params = Vec::new();
            if p.eat_sym("(") && !p.eat_sym(")") {
                loop {
                    let _ = p.eat_kw("const") || p.eat_kw("var") || p.eat_kw("out");
                    let mut names = vec![p.ident()?];
                    while p.eat_sym(",") {
                        names.push(p.ident()?);
                    }
                    let ty = if p.eat_sym(":") {
                        p.type_name()?
                    } else {
                        String::new()
                    };
                    let default = if p.eat_sym("=") {
                        Some(p.expr()?)
                    } else {
                        None
                    };
                    for n in names {
                        params.push(Param {
                            name: n.to_ascii_lowercase(),
                            ty: ty.clone(),
                            default: default.clone(),
                        });
                    }
                    if p.eat_sym(")") {
                        break;
                    }
                    p.expect_sym(";")?;
                }
            }
            if p.eat_sym(":") {
                p.type_name()?;
            }
            Ok((name, class, params))
        })();
        let Ok((name, class, params)) = header else {
            // Not a header (for example, a procedure type written unusually): skip the token.
            return Ok(start + 1);
        };
        p.eat_sym(";");
        let mut no_body = false;
        while let Ok(tk) = p.peek() {
            let Some(d) = DIRECTIVES.iter().find(|d| tk.is(d)) else {
                break;
            };
            no_body |= matches!(*d, "forward" | "external" | "abstract");
            p.i += 1;
            p.eat_sym(";");
        }
        let mut body = None;
        let next_is_body = p.peek().is_ok_and(|x| {
            x.is("begin") || x.is("var") || x.is("const") || x.is("type") || x.is("label")
        });
        if implementation && !no_body && next_is_body {
            // Declarations up to `begin`; nested functions are not supported (there will be no body).
            let mut k = p.i;
            let mut nested = false;
            while k < t.len() && !t[k].is("begin") {
                nested |= t[k].is("function") || t[k].is("procedure");
                k += 1;
            }
            let end =
                match_end(t, k).ok_or_else(|| format!("{}: нет end у тела {name}", t[k].pos))?;
            if !nested {
                body = Some((u, k));
            }
            p.i = end + 1;
        }
        self.funcs.push(Func {
            name,
            class,
            params,
            is_function,
            body,
            unit: u,
            pos,
        });
        Ok(p.i)
    }

    /// Parse a function body.
    pub fn parse_body(&self, f: &Func) -> PResult<Stmt> {
        let (u, b) = f
            .body
            .ok_or_else(|| format!("{}: у {} нет тела", f.pos, f.name))?;
        let mut p = Parser::new(&self.units[u].tokens, b);
        p.block()
    }

    pub fn find_method(&self, class: &str, name: &str) -> Option<&Func> {
        self.funcs.iter().find(|f| {
            f.name.eq_ignore_ascii_case(name)
                && f.class
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(class))
                && f.body.is_some()
        })
    }
}

fn ident_lower(t: &Token) -> String {
    match &t.tok {
        crate::lex::Tok::Ident(s) => s.to_ascii_lowercase(),
        _ => String::new(),
    }
}

fn is_section_kw(t: &Token) -> bool {
    [
        "type",
        "var",
        "const",
        "function",
        "procedure",
        "implementation",
        "begin",
        "end",
        "uses",
        "resourcestring",
        "threadvar",
        "class",
        "initialization",
        "finalization",
    ]
    .iter()
    .any(|k| t.is(k))
}

/// Is token `i` inside parentheses (header parameters)?
fn in_parens(t: &[Token], i: usize) -> bool {
    let mut depth = 0i32;
    for k in (0..i).rev() {
        if t[k].is_sym(")") {
            depth += 1;
        } else if t[k].is_sym("(") {
            if depth == 0 {
                return true;
            }
            depth -= 1;
        } else if t[k].is("begin")
            || t[k].is("end")
            || t[k].is("implementation")
            || t[k].is("interface")
        {
            return false;
        }
    }
    false
}

/// `a, b, c)` starting at `i`: a list of enumeration values (`= N` is allowed, which we do not
/// support: such types are skipped).
fn enum_list(t: &[Token], mut i: usize) -> Option<(Vec<String>, usize)> {
    let mut names = Vec::new();
    loop {
        let crate::lex::Tok::Ident(n) = &t.get(i)?.tok else {
            return None;
        };
        names.push(n.to_ascii_lowercase());
        i += 1;
        if t.get(i)?.is_sym(")") {
            return Some((names, i + 1));
        }
        if !t.get(i)?.is_sym(",") {
            return None;
        }
        i += 1;
    }
}

/// Index of the `end` closing the `begin` at position `b`.
fn match_end(t: &[Token], b: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, x) in t.iter().enumerate().skip(b) {
        if x.is("begin") || x.is("case") || x.is("try") || x.is("asm") || x.is("record") {
            depth += 1;
        } else if x.is("end") {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}
