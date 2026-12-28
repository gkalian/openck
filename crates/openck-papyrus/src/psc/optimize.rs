//! The `-op` optimization (docs/formats/papyrus.md#оптимизация--op): constant folding. The rules were taken from
//! PapyrusCompiler (ADR-0014: rules only, the implementation is our own).
//!
//! A constant remembers its text: converting to a string takes the text as is (`1.50 as String` gives "1.50"), and a
//! float folding result goes through text with seven significant digits.

use crate::psc::Type;

/// A constant's value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Lit {
    None,
    Int(i32),
    Float(f32),
    Bool(bool),
    /// A string without quotes, escape sequences not yet expanded.
    Str(String),
}

/// A constant and its text. For a string, the text is the contents of the quotes as in the source.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Const {
    pub lit: Lit,
    pub text: String,
}

/// A folding error: the compiler with `-op` does not build such a script.
pub(crate) type Fold = Option<Result<Const, &'static str>>;

impl Const {
    pub fn int(i: i32) -> Const {
        Const { lit: Lit::Int(i), text: i.to_string() }
    }

    /// A float goes through text: seven significant digits, and ".0" is appended if there is no dot.
    pub fn float(f: f32) -> Const {
        let g = g7(f);
        let v = g.parse::<f32>().unwrap_or(f);
        let text = if g.contains('.') { g } else { format!("{g}.0") };
        Const { lit: Lit::Float(v), text }
    }

    pub fn bool(b: bool) -> Const {
        Const { lit: Lit::Bool(b), text: if b { "True" } else { "False" }.into() }
    }

    /// Truthiness: a number is non-zero, a string non-empty, `None` is false.
    pub fn truth(&self) -> bool {
        match &self.lit {
            Lit::None => false,
            Lit::Int(i) => *i != 0,
            // Zero and the smallest denormal.
            Lit::Float(f) => f.abs() > f32::from_bits(1),
            Lit::Bool(_) => self.text.eq_ignore_ascii_case("true"),
            Lit::Str(s) => !s.is_empty(),
        }
    }
}

/// Converting a constant to a simple type. Converting to the same type is not folded (it stays an instruction), nor is
/// `None` to a number.
pub(crate) fn cast(c: &Const, to: &Type) -> Fold {
    Some(Ok(match (to, &c.lit) {
        (Type::Int, Lit::Float(f)) => Const::int(trunc(*f)),
        (Type::Int, Lit::Str(s)) => match parse_int(s) {
            Some(i) => Const::int(i),
            None => return Some(Err("String cannot be cast to an integer")),
        },
        (Type::Int, Lit::Bool(_)) => Const::int(i32::from(c.truth())),
        (Type::Float, Lit::Int(i)) => Const::float(*i as f32),
        (Type::Float, Lit::Str(s)) => match parse_float(s) {
            Some(f) => Const::float(f),
            None => return Some(Err("String cannot be cast to a float")),
        },
        (Type::Float, Lit::Bool(_)) => Const::float(if c.truth() { 1.0 } else { 0.0 }),
        (Type::Str, Lit::Int(_) | Lit::Float(_) | Lit::Bool(_) | Lit::None) => Const { lit: Lit::Str(c.text.clone()), text: c.text.clone() },
        (Type::Bool, Lit::Int(_) | Lit::Float(_) | Lit::Str(_) | Lit::None) => Const::bool(c.truth()),
        _ => return None,
    }))
}

/// `+ - * / %` on two constants of one type; strings are only added.
pub(crate) fn arithmetic(o: &str, a: &Const, b: &Const) -> Fold {
    Some(Ok(match (&a.lit, &b.lit) {
        (Lit::Int(x), Lit::Int(y)) => {
            let (x, y) = (*x, *y);
            Const::int(match o {
                "+" => x.wrapping_add(y),
                "-" => x.wrapping_sub(y),
                "*" => x.wrapping_mul(y),
                "/" | "%" if y == 0 => return Some(Err(if o == "/" { "Cannot divide by 0" } else { "Cannot mod by 0" })),
                // .NET throws an exception, so compilation fails.
                "/" | "%" if x == i32::MIN && y == -1 => return Some(Err("Arithmetic operation resulted in an overflow.")),
                "/" => x / y,
                "%" => x % y,
                _ => return None,
            })
        }
        (Lit::Float(x), Lit::Float(y)) => Const::float(match o {
            "+" => x + y,
            "-" => x - y,
            "*" => x * y,
            "/" if y.abs() < f32::from_bits(1) => return Some(Err("Cannot divide by 0")),
            "/" => x / y,
            _ => return None,
        }),
        (Lit::Str(x), Lit::Str(y)) if o == "+" => Const { lit: Lit::Str(format!("{x}{y}")), text: format!("{x}{y}") },
        _ => return None,
    }))
}

/// `&&`, `||`. The right-hand side may be non-constant: then only `False && …` and `True || …` are folded.
pub(crate) fn logic(o: &str, a: &Const, b: Option<&Const>) -> Option<Const> {
    let x = a.truth();
    match (o, b) {
        ("&&", _) if !x => Some(Const::bool(false)),
        ("||", _) if x => Some(Const::bool(true)),
        (_, Some(b)) => Some(Const::bool(b.truth())),
        _ => None,
    }
}

pub(crate) fn not(a: &Const) -> Const {
    Const::bool(!a.truth())
}

/// Minus: numbers only.
pub(crate) fn neg(a: &Const) -> Option<Const> {
    match a.lit {
        Lit::Int(i) => Some(Const::int(i.wrapping_neg())),
        // .NET Framework does not print a minus on zero.
        Lit::Float(f) => Some(Const::float(if f == 0.0 { 0.0 } else { -f })),
        _ => None,
    }
}

/// Float to integer, like a cast in .NET on x64: out of range and NaN give the smallest integer.
fn trunc(f: f32) -> i32 {
    if f.is_nan() || f >= 2_147_483_648.0 || f < -2_147_483_648.0 { i32::MIN } else { f as i32 }
}

/// An integer from a string: surrounding spaces, a sign, decimal digits.
fn parse_int(s: &str) -> Option<i32> {
    let t = s.trim();
    let t = t.strip_prefix('+').filter(|r| !r.starts_with(['-', '+'])).unwrap_or(t);
    t.parse().ok()
}

/// A float from a string: also thousands separators and an exponent.
fn parse_float(s: &str) -> Option<f32> {
    let t = s.trim();
    let (int, rest) = t.find(['.', 'e', 'E']).map_or((t, ""), |i| t.split_at(i));
    let t = format!("{}{rest}", int.replace(',', ""));
    if t.chars().any(|c| c.is_ascii_alphabetic() && c != 'e' && c != 'E') {
        return None;
    }
    t.parse().ok()
}

/// A number as `float.ToString()` in .NET Framework: seven significant digits; an exponent if it is below −4 or at
/// least 7.
pub(crate) fn g7(f: f32) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if f == 0.0 {
        return "0".into();
    }
    let s = format!("{:.6e}", f);
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let e: i32 = e.parse().unwrap_or(0);
    let sign = if m.starts_with('-') { "-" } else { "" };
    let digits: String = m.trim_start_matches('-').chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    if (-4..7).contains(&e) {
        if e >= 0 {
            let e = e as usize;
            let int: String = digits.chars().chain(std::iter::repeat('0')).take(e + 1).collect();
            let frac = digits.get(e + 1..).unwrap_or("");
            if frac.is_empty() { format!("{sign}{int}") } else { format!("{sign}{int}.{frac}") }
        } else {
            format!("{sign}0.{}{digits}", "0".repeat((-e - 1) as usize))
        }
    } else {
        let (a, b) = digits.split_at(1);
        let dot = if b.is_empty() { String::new() } else { format!(".{b}") };
        format!("{sign}{a}{dot}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g7_like_dotnet() {
        assert_eq!(g7(0.1 + 0.2), "0.3");
        assert_eq!(g7(1.0), "1");
        assert_eq!(g7(-2.5), "-2.5");
        assert_eq!(g7(16_777_217.0), "1.677722E+07");
        assert_eq!(g7(1e8), "1E+08");
        assert_eq!(g7(0.000_012_5), "1.25E-05");
        assert_eq!(g7(0.000_125), "0.000125");
        assert_eq!(g7(1_234_567.0), "1234567");
        assert_eq!(g7(1.0 / 3.0), "0.3333333");
        assert_eq!(Const::float(1.0).text, "1.0");
        assert_eq!(Const::float(16_777_217.0).lit, Lit::Float(16_777_220.0));
    }

    #[test]
    fn casts_and_truth() {
        let s = |t: &str| Const { lit: Lit::Str(t.into()), text: t.into() };
        assert_eq!(cast(&s(" 12 "), &Type::Int), Some(Ok(Const::int(12))));
        assert!(matches!(cast(&s("x"), &Type::Int), Some(Err(_))));
        assert_eq!(cast(&s("1,000.5"), &Type::Float), Some(Ok(Const::float(1000.5))));
        assert_eq!(cast(&Const::int(5), &Type::Int), None);
        let t = Const { lit: Lit::Bool(true), text: "TRUE".into() };
        assert_eq!(cast(&t, &Type::Str).unwrap().unwrap().text, "TRUE");
        assert_eq!(cast(&t, &Type::Bool), None);
        assert_eq!(logic("&&", &Const::int(0), None), Some(Const::bool(false)));
        assert_eq!(logic("&&", &Const::int(1), None), None);
        assert_eq!(arithmetic("+", &s("a"), &s("b")).unwrap().unwrap().text, "ab");
        assert!(matches!(arithmetic("/", &Const::int(1), &Const::int(0)), Some(Err(_))));
    }
}
