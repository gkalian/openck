//! A lexer for the subset of Delphi/Object Pascal the xEdit definitions are written in.

use std::fmt;
use std::rc::Rc;

/// A place in the source: file name and line (1-based).
#[derive(Clone, Debug)]
pub struct Pos {
    pub file: Rc<str>,
    pub line: u32,
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    /// An identifier or keyword (Pascal is case-insensitive: compare via `is`).
    Ident(String),
    Int(i64),
    Float(f64),
    /// A string literal: `'..'`, `''` inside, `#13` codes and their concatenations.
    Str(String),
    /// A symbol: `:=`, `..`, `<=`, `>=`, `<>`, `(`, `)`, `[`, `]`, `,`, `;`, `:`, `.`, `+`, `-`, `*`, `/`,
    /// `=`, `<`, `>`, `@`, `^`.
    Sym(&'static str),
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub pos: Pos,
}

impl Token {
    /// Is this the identifier/keyword `kw` (case-insensitive)?
    pub fn is(&self, kw: &str) -> bool {
        matches!(&self.tok, Tok::Ident(s) if s.eq_ignore_ascii_case(kw))
    }

    pub fn is_sym(&self, s: &str) -> bool {
        matches!(&self.tok, Tok::Sym(x) if *x == s)
    }
}

const SYMS: &[&str] = &[
    ":=", "..", "<=", ">=", "<>", "(", ")", "[", "]", ",", ";", ":", ".", "+", "-", "*", "/", "=",
    "<", ">", "@", "^",
];

pub fn lex(file: &str, src: &str) -> Result<Vec<Token>, String> {
    let file: Rc<str> = Rc::from(file);
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line = 1u32;
    let err = |line: u32, m: &str| format!("{file}:{line}: {m}");
    while i < b.len() {
        let c = b[i];
        let pos = Pos {
            file: file.clone(),
            line,
        };
        match c {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b' ' | b'\t' | b'\r' => i += 1,
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'{' => {
                // A comment or a `{$...}` directive: the same thing for us.
                while i < b.len() && b[i] != b'}' {
                    line += (b[i] == b'\n') as u32;
                    i += 1;
                }
                if i == b.len() {
                    return Err(err(line, "незакрытый комментарий {"));
                }
                i += 1;
            }
            b'(' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b')') {
                    line += (b[i] == b'\n') as u32;
                    i += 1;
                }
                if i + 1 >= b.len() {
                    return Err(err(line, "незакрытый комментарий (*"));
                }
                i += 2;
            }
            b'\'' | b'#' => {
                let mut s = String::new();
                loop {
                    match b.get(i) {
                        Some(b'\'') => {
                            i += 1;
                            loop {
                                match b.get(i) {
                                    None | Some(b'\n') => {
                                        return Err(err(line, "незакрытая строка"));
                                    }
                                    Some(b'\'') if b.get(i + 1) == Some(&b'\'') => {
                                        s.push('\'');
                                        i += 2;
                                    }
                                    Some(b'\'') => {
                                        i += 1;
                                        break;
                                    }
                                    Some(_) => {
                                        // Sources are UTF-8: copy the whole character.
                                        let ch = src[i..].chars().next().unwrap();
                                        s.push(ch);
                                        i += ch.len_utf8();
                                    }
                                }
                            }
                        }
                        Some(b'#') => {
                            i += 1;
                            let (v, n) =
                                number(&b[i..]).ok_or_else(|| err(line, "плохой код #"))?;
                            let Num::Int(v) = v else {
                                return Err(err(line, "дробный код #"));
                            };
                            let ch = char::from_u32(v as u32)
                                .ok_or_else(|| err(line, "плохой код #"))?;
                            s.push(ch);
                            i += n;
                        }
                        _ => break,
                    }
                }
                out.push(Token {
                    tok: Tok::Str(s),
                    pos,
                });
            }
            b'0'..=b'9' | b'$' => {
                let (v, n) = number(&b[i..]).ok_or_else(|| err(line, "плохое число"))?;
                i += n;
                out.push(Token {
                    tok: match v {
                        Num::Int(v) => Tok::Int(v),
                        Num::Float(v) => Tok::Float(v),
                    },
                    pos,
                });
            }
            c if c == b'_' || c.is_ascii_alphabetic() || c == b'&' => {
                // `&` escapes a keyword in Delphi (`&Type`). We keep `&` in the name
                // so it does not match a keyword; `&` is dropped when looking up names.
                let st = i;
                i += 1;
                while i < b.len() && (b[i] == b'_' || b[i].is_ascii_alphanumeric()) {
                    i += 1;
                }
                out.push(Token {
                    tok: Tok::Ident(src[st..i].to_string()),
                    pos,
                });
            }
            _ => {
                let Some(s) = SYMS.iter().find(|s| b[i..].starts_with(s.as_bytes())) else {
                    return Err(err(line, &format!("неизвестный символ {:?}", c as char)));
                };
                i += s.len();
                out.push(Token {
                    tok: Tok::Sym(s),
                    pos,
                });
            }
        }
    }
    Ok(out)
}

enum Num {
    Int(i64),
    Float(f64),
}

/// A number at the start of `b`: decimal, `$hex`, a float with an exponent. Returns the value and the length.
fn number(b: &[u8]) -> Option<(Num, usize)> {
    if b.first() == Some(&b'$') {
        let n = b[1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        let s = std::str::from_utf8(&b[1..1 + n]).ok()?;
        return Some((Num::Int(u64::from_str_radix(s, 16).ok()? as i64), 1 + n));
    }
    let mut n = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if n == 0 {
        return None;
    }
    let mut float = false;
    // `1..5` is a range, not a fraction.
    if b.get(n) == Some(&b'.') && b.get(n + 1).is_some_and(|c| c.is_ascii_digit()) {
        float = true;
        n += 1;
        n += b[n..].iter().take_while(|c| c.is_ascii_digit()).count();
    }
    if matches!(b.get(n), Some(b'e' | b'E')) {
        let mut m = n + 1;
        if matches!(b.get(m), Some(b'+' | b'-')) {
            m += 1;
        }
        let d = b[m..].iter().take_while(|c| c.is_ascii_digit()).count();
        if d > 0 {
            float = true;
            n = m + d;
        }
    }
    let s = std::str::from_utf8(&b[..n]).ok()?;
    Some(if float {
        (Num::Float(s.parse().ok()?), n)
    } else {
        (Num::Int(s.parse().ok()?), n)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        lex("t", s).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn literals() {
        assert_eq!(
            toks("'a''b'#13'c' $1F 1.5 2..3 x := { c } (* d *) // e\n y"),
            vec![
                Tok::Str("a'b\rc".into()),
                Tok::Int(31),
                Tok::Float(1.5),
                Tok::Int(2),
                Tok::Sym(".."),
                Tok::Int(3),
                Tok::Ident("x".into()),
                Tok::Sym(":="),
                Tok::Ident("y".into()),
            ]
        );
    }
}
