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

/// What a piece of a source is, for an editor to colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Keyword,
    Number,
    Str,
    /// `{…}`
    Doc,
    Comment,
}

/// The coloured pieces of a source, in order; what is between them has no colour.
pub fn paint(s: &[u8]) -> Vec<(Span, Paint)> {
    let mut out = Vec::new();
    let mut from = 0;
    for t in lex(s, &mut Vec::new()) {
        // Between tokens there are only spaces, comments and the ends of continued lines.
        comments(s, from, t.span.from as usize, &mut out);
        from = t.span.to as usize;
        let kind = match t.tok {
            Tok::Ident if keyword(&s[t.span.from as usize..from]) => Paint::Keyword,
            Tok::Int | Tok::Float => Paint::Number,
            Tok::Str => Paint::Str,
            Tok::Doc => Paint::Doc,
            _ => continue,
        };
        out.push((t.span, kind));
    }
    out
}

fn keyword(word: &[u8]) -> bool {
    crate::psc::parser::KEYWORDS.iter().any(|k| word.eq_ignore_ascii_case(k.as_bytes()))
}

fn comments(s: &[u8], mut i: usize, to: usize, out: &mut Vec<(Span, Paint)>) {
    while i < to {
        if s[i] != b';' {
            i += 1;
            continue;
        }
        let from = i;
        if s.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < to && !(s[i] == b'/' && s.get(i + 1) == Some(&b';')) {
                i += 1;
            }
            i = (i + 2).min(to);
        } else {
            while i < to && s[i] != b'\n' && s[i] != b'\r' {
                i += 1;
            }
        }
        out.push((Span { from: from as u32, to: i as u32 }, Paint::Comment));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_to_colour() {
        let s = b"ScriptName A ; one\n{doc ; no}\nint x = -5 ;/ two\n ; 7 /; + 1.5 \\ ; three\n + \"; no\" ;/ open";
        let got: Vec<(&str, Paint)> = paint(s).into_iter().map(|(p, k)| (std::str::from_utf8(&s[p.from as usize..p.to as usize]).unwrap(), k)).collect();
        use Paint::*;
        assert_eq!(
            got,
            [("ScriptName", Keyword), ("; one", Comment), ("{doc ; no}", Doc), ("int", Keyword), ("-5", Number), (";/ two\n ; 7 /;", Comment),
             ("1.5", Number), ("; three", Comment), ("\"; no\"", Str), (";/ open", Comment)]
        );
    }
}
