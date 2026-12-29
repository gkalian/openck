//! xTranslator XML (`SSTXMLRessources`): to hand strings to translators and take their translation back.
//!
//! ⚠ The layout was written from memory: there is no sample from xTranslator itself. The
//! file
//! has no FormID; a string is identified by editor ID (or `[FormID]` if there is none), the `REC` field and the index;
//! when reading, the place is looked up among the plugin's strings.

use std::collections::HashMap;

use openck_data::{StringsKind, table_for};
use openck_lang::pick;

use crate::{Error, Place, Result, Unit};

fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            // An XML reader would turn CRLF into LF.
            '\r' => o.push_str("&#13;"),
            c => o.push(c),
        }
    }
    o
}

fn unescape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(';').filter(|e| *e <= 10);
        let ch = end.and_then(|e| match &tail[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => {
                let n = n.strip_prefix('#')?;
                let v = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16),
                    None => n.parse(),
                };
                char::from_u32(v.ok()?)
            }
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                o.push(c);
                rest = &tail[e + 1..];
            }
            _ => {
                o.push('&');
                rest = &tail[1..];
            }
        }
    }
    o.push_str(rest);
    o
}

fn name(u: &Unit) -> String {
    match u.edid.is_empty() {
        true => format!("[{:08X}]", u.place.form.0),
        false => u.edid.clone(),
    }
}

/// Write. An untranslated string gets a translation equal to the source: this is how xTranslator shows it.
pub fn write(plugin: &str, source: &str, dest: &str, units: &[Unit]) -> String {
    let mut max: HashMap<_, u16> = HashMap::new();
    for u in units {
        let e = max.entry((u.place.form, u.place.field)).or_default();
        *e = (*e).max(u.place.index);
    }
    let mut o = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<SSTXMLRessources>\n");
    o += &format!(
        "  <Params>\n    <Addon>{}</Addon>\n    <Source>{}</Source>\n    <Dest>{}</Dest>\n    <Version>2</Version>\n  </Params>\n  <Content>\n",
        escape(plugin),
        escape(source),
        escape(dest)
    );
    for u in units {
        let list = match table_for(u.place.sig.0, u.place.field.0) {
            StringsKind::Strings => 0,
            StringsKind::DlStrings => 1,
            StringsKind::IlStrings => 2,
        };
        let m = max[&(u.place.form, u.place.field)];
        let id = match m {
            0 => String::new(),
            m => format!(" id=\"{}\" idMax=\"{}\"", u.place.index, m),
        };
        let text = if u.dest.is_empty() { &u.source } else { &u.dest };
        o += &format!(
            "    <String List=\"{list}\">\n      <EDID>{}</EDID>\n      <REC{id}>{}:{}</REC>\n      <Source>{}</Source>\n      <Dest>{}</Dest>\n    </String>\n",
            escape(&name(u)),
            u.place.sig,
            u.place.field,
            escape(&u.source),
            escape(text)
        );
    }
    o + "  </Content>\n</SSTXMLRessources>\n"
}

/// A file string for which no place was found in the plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unknown {
    pub edid: String,
    pub rec: String,
    pub source: String,
}

fn tag<'a>(s: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let mut from = 0;
    loop {
        let i = from + s[from..].find(&format!("<{name}"))?;
        let after = i + 1 + name.len();
        if s[after..].starts_with(['>', ' ', '/']) {
            let end = i + s[i..].find('>')?;
            if s[..end].ends_with('/') {
                return Some((&s[after..end - 1], ""));
            }
            let close = end + s[end..].find(&format!("</{name}>"))?;
            return Some((&s[after..end], &s[end + 1..close]));
        }
        from = after;
    }
}

/// Read a translation and distribute it over the plugin's strings `units` (from [`crate::extract`]). A translation
/// equal
/// to the source counts as absent. First a place with the same source text is looked for; otherwise the string goes to
/// `Unknown`.
pub fn read(xml: &str, units: &mut [Unit]) -> Result<Vec<Unknown>> {
    let content = tag(xml, "Content").ok_or(Error::Xml(pick("no Content element", "нет элемента Content")))?.1;
    let mut at: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, u) in units.iter().enumerate() {
        let rec = format!("{}:{}", u.place.sig, u.place.field);
        at.entry((name(u), rec)).or_default().push(i);
    }
    let mut unknown = Vec::new();
    let mut rest = content;
    while let Some(i) = rest.find("<String") {
        let end = rest[i..].find("</String>").ok_or(Error::Xml(pick("a String is not closed", "String не закрыт")))?;
        let item = &rest[i..i + end];
        rest = &rest[i + end + 9..];
        let text = |n: &str| tag(item, n).map(|t| unescape(t.1)).unwrap_or_default();
        let (edid, source, dest) = (text("EDID"), text("Source"), text("Dest"));
        let (attrs, rec) = tag(item, "REC").ok_or(Error::Xml(pick("no REC element", "нет элемента REC")))?;
        let index: u16 = attrs
            .find(" id=\"")
            .and_then(|i| attrs[i + 5..].split('"').next()?.parse().ok())
            .unwrap_or(0);
        let list = at.get(&(edid.clone(), rec.to_string())).map_or(&[][..], Vec::as_slice);
        let same = |i: &&usize| units[**i].source.replace("\r\n", "\n") == source.replace("\r\n", "\n");
        let found = list
            .iter()
            .filter(same)
            .find(|i| units[**i].place.index == index)
            .or_else(|| list.iter().find(same));
        match found {
            Some(&i) => {
                if dest != source {
                    units[i].dest = restore_crlf(&units[i].source, dest);
                }
            }
            None => unknown.push(Unknown {
                edid,
                rec: rec.to_string(),
                source,
            }),
        }
    }
    Ok(unknown)
}

/// Books keep CRLF: if a program lost it, restore it.
fn restore_crlf(source: &str, dest: String) -> String {
    match source.contains("\r\n") && !dest.contains('\r') {
        true => dest.replace('\n', "\r\n"),
        false => dest,
    }
}

/// A string's place for messages: `WEAP:FULL 0501A2B3`.
pub fn describe(p: &Place) -> String {
    format!("{}:{} {:08X}", p.sig, p.field, p.form.0)
}
