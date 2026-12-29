//! Condition text and parsing it back. Grammar: docs/formats/conditions.md:
//!
//! ```text
//! [RunOn.]Function(parameters) operator value [AND|OR] [tags]
//! Target.GetActorValue(Health) < 0.5 OR
//! Reference(MQ101Ref).GetDistance(PlayerRef) <= 500 AND [swap]
//! QuestAlias(3).GetIsID(Alias(2)) == GameDaysPassed AND
//! ```

use openck_defs::condition_function_by_name;
use openck_lang::{pick, tr};

use crate::params::{ParamKind, enum_find, enum_name_raw, enum_raw, schema};
use crate::{Condition, Error, Names, Op, Result, flag, run_on};

// ---------- output ----------

/// Whether a string can be a name without quotes.
fn is_bare(s: &str) -> bool {
    let mut it = s.chars();
    it.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && it.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.eq_ignore_ascii_case("None")
        && s != "_"
}

pub(crate) fn quote(b: &[u8]) -> String {
    let mut s = String::from("\"");
    for &c in b {
        match c {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            0x20..=0x7E => s.push(c as char),
            _ => s.push_str(&format!("\\x{c:02X}")),
        }
    }
    s.push('"');
    s
}

fn name_text(n: &str) -> String {
    if is_bare(n) {
        n.to_string()
    } else {
        quote(n.as_bytes())
    }
}

/// A form: editor ID if it leads to the same form, otherwise `0x0001ABCD`; 0 is `None`.
pub(crate) fn form_text(id: u32, names: &dyn Names) -> String {
    if id == 0 {
        return "None".into();
    }
    match names.name(id) {
        Some(n) if names.find(&n) == Some(id) => name_text(&n),
        _ => format!("0x{id:08X}"),
    }
}

/// f32 as the shortest text that reads back to the same bits; NaN and infinity as `bits(…)`.
pub(crate) fn float_text(bits: u32) -> String {
    let x = f32::from_bits(bits);
    if !x.is_finite() {
        format!("bits(0x{bits:08X})")
    } else if x == 0.0 || (1e-4..1e15).contains(&x.abs()) {
        format!("{x}")
    } else {
        format!("{x:e}")
    }
}

fn enum_text(e: &openck_defs::EnumDef, raw: u32) -> String {
    match enum_name_raw(e, raw) {
        Some(n) => name_text(n),
        None => (raw as i32).to_string(),
    }
}

fn param_text(c: &Condition, k: usize, names: &dyn Names) -> String {
    let raw = c.params[k];
    match c.param_kind(k) {
        ParamKind::None => "_".into(),
        ParamKind::Raw => format!("0x{raw:08X}"),
        ParamKind::Float => float_text(raw),
        ParamKind::Int { signed: true } => (raw as i32).to_string(),
        ParamKind::Int { signed: false } => raw.to_string(),
        // Without CIS (old GetQuestVariable): the number from the parameter itself.
        ParamKind::String => match c.string(k) {
            Some(s) => quote(s),
            None => raw.to_string(),
        },
        ParamKind::Alias => format!("Alias({})", raw as i32),
        ParamKind::PackData => format!("PackData({})", raw as i32),
        ParamKind::Enum(e) => enum_text(e, raw),
        ParamKind::Form(_) => form_text(raw, names),
    }
}

pub(crate) fn render(c: &Condition, names: &dyn Names) -> String {
    render_with(c, names, true)
}

/// `conn`: whether to append the AND/OR link.
pub(crate) fn render_with(c: &Condition, names: &dyn Names, conn: bool) -> String {
    let p3 = c.param3.unwrap_or(-1);
    let mut s = match c.run_on {
        run_on::SUBJECT => String::new(),
        run_on::TARGET => "Target.".into(),
        run_on::REFERENCE => format!("Reference({}).", form_text(c.reference, names)),
        run_on::COMBAT_TARGET => "CombatTarget.".into(),
        run_on::LINKED_REFERENCE => "LinkedRef.".into(),
        run_on::QUEST_ALIAS => format!("QuestAlias({p3})."),
        run_on::PACKAGE_DATA => "PackageData.".into(),
        run_on::EVENT_DATA => format!("EventData({}).", enum_text(schema().event_data, p3 as u32)),
        x => format!("RunOn({x})."),
    };
    s.push_str(&c.function_name());
    // Parameters up to the last one the function has.
    let kinds = [c.param_kind(0), c.param_kind(1)];
    let n = kinds
        .iter()
        .rposition(|k| *k != ParamKind::None)
        .map_or(0, |i| i + 1);
    let args: Vec<String> = (0..n).map(|k| param_text(c, k, names)).collect();
    s.push('(');
    s.push_str(&args.join(", "));
    s.push_str(") ");
    s.push_str(c.op.as_str());
    s.push(' ');
    s.push_str(&if c.has(flag::GLOBAL) {
        form_text(c.value, names)
    } else {
        float_text(c.value)
    });
    if conn {
        s.push_str(if c.is_or() { " OR" } else { " AND" });
    }
    if c.has(flag::SWAP) {
        s.push_str(" [swap]");
    }
    if c.has(flag::ALIASES) && !kinds.contains(&ParamKind::Alias) {
        s.push_str(" [aliases]");
    }
    if c.has(flag::PACKDATA) && !kinds.contains(&ParamKind::PackData) {
        s.push_str(" [packdata]");
    }
    if !matches!(c.run_on, run_on::QUEST_ALIAS | run_on::EVENT_DATA) && p3 != -1 {
        s.push_str(&format!(" [p3={p3}]"));
    }
    s
}

// ---------- parsing ----------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Str(Vec<u8>),
    Num(String),
    Sym(&'static str),
}

fn err<T>(pos: usize, msg: impl Into<String>) -> Result<T> {
    Err(Error::Parse {
        pos,
        msg: msg.into(),
    })
}

fn lex(s: &str) -> Result<Vec<(usize, Tok)>> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let num_start = c.is_ascii_digit()
            || (c == b'.' || c == b'-' || c == b'+')
                && b.get(i + 1)
                    .is_some_and(|d| d.is_ascii_digit() || *d == b'.');
        if num_start {
            i += 1;
            let hex = b[start..].starts_with(b"0x") || b[start..].starts_with(b"0X");
            while i < b.len() {
                let d = b[i];
                let exp_sign = (d == b'+' || d == b'-') && !hex && matches!(b[i - 1], b'e' | b'E');
                if d.is_ascii_alphanumeric() || d == b'.' || exp_sign {
                    i += 1;
                } else {
                    break;
                }
            }
            out.push((start, Tok::Num(s[start..i].to_string())));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push((start, Tok::Ident(s[start..i].to_string())));
        } else if c == b'"' {
            i += 1;
            let mut v = Vec::new();
            loop {
                match b.get(i) {
                    None => return err(start, pick("no closing quote", "нет закрывающей кавычки")),
                    Some(b'"') => {
                        i += 1;
                        break;
                    }
                    Some(b'\\') => match b.get(i + 1) {
                        Some(b'"') => {
                            v.push(b'"');
                            i += 2;
                        }
                        Some(b'\\') => {
                            v.push(b'\\');
                            i += 2;
                        }
                        Some(b'x') => {
                            let h = s
                                .get(i + 2..i + 4)
                                .and_then(|h| u8::from_str_radix(h, 16).ok());
                            let Some(h) = h else {
                                return err(i, pick("two hex digits are expected after \\x",
                                    "после \\x ждём две hex-цифры"));
                            };
                            v.push(h);
                            i += 4;
                        }
                        _ => return err(i, pick("only \\\", \\\\ and \\xNN are allowed in a string",
                            "в строке допустимы только \\\", \\\\ и \\xNN")),
                    },
                    Some(&d) => {
                        v.push(d);
                        i += 1;
                    }
                }
            }
            out.push((start, Tok::Str(v)));
        } else {
            const SYMS: [&str; 13] = [
                "==", "!=", ">=", "<=", ">", "<", "(", ")", ",", ".", "[", "]", "=",
            ];
            let Some(sym) = SYMS.iter().find(|x| b[i..].starts_with(x.as_bytes())) else {
                return err(
                    i,
                    tr!("unexpected character '{}'", "неожиданный символ «{}»", s[i..].chars().next().unwrap()),
                );
            };
            i += sym.len();
            out.push((start, Tok::Sym(sym)));
        }
    }
    Ok(out)
}

#[derive(Debug)]
enum Arg {
    Ident(String),
    Str(Vec<u8>),
    Num(String),
    Call(String, Vec<(usize, Arg)>),
}

struct P {
    toks: Vec<(usize, Tok)>,
    i: usize,
    end: usize,
}

impl P {
    fn pos(&self) -> usize {
        self.toks.get(self.i).map_or(self.end, |t| t.0)
    }
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.1)
    }
    fn eat(&mut self, sym: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Sym(s)) if *s == sym) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, sym: &str) -> Result<()> {
        if self.eat(sym) {
            Ok(())
        } else {
            err(self.pos(), tr!("expected '{sym}'", "ждём «{sym}»"))
        }
    }
    fn ident(&mut self, what: &str) -> Result<(usize, String)> {
        let pos = self.pos();
        match self.peek() {
            Some(Tok::Ident(s)) => {
                let s = s.clone();
                self.i += 1;
                Ok((pos, s))
            }
            _ => err(pos, tr!("expected {what}", "ждём {what}")),
        }
    }
    fn args(&mut self) -> Result<Vec<(usize, Arg)>> {
        let mut v = Vec::new();
        if self.eat(")") {
            return Ok(v);
        }
        loop {
            v.push(self.arg()?);
            if self.eat(")") {
                return Ok(v);
            }
            self.expect(",")?;
        }
    }
    fn arg(&mut self) -> Result<(usize, Arg)> {
        let pos = self.pos();
        let a = match self.toks.get(self.i).map(|t| t.1.clone()) {
            Some(Tok::Ident(s)) => {
                self.i += 1;
                if self.eat("(") {
                    Arg::Call(s, self.args()?)
                } else {
                    Arg::Ident(s)
                }
            }
            Some(Tok::Str(s)) => {
                self.i += 1;
                Arg::Str(s)
            }
            Some(Tok::Num(s)) => {
                self.i += 1;
                Arg::Num(s)
            }
            _ => return err(pos, pick("expected a value", "ждём значение")),
        };
        Ok((pos, a))
    }
}

fn parse_int(s: &str) -> Option<i64> {
    let (neg, t) = match s.strip_prefix('-') {
        Some(t) => (true, t),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse::<i64>().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// An integer in the 32 bits of CTDA: from −2³¹ to 2³² − 1.
fn int32((pos, a): &(usize, Arg)) -> Result<u32> {
    match a {
        Arg::Num(s) => match parse_int(s) {
            Some(v) if (-(1i64 << 31)..(1i64 << 32)).contains(&v) => Ok(v as u32),
            Some(_) => err(*pos, tr!("{s} does not fit in 32 bits", "{s} не влезает в 32 бита")),
            None => err(*pos, tr!("expected an integer, not {s}", "ждём целое, а не {s}")),
        },
        _ => err(*pos, pick("expected an integer", "ждём целое")),
    }
}

fn float_bits((pos, a): &(usize, Arg)) -> Result<u32> {
    match a {
        Arg::Num(s) if !s.starts_with("0x") => match s.parse::<f32>() {
            Ok(x) => Ok(x.to_bits()),
            Err(_) => err(*pos, tr!("expected a number, not {s}", "ждём число, а не {s}")),
        },
        Arg::Call(n, inner) if n.eq_ignore_ascii_case("bits") && inner.len() == 1 => {
            int32(&inner[0])
        }
        _ => err(*pos, pick("expected a number", "ждём число")),
    }
}

fn form(arg: &(usize, Arg), names: &dyn Names) -> Result<u32> {
    let pos = arg.0;
    let name = match &arg.1 {
        Arg::Ident(s) if s.eq_ignore_ascii_case("None") => return Ok(0),
        Arg::Num(s) if s.starts_with("0x") || s.starts_with("0X") => return int32(arg),
        Arg::Ident(s) => s.clone(),
        Arg::Str(b) => String::from_utf8_lossy(b).into_owned(),
        _ => return err(pos, pick("expected a form: an editor ID, 0x… or None", "ждём форму: editor ID, 0x… или None")),
    };
    names
        .find(&name)
        .map_or_else(|| err(pos, tr!("no form '{name}'", "нет формы «{name}»")), Ok)
}

fn enum_val(e: &openck_defs::EnumDef, arg: &(usize, Arg)) -> Result<u32> {
    let name = match &arg.1 {
        Arg::Num(_) => return int32(arg),
        Arg::Ident(s) => s.clone(),
        Arg::Str(b) => String::from_utf8_lossy(b).into_owned(),
        _ => return err(arg.0, pick("expected the name of a value", "ждём имя значения")),
    };
    match enum_find(e, &name) {
        Some(v) => Ok(enum_raw(v)),
        None => err(arg.0, tr!("no value '{name}'", "нет значения «{name}»")),
    }
}

/// `Alias(n)` / `PackData(n)`.
fn wrapped(arg: &(usize, Arg), what: &str) -> Result<u32> {
    match &arg.1 {
        Arg::Call(n, inner) if n.eq_ignore_ascii_case(what) && inner.len() == 1 => int32(&inner[0]),
        _ => err(arg.0, tr!("expected {what}(n)", "ждём {what}(n)")),
    }
}

fn function_index(pos: usize, name: &str) -> Result<u16> {
    if let Some(f) = condition_function_by_name(name) {
        return Ok(f.index);
    }
    if let Some(n) = name.strip_prefix("Fn").and_then(|n| n.parse::<u16>().ok()) {
        return Ok(n);
    }
    err(pos, tr!("no function '{name}'", "нет функции «{name}»"))
}

pub(crate) fn parse(s: &str, names: &dyn Names) -> Result<Condition> {
    let mut p = P {
        toks: lex(s)?,
        i: 0,
        end: s.len(),
    };
    let mut c = Condition::default();

    // [RunOn.]Function(…)
    let (pos1, name1) = p.ident(pick("a function", "функцию"))?;
    let args1 = if p.eat("(") { Some(p.args()?) } else { None };
    let (fpos, fname, fargs) = if p.eat(".") {
        run_on_from(&mut c, pos1, &name1, args1.as_deref(), names)?;
        let (fpos, fname) = p.ident(pick("a function", "функцию"))?;
        p.expect("(")?;
        (fpos, fname, p.args()?)
    } else {
        let Some(a) = args1 else {
            return err(p.pos(), pick("expected '(' after the name of the function", "ждём «(» после имени функции"));
        };
        (pos1, name1, a)
    };
    c.function = function_index(fpos, &fname)?;

    // Operator and value.
    let opos = p.pos();
    c.op = match p.toks.get(p.i).map(|t| t.1.clone()) {
        Some(Tok::Sym(s)) if matches!(s, "==" | "!=" | ">" | ">=" | "<" | "<=") => {
            p.i += 1;
            match s {
                "==" => Op::Eq,
                "!=" => Op::Ne,
                ">" => Op::Gt,
                ">=" => Op::Ge,
                "<" => Op::Lt,
                _ => Op::Le,
            }
        }
        Some(Tok::Ident(s)) if s == "op6" || s == "op7" => {
            p.i += 1;
            Op::Invalid(if s == "op6" { 6 } else { 7 })
        }
        _ => return err(opos, pick("expected an operator (==, !=, >, >=, <, <=)", "ждём оператор (==, !=, >, >=, <, <=)")),
    };
    let value = p.arg()?;
    match &value.1 {
        Arg::Ident(_) | Arg::Str(_) => {
            c.set(flag::GLOBAL, true);
            c.value = form(&value, names)?;
        }
        Arg::Num(s) if s.starts_with("0x") || s.starts_with("0X") => {
            c.set(flag::GLOBAL, true);
            c.value = form(&value, names)?;
        }
        _ => c.value = float_bits(&value)?,
    }

    // AND / OR.
    if let Some(Tok::Ident(s)) = p.peek() {
        if s.eq_ignore_ascii_case("OR") {
            c.set(flag::OR, true);
            p.i += 1;
        } else if s.eq_ignore_ascii_case("AND") {
            p.i += 1;
        }
    }

    // Tags.
    let mut p3_tag = None;
    while p.eat("[") {
        let (tpos, tag) = p.ident(pick("a label", "метку"))?;
        match tag.to_ascii_lowercase().as_str() {
            "swap" => c.set(flag::SWAP, true),
            "aliases" => c.set(flag::ALIASES, true),
            "packdata" => c.set(flag::PACKDATA, true),
            "p3" => {
                p.expect("=")?;
                p3_tag = Some(int32(&p.arg()?)? as i32);
            }
            _ => {
                return err(
                    tpos,
                    tr!("no label '{tag}' (swap, aliases, packdata, p3=N)",
                        "нет метки «{tag}» (swap, aliases, packdata, p3=N)"),
                );
            }
        }
        p.expect("]")?;
    }
    if p.i < p.toks.len() {
        return err(p.pos(), pick("something extra at the end of the condition", "лишнее в конце условия"));
    }
    if let Some(v) = p3_tag {
        if matches!(c.run_on, run_on::QUEST_ALIAS | run_on::EVENT_DATA) {
            return err(s.len(), pick("p3 of QuestAlias and EventData is given in brackets",
                "p3 у QuestAlias и EventData задаётся в скобках"));
        }
        c.param3 = Some(v);
    }

    // Parameters: first the alias and Package Data flags, since parameter types depend on them.
    if fargs.len() > 2 {
        return err(fargs[2].0, pick("a condition function has two parameters at most",
            "у функции условия не больше двух параметров"));
    }
    for (k, a) in fargs.iter().enumerate() {
        if c.param_is_ref(k)
            && let Arg::Call(n, _) = &a.1
        {
            if n.eq_ignore_ascii_case("Alias") {
                c.set(flag::ALIASES, true);
            } else if n.eq_ignore_ascii_case("PackData") {
                c.set(flag::PACKDATA, true);
            }
        }
    }
    for k in 0..2 {
        let kind = c.param_kind(k);
        let Some(a) = fargs.get(k) else {
            if kind != ParamKind::None {
                return err(s.len(), tr!("{fname} has no parameter {}", "у {fname} нет параметра {}", k + 1));
            }
            continue;
        };
        match kind {
            ParamKind::None => {
                if !matches!(&a.1, Arg::Ident(x) if x == "_") {
                    return err(a.0, tr!("{fname} has no parameter {}: write _",
                        "у {fname} нет параметра {}: пишите _", k + 1));
                }
            }
            ParamKind::Raw | ParamKind::Int { .. } => c.params[k] = int32(a)?,
            ParamKind::Float => c.params[k] = float_bits(a)?,
            ParamKind::String => match &a.1 {
                Arg::Str(b) => {
                    let mut b = b.clone();
                    b.push(0);
                    c.strings[k] = Some(b);
                }
                Arg::Num(_) => c.params[k] = int32(a)?,
                _ => return err(a.0, pick("expected a string in quotes or a number", "ждём строку в кавычках или число")),
            },
            ParamKind::Alias => c.params[k] = wrapped(a, "Alias")?,
            ParamKind::PackData => c.params[k] = wrapped(a, "PackData")?,
            ParamKind::Enum(e) => c.params[k] = enum_val(e, a)?,
            ParamKind::Form(_) => c.params[k] = form(a, names)?,
        }
    }
    Ok(c)
}

fn run_on_from(
    c: &mut Condition,
    pos: usize,
    name: &str,
    args: Option<&[(usize, Arg)]>,
    names: &dyn Names,
) -> Result<()> {
    let lower = name.to_ascii_lowercase();
    let one = |what: &str| -> Result<&(usize, Arg)> {
        match args {
            Some([a]) => Ok(a),
            _ => err(pos, tr!("{name}: expected {what} in brackets", "{name}: ждём {what} в скобках")),
        }
    };
    let none = || -> Result<()> {
        match args {
            None => Ok(()),
            Some(_) => err(pos, tr!("{name}: no brackets here", "{name}: без скобок")),
        }
    };
    match lower.as_str() {
        "subject" => none()?,
        "target" => {
            none()?;
            c.run_on = run_on::TARGET;
        }
        "combattarget" => {
            none()?;
            c.run_on = run_on::COMBAT_TARGET;
        }
        "linkedref" => {
            none()?;
            c.run_on = run_on::LINKED_REFERENCE;
        }
        "packagedata" => {
            none()?;
            c.run_on = run_on::PACKAGE_DATA;
        }
        "reference" => {
            c.run_on = run_on::REFERENCE;
            c.reference = form(one(pick("a reference", "ссылку"))?, names)?;
        }
        "questalias" => {
            c.run_on = run_on::QUEST_ALIAS;
            c.param3 = Some(int32(one(pick("the number of an alias", "номер алиаса"))?)? as i32);
        }
        "eventdata" => {
            c.run_on = run_on::EVENT_DATA;
            c.param3 = Some(enum_val(schema().event_data, one(pick("event data", "данные события"))?)? as i32);
        }
        "runon" => c.run_on = int32(one(pick("a number", "номер"))?)?,
        _ => {
            return err(
                pos,
                tr!(
                    "no Run On '{name}' (Target, Reference(…), CombatTarget, LinkedRef, QuestAlias(n), PackageData, EventData(…))",
                        "нет Run On «{name}» (Target, Reference(…), CombatTarget, LinkedRef, \
                     QuestAlias(n), PackageData, EventData(…))"
                ),
            );
        }
    }
    Ok(())
}
