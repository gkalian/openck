//! The condition function table (`wbConditionFunctions`) and their parameter types (`TConditionParameterType`)
//! from `wbDefinitionsTES5.pas` → `crates/openck-defs/src/generated/conditions.rs`. The callbacks
//! `wbConditionParam1Decider`/`wbConditionParam2Decider` choose CTDA parameter types from it.

use std::fmt::Write;

use crate::lex::{Tok, Token};

/// A condition function: number, name, the types of three parameters (`TConditionParameterType` ordinals).
pub struct Function {
    pub index: i64,
    pub name: String,
    pub params: [usize; 3],
}

fn ident(t: &Token) -> Option<&str> {
    match &t.tok {
        Tok::Ident(s) => Some(s),
        _ => None,
    }
}

/// Values of an enumeration `name = (a, b, c);` in their original case.
fn enum_values(t: &[Token], name: &str) -> Result<Vec<String>, String> {
    let at = (0..t.len().saturating_sub(2))
        .find(|&i| t[i].is(name) && t[i + 1].is_sym("=") && t[i + 2].is_sym("("))
        .ok_or_else(|| format!("нет перечисления {name}"))?;
    let mut out = Vec::new();
    let mut i = at + 3;
    loop {
        let n = t.get(i).and_then(ident).ok_or("ожидалось имя значения")?;
        out.push(n.to_string());
        i += 1;
        match t.get(i) {
            Some(x) if x.is_sym(",") => i += 1,
            Some(x) if x.is_sym(")") => return Ok(out),
            _ => return Err(format!("{name}: неожиданный токен")),
        }
    }
}

/// Parse `wbConditionFunctions : array[..] of TConditionFunction = ( (Index: ..; Name: ..), ... );`.
pub fn extract(t: &[Token]) -> Result<(Vec<String>, Vec<Function>), String> {
    let types = enum_values(t, "TConditionParameterType")?;
    let type_of = |s: &str| {
        types
            .iter()
            .position(|x| x.eq_ignore_ascii_case(s))
            .ok_or_else(|| format!("неизвестный тип параметра {s}"))
    };
    let at = (0..t.len())
        .find(|&i| t[i].is("wbConditionFunctions") && t.get(i + 1).is_some_and(|x| x.is_sym(":")))
        .ok_or("нет wbConditionFunctions")?;
    let mut i = at;
    while !t[i].is_sym("=") {
        i += 1;
    }
    i += 1;
    if !t[i].is_sym("(") {
        return Err("wbConditionFunctions: ожидалась (".into());
    }
    i += 1;
    let mut out = Vec::new();
    loop {
        if !t.get(i).is_some_and(|x| x.is_sym("(")) {
            return Err("wbConditionFunctions: ожидалась ( элемента".into());
        }
        i += 1;
        let mut f = Function {
            index: -1,
            name: String::new(),
            params: [0; 3],
        };
        while !t[i].is_sym(")") {
            let key = ident(&t[i])
                .ok_or("ожидалось имя поля")?
                .to_ascii_lowercase();
            if !t[i + 1].is_sym(":") {
                return Err(format!("{key}: ожидалось :"));
            }
            let v = &t[i + 2];
            match (key.as_str(), &v.tok) {
                ("index", Tok::Int(n)) => f.index = *n,
                ("name", Tok::Str(s)) => f.name = s.clone(),
                ("paramtype1" | "paramtype2" | "paramtype3", Tok::Ident(s)) => {
                    let k = key.as_bytes()[9] - b'1';
                    f.params[k as usize] = type_of(s)?;
                }
                _ => return Err(format!("wbConditionFunctions: поле {key} не поддержано")),
            }
            i += 3;
            if t[i].is_sym(";") {
                i += 1;
            }
        }
        if f.index < 0 || f.name.is_empty() {
            return Err("wbConditionFunctions: элемент без Index или Name".into());
        }
        out.push(f);
        i += 1;
        match t.get(i) {
            Some(x) if x.is_sym(",") => i += 1,
            Some(x) if x.is_sym(")") => break,
            _ => return Err("wbConditionFunctions: неожиданный токен".into()),
        }
    }
    if !out.windows(2).all(|w| w[0].index < w[1].index) {
        return Err(
            "wbConditionFunctions не отсортирована по Index — поиск делением не сработает".into(),
        );
    }
    Ok((types, out))
}

/// The text of `conditions.rs` (without the license header: the caller adds it).
pub fn emit(types: &[String], funcs: &[Function]) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "/// Condition function parameter types (`TConditionParameterType`), by ordinal.\n\
         pub static CONDITION_PARAM_TYPES: &[&str] = &[{}];\n",
        types
            .iter()
            .map(|x| format!("{x:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(
        s,
        "/// CTDA condition functions in ascending number order (`wbConditionFunctions`).\n\
         pub static CONDITION_FUNCTIONS: &[ConditionFunction] = &["
    );
    for f in funcs {
        let _ = writeln!(
            s,
            "ConditionFunction {{ index: {}, name: {:?}, params: [{}, {}, {}] }},",
            f.index, f.name, f.params[0], f.params[1], f.params[2]
        );
    }
    s.push_str("];\n");
    s
}
