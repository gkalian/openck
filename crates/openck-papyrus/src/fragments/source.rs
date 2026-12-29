//! Fragment script text: lossless parsing and writing, editing as the CK does.
//!
//! Layout (docs/formats/papyrus.md#фрагменты):
//!
//! ```text
//! ;BEGIN FRAGMENT CODE - Do not edit anything between this and the end comment
//! ;NEXT FRAGMENT INDEX 3
//! Scriptname QF_Foo_01000D62 Extends Quest Hidden
//!
//! ;BEGIN ALIAS PROPERTY Boss            ← QF only
//! ;ALIAS PROPERTY TYPE ReferenceAlias
//! ReferenceAlias Property Alias_Boss Auto
//! ;END ALIAS PROPERTY
//!
//! ;BEGIN FRAGMENT Fragment_2
//! Function Fragment_2()
//! ;BEGIN AUTOCAST TYPE FooScript        ← QF only
//! Quest __temp = self as Quest
//! FooScript kmyQuest = __temp as FooScript
//! ;END AUTOCAST
//! ;BEGIN CODE
//! kmyQuest.Go()
//! ;END CODE
//! EndFunction
//! ;END FRAGMENT
//!
//! ;END FRAGMENT CODE - Do not edit anything between this and the begin comment
//! <properties and other author code, as is>
//! ```

use crate::fragments::Kind;
use openck_lang::{pick, tr};

pub const BEGIN: &str = ";BEGIN FRAGMENT CODE - Do not edit anything between this and the end comment";
pub const END: &str = ";END FRAGMENT CODE - Do not edit anything between this and the begin comment";
const NEXT: &str = ";NEXT FRAGMENT INDEX ";

/// A parse error: the file is not a CK fragment script.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{}", tr!("line {line}: {reason}", "строка {line}: {reason}"))]
pub struct ParseError {
    pub line: usize,
    pub reason: &'static str,
}

/// A fragment script.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Source {
    /// `;NEXT FRAGMENT INDEX`: the number of the next fragment.
    pub next_index: u32,
    pub script: String,
    pub extends: String,
    /// Words after the base script: usually `Hidden`, sometimes `Hidden Conditional` or nothing.
    pub flags: Vec<String>,
    /// Contents of the CK region in order.
    pub items: Vec<Item>,
    /// Everything after the `;END FRAGMENT CODE …` line (with its line break): author code, properties.
    pub tail: String,
    /// `\r\n` (as the CK writes) or `\n`.
    pub newline: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Item {
    Blank,
    Alias(AliasProperty),
    Fragment(Fragment),
    /// A line that does not fit the CK layout (edited by hand): kept as is.
    Other(String),
}

/// A quest alias property in the CK region: `<type> Property Alias_<name> Auto`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AliasProperty {
    pub alias: String,
    pub type_name: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fragment {
    /// Function name: `Fragment_3`, sometimes `Fragment_3_WhiterunSetup`.
    pub name: String,
    /// Parameters in parentheses, as in the file: `ObjectReference akSpeakerRef`.
    pub params: String,
    /// Lines between `Function` and `;BEGIN CODE` outside the autocast (for TIF, `Actor akSpeaker = …`).
    pub prelude: Vec<String>,
    pub autocast: Option<Autocast>,
    /// Author code between `;BEGIN CODE` and `;END CODE`.
    pub code: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Autocast {
    pub type_name: String,
    pub lines: Vec<String>,
}

impl Autocast {
    /// A quest autocast as the CK writes it: `kmyQuest` is the quest itself cast to script `type_name`.
    pub fn quest(type_name: &str) -> Autocast {
        Autocast {
            type_name: type_name.into(),
            lines: vec![
                "Quest __temp = self as Quest".into(),
                format!("{type_name} kmyQuest = __temp as {type_name}"),
            ],
        }
    }
}

impl Fragment {
    /// The number from the name `Fragment_<number>[_…]`.
    pub fn index(&self) -> Option<u32> {
        let rest = self.name.strip_prefix("Fragment_")?;
        let digits: &str = rest.split('_').next()?;
        digits.parse().ok()
    }

    fn lines(&self, out: &mut Vec<String>) {
        out.push(format!(";BEGIN FRAGMENT {}", self.name));
        out.push(format!("Function {}({})", self.name, self.params));
        out.extend(self.prelude.iter().cloned());
        if let Some(a) = &self.autocast {
            out.push(format!(";BEGIN AUTOCAST TYPE {}", a.type_name));
            out.extend(a.lines.iter().cloned());
            out.push(";END AUTOCAST".into());
        }
        out.push(";BEGIN CODE".into());
        out.extend(self.code.iter().cloned());
        out.push(";END CODE".into());
        out.push("EndFunction".into());
        out.push(";END FRAGMENT".into());
    }
}

impl Source {
    /// An empty fragment script, as the CK creates it (before the first fragment).
    pub fn new(kind: Kind, script: &str) -> Source {
        Source {
            next_index: 0,
            script: script.into(),
            extends: kind.extends().into(),
            flags: vec!["Hidden".into()],
            items: vec![Item::Blank],
            tail: "\r\n".into(),
            newline: "\r\n".into(),
        }
    }

    /// Parse text. Read PSC bytes via [`Source::parse_bytes`]: Latin-1 there is lossless.
    pub fn parse(text: &str) -> Result<Source, ParseError> {
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let end_pos = text
            .find(END)
            .ok_or(ParseError { line: 0, reason: pick("no ;END FRAGMENT CODE", "нет ;END FRAGMENT CODE") })?;
        let head = &text[..end_pos];
        let after_end = &text[end_pos + END.len()..];
        let lines: Vec<&str> = head.split(newline).collect();
        // There is a line break before END, so the last element is empty.
        if lines.last() != Some(&"") {
            return Err(ParseError { line: lines.len(), reason: pick(";END FRAGMENT CODE is not at the start of the line",
                ";END FRAGMENT CODE не с начала строки") });
        }
        let lines = &lines[..lines.len() - 1];
        let err = |line, reason| ParseError { line, reason };
        if lines.first() != Some(&BEGIN) {
            return Err(err(1, pick("no ;BEGIN FRAGMENT CODE", "нет ;BEGIN FRAGMENT CODE")));
        }
        let next_index = lines
            .get(1)
            .and_then(|l| l.strip_prefix(NEXT))
            .and_then(|n| n.parse().ok())
            .ok_or(err(2, pick("no ;NEXT FRAGMENT INDEX", "нет ;NEXT FRAGMENT INDEX")))?;
        let words: Vec<&str> = lines
            .get(2)
            .ok_or(err(3, pick("no Scriptname", "нет Scriptname")))?
            .split(' ')
            .collect();
        if words.len() < 4 || words[0] != "Scriptname" || words[2] != "Extends" {
            return Err(err(3, pick("the Scriptname line is not like that of the CK", "строка Scriptname не как у CK")));
        }
        let mut items = Vec::new();
        let mut i = 3;
        while i < lines.len() {
            let l = lines[i];
            if l.is_empty() {
                items.push(Item::Blank);
                i += 1;
            } else if let Some((item, n)) = alias(&lines[i..]).or_else(|| fragment(&lines[i..])) {
                items.push(item);
                i += n;
            } else {
                items.push(Item::Other(l.into()));
                i += 1;
            }
        }
        Ok(Source {
            next_index,
            script: words[1].into(),
            extends: words[3].into(),
            flags: words[4..].iter().map(|s| s.to_string()).collect(),
            items,
            tail: after_end.into(),
            newline: newline.into(),
        })
    }

    /// Parse PSC bytes (Latin-1: each byte is one character, and back to the same bytes).
    pub fn parse_bytes(b: &[u8]) -> Result<Source, ParseError> {
        Source::parse(&b.iter().map(|&c| c as char).collect::<String>())
    }

    /// File text.
    pub fn render(&self) -> String {
        let mut l: Vec<String> = vec![
            BEGIN.into(),
            format!("{NEXT}{}", self.next_index),
            std::iter::once(format!("Scriptname {} Extends {}", self.script, self.extends))
                .chain(self.flags.iter().cloned())
                .collect::<Vec<_>>()
                .join(" "),
        ];
        for it in &self.items {
            match it {
                Item::Blank => l.push(String::new()),
                Item::Other(s) => l.push(s.clone()),
                Item::Alias(a) => {
                    l.push(format!(";BEGIN ALIAS PROPERTY {}", a.alias));
                    l.push(format!(";ALIAS PROPERTY TYPE {}", a.type_name));
                    l.push(format!("{} Property Alias_{} Auto", a.type_name, a.alias));
                    l.push(";END ALIAS PROPERTY".into());
                }
                Item::Fragment(f) => f.lines(&mut l),
            }
        }
        l.push(END.into());
        let mut s = l.join(&self.newline);
        s.push_str(&self.tail);
        s
    }

    /// File bytes (the inverse of [`Source::parse_bytes`]; characters outside Latin-1 become `?`).
    pub fn to_bytes(&self) -> Vec<u8> {
        self.render()
            .chars()
            .map(|c| u8::try_from(c as u32).unwrap_or(b'?'))
            .collect()
    }

    pub fn fragments(&self) -> impl Iterator<Item = &Fragment> {
        self.items.iter().filter_map(|i| match i {
            Item::Fragment(f) => Some(f),
            _ => None,
        })
    }

    pub fn fragment(&self, name: &str) -> Option<&Fragment> {
        self.fragments().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    pub fn fragment_mut(&mut self, name: &str) -> Option<&mut Fragment> {
        self.items.iter_mut().find_map(|i| match i {
            Item::Fragment(f) if f.name.eq_ignore_ascii_case(name) => Some(f),
            _ => None,
        })
    }

    pub fn aliases(&self) -> impl Iterator<Item = &AliasProperty> {
        self.items.iter().filter_map(|i| match i {
            Item::Alias(a) => Some(a),
            _ => None,
        })
    }

    /// Lines that did not fit the CK layout.
    pub fn other_lines(&self) -> usize {
        self.items.iter().filter(|i| matches!(i, Item::Other(_))).count()
    }

    /// Add a fragment with code `code` as the CK does: name `Fragment_<NEXT FRAGMENT INDEX>`, counter +1,
    /// parameters and preamble by record type; the new fragment goes before the other fragments ⚠
    /// (the CK order is not figured out). In 161 files of the set the counter lags behind the fragment numbers;
    /// then the number after the largest is used, so as not to take a used name. Returns the function name.
    pub fn add_fragment(&mut self, kind: Kind, code: &[&str], autocast: Option<Autocast>) -> String {
        let free = self
            .fragments()
            .filter_map(Fragment::index)
            .max()
            .map_or(0, |m| m + 1);
        let n = self.next_index.max(free);
        let name = format!("Fragment_{n}");
        self.next_index = n + 1;
        let f = Fragment {
            name: name.clone(),
            params: kind.params().into(),
            prelude: kind.prelude().iter().map(|s| s.to_string()).collect(),
            autocast,
            code: code.iter().map(|s| s.to_string()).collect(),
        };
        let at = self
            .items
            .iter()
            .position(|i| matches!(i, Item::Fragment(_)))
            .unwrap_or(self.items.len());
        self.items
            .splice(at..at, [Item::Fragment(f), Item::Blank]);
        name
    }

    /// Remove a fragment together with the empty line after it. The CK does not decrease the counter.
    pub fn remove_fragment(&mut self, name: &str) -> Option<Fragment> {
        let at = self.items.iter().position(
            |i| matches!(i, Item::Fragment(f) if f.name.eq_ignore_ascii_case(name)),
        )?;
        let Item::Fragment(f) = self.items.remove(at) else { unreachable!() };
        if self.items.get(at) == Some(&Item::Blank) {
            self.items.remove(at);
        }
        Some(f)
    }

    /// Alias properties (QF): replace the set as the CK does, as blocks before the fragments, each followed by an empty
    /// line.
    pub fn set_aliases(&mut self, aliases: &[AliasProperty]) {
        let mut keep = Vec::new();
        let mut it = std::mem::take(&mut self.items).into_iter().peekable();
        while let Some(i) = it.next() {
            if matches!(i, Item::Alias(_)) {
                if it.peek() == Some(&Item::Blank) {
                    it.next();
                }
                continue;
            }
            keep.push(i);
        }
        let at = keep
            .iter()
            .position(|i| !matches!(i, Item::Blank))
            .unwrap_or(keep.len());
        let new = aliases
            .iter()
            .flat_map(|a| [Item::Alias(a.clone()), Item::Blank]);
        keep.splice(at..at, new);
        self.items = keep;
    }
}

fn alias(l: &[&str]) -> Option<(Item, usize)> {
    let name = l.first()?.strip_prefix(";BEGIN ALIAS PROPERTY ")?;
    let ty = l.get(1)?.strip_prefix(";ALIAS PROPERTY TYPE ")?;
    if *l.get(2)? != format!("{ty} Property Alias_{name} Auto") || *l.get(3)? != ";END ALIAS PROPERTY" {
        return None;
    }
    Some((
        Item::Alias(AliasProperty {
            alias: name.into(),
            type_name: ty.into(),
        }),
        4,
    ))
}

fn fragment(l: &[&str]) -> Option<(Item, usize)> {
    let name = l.first()?.strip_prefix(";BEGIN FRAGMENT ")?;
    let params = l
        .get(1)?
        .strip_prefix(&format!("Function {name}("))?
        .strip_suffix(')')?;
    let mut i = 2;
    let mut prelude = Vec::new();
    let mut autocast = None;
    loop {
        let s = *l.get(i)?;
        if s == ";BEGIN CODE" {
            i += 1;
            break;
        }
        if let Some(t) = s.strip_prefix(";BEGIN AUTOCAST TYPE ") {
            if autocast.is_some() {
                return None;
            }
            let mut lines = Vec::new();
            i += 1;
            while *l.get(i)? != ";END AUTOCAST" {
                lines.push(l[i].to_string());
                i += 1;
            }
            autocast = Some(Autocast {
                type_name: t.into(),
                lines,
            });
        } else if s.starts_with(";BEGIN ") || s.starts_with(";END ") || s == "EndFunction" {
            return None;
        } else {
            prelude.push(s.to_string());
        }
        i += 1;
    }
    let mut code = Vec::new();
    while *l.get(i)? != ";END CODE" {
        code.push(l[i].to_string());
        i += 1;
    }
    if *l.get(i + 1)? != "EndFunction" || *l.get(i + 2)? != ";END FRAGMENT" {
        return None;
    }
    Some((
        Item::Fragment(Fragment {
            name: name.into(),
            params: params.into(),
            prelude,
            autocast,
            code,
        }),
        i + 3,
    ))
}
