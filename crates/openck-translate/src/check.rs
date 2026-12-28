//! Translation checks.

use std::collections::BTreeMap;

use crate::{Codepage, Unit};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Untranslated,
    /// The translation is the same as the source text (proper names look like this: not an error, but a reason to take
    /// a look).
    Same,
    /// Tags (`<font…>`, `<Alias=…>`, `[pagebreak]`, `%d`) differ: what is missing and what is extra.
    Tags { lost: Vec<String>, extra: Vec<String> },
    /// Leading/trailing spaces differ from the source.
    EdgeSpaces,
    /// Line breaks: CRLF in the source, lone LF in the translation.
    LineBreaks,
    /// Characters missing from the plugin's encoding.
    Encoding,
    /// A null character would cut the string short.
    Zero,
}

/// String tags: the game substitutes values by them, they must not be translated.
fn tags(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let close = match b[i] {
            b'<' => Some('>'),
            b'[' => Some(']'),
            _ => None,
        };
        if let Some(c) = close {
            let body = &s[i + 1..];
            if let Some(e) = body.find(c)
                && (c == '>' || body[..e].eq_ignore_ascii_case("pagebreak"))
                && !body[..e].contains('<')
            {
                out.push(s[i..i + e + 2].to_lowercase());
                i += e + 2;
                continue;
            }
        } else if b[i] == b'%' {
            // `%%`, `%d`, `%.0f`, `%s`; "50% chance" is not a specifier.
            let n = b[i + 1..].iter().take_while(|c| c.is_ascii_digit() || **c == b'.').count();
            if let Some(c @ (b'd' | b'i' | b'u' | b'f' | b's' | b'%')) = b.get(i + 1 + n) {
                let word = b.get(i + 2 + n).is_some_and(u8::is_ascii_alphabetic);
                if *c == b'%' || !word {
                    out.push(s[i..i + 2 + n].to_string());
                    i += 2 + n;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// Check a string's translation. `cp` is the encoding the translation will be written in.
pub fn check(u: &Unit, cp: Codepage) -> Vec<Problem> {
    if u.dest.is_empty() {
        return vec![Problem::Untranslated];
    }
    let mut out = Vec::new();
    if u.dest == u.source {
        out.push(Problem::Same);
    }
    let mut count: BTreeMap<String, i32> = BTreeMap::new();
    tags(&u.source).into_iter().for_each(|t| *count.entry(t).or_default() += 1);
    tags(&u.dest).into_iter().for_each(|t| *count.entry(t).or_default() -= 1);
    let pick = |sign: i32| -> Vec<String> {
        count
            .iter()
            .filter(|(_, n)| **n * sign > 0)
            .map(|(t, _)| t.clone())
            .collect()
    };
    let (lost, extra) = (pick(1), pick(-1));
    if !lost.is_empty() || !extra.is_empty() {
        out.push(Problem::Tags { lost, extra });
    }
    let edge = |s: &str| (s.len() - s.trim_start().len(), s.len() - s.trim_end().len());
    if edge(&u.source) != edge(&u.dest) {
        out.push(Problem::EdgeSpaces);
    }
    let bare = |s: &str| s.replace("\r\n", "").contains('\n');
    if u.source.contains("\r\n") && !bare(&u.source) && bare(&u.dest) {
        out.push(Problem::LineBreaks);
    }
    if cp.encode(&u.dest).2 {
        out.push(Problem::Encoding);
    }
    if u.dest.contains('\0') {
        out.push(Problem::Zero);
    }
    out
}
