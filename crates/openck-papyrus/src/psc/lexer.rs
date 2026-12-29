//! Tokens. The source is bytes: authors use different encodings, and outside strings and comments only ASCII matters.

use crate::psc::{Error, Kind, Span};
use openck_lang::pick;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Ident,
    Int,
    Float,
    Str,
    /// `{…}`
    Doc,
    /// An operator: up to two bytes.
    Op(&'static str),
    Newline,
    End,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

const OPS: [&str; 24] = [
    "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "%=", "(", ")", "[", "]", ",", ".", "=", "+", "-", "*", "/", "%", "!",
];

fn ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Split into tokens. Token errors do not stop parsing.
pub fn lex(s: &[u8], errors: &mut Vec<Error>) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = if s.starts_with(b"\xEF\xBB\xBF") { 3 } else { 0 };
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    'next: while i < s.len() {
        let from = i;
        let b = s[i];
        let mut push = |tok, to: usize| out.push(Token { tok, span: Span { from: from as u32, to: to as u32 } });
        match b {
            b' ' | b'\t' | 0x0C | 0xA0 => i += 1,
            b'\r' | b'\n' => {
                i += if b == b'\r' && at(i + 1) == b'\n' { 2 } else { 1 };
                push(Tok::Newline, i);
            }
            b';' if at(i + 1) == b'/' => {
                i += 2;
                while i < s.len() && !(s[i] == b'/' && at(i + 1) == b';') {
                    i += 1;
                }
                if i >= s.len() {
                    errors.push(Error::new(Kind::Syntax, Span { from: from as u32, to: s.len() as u32 }, pick("the comment is not closed",
                        "комментарий не закрыт")));
                }
                i = (i + 2).min(s.len());
            }
            b';' => {
                while i < s.len() && s[i] != b'\n' && s[i] != b'\r' {
                    i += 1;
                }
            }
            b'{' => {
                while i < s.len() && s[i] != b'}' {
                    i += 1;
                }
                if i >= s.len() {
                    errors.push(Error::new(Kind::Syntax, Span { from: from as u32, to: s.len() as u32 }, pick("the bracket { is not closed",
                        "скобка { не закрыта")));
                }
                i = (i + 1).min(s.len());
                push(Tok::Doc, i);
            }
            b'\\' => {
                // Line continuation: only spaces and a comment up to the newline.
                let mut k = i + 1;
                while at(k) == b' ' || at(k) == b'\t' {
                    k += 1;
                }
                if at(k) == b';' {
                    while k < s.len() && s[k] != b'\n' && s[k] != b'\r' {
                        k += 1;
                    }
                }
                if k < s.len() && s[k] != b'\r' && s[k] != b'\n' {
                    errors.push(Error::new(Kind::Syntax, Span { from: from as u32, to: from as u32 + 1 }, pick("the end of the line is expected after \\",
                        "после \\ ждали конец строки")));
                    i += 1;
                    continue;
                }
                i = (k + if at(k) == b'\r' && at(k + 1) == b'\n' { 2 } else { 1 }).min(s.len());
            }
            b'"' => {
                i += 1;
                while i < s.len() && s[i] != b'"' && s[i] != b'\n' && s[i] != b'\r' {
                    i += if s[i] == b'\\' && i + 1 < s.len() && s[i + 1] != b'\n' && s[i + 1] != b'\r' { 2 } else { 1 };
                }
                if at(i) != b'"' {
                    errors.push(Error::new(Kind::Syntax, Span { from: from as u32, to: i as u32 }, pick("the string is not closed",
                        "строка не закрыта")));
                } else {
                    i += 1;
                }
                let esc = s[from + 1..i.max(from + 1)].iter().enumerate().fold((false, None), |(bs, bad), (k, c)| match bs {
                    true if !b"\\\"nt".contains(c) => (false, bad.or(Some(k))),
                    true => (false, bad),
                    false => (*c == b'\\', bad),
                });
                if let Some(k) = esc.1 {
                    let k = (from + k) as u32;
                    errors.push(Error::new(Kind::Syntax, Span { from: k, to: k + 2 }, pick("in a string \\ can be followed only by \\, \", n and t",
                        "после \\ в строке бывают только \\, \", n и t")));
                }
                push(Tok::Str, i);
            }
            b'0' if at(i + 1) | 32 == b'x' && at(i + 2).is_ascii_hexdigit() => {
                i += 2;
                while at(i).is_ascii_hexdigit() {
                    i += 1;
                }
                push(Tok::Int, i);
            }
            // A minus right next to a digit is part of the number, even after a name: "5-1" is two numbers in a row, an
            // error in the
            // compiler too.
            b'0'..=b'9' | b'-' if b != b'-' || at(i + 1).is_ascii_digit() => {
                i += 1;
                while at(i).is_ascii_digit() {
                    i += 1;
                }
                let float = at(i) == b'.' && at(i + 1).is_ascii_digit();
                if float {
                    i += 1;
                    while at(i).is_ascii_digit() {
                        i += 1;
                    }
                }
                push(if float { Tok::Float } else { Tok::Int }, i);
            }
            _ if ident(b) => {
                while ident(at(i)) {
                    i += 1;
                }
                push(Tok::Ident, i);
            }
            _ => {
                for op in OPS.iter().chain(&["<", ">"]) {
                    if s[i..].starts_with(op.as_bytes()) {
                        i += op.len();
                        push(Tok::Op(op), i);
                        continue 'next;
                    }
                }
                i += 1;
                errors.push(Error::new(Kind::Syntax, Span { from: from as u32, to: i as u32 }, pick("unknown character",
                    "непонятный символ")));
            }
        }
    }
    let end = Span { from: s.len() as u32, to: s.len() as u32 };
    out.push(Token { tok: Tok::Newline, span: end });
    out.push(Token { tok: Tok::End, span: end });
    out
}
