//! String encoding of a non-localized plugin: the file does not record it, so it is guessed from all
//! strings (chardetng, as MFRCS does) and the choice is written into the document.

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use openck_esp::{Plugin, RecordFlags};
use openck_model::{FormLookup, Item, Options, Value, decode_opts};

fn walk(v: &Value, f: &mut impl FnMut(&[u8])) {
    match v {
        Value::Str(b) => f(b),
        Value::Struct(xs) | Value::Array(xs) => xs.iter().for_each(|x| walk(x, f)),
        Value::Union(_, x) => walk(x, f),
        _ => {}
    }
}

/// ASCII only means cp1252 (Bethesda's encoding); all non-ASCII strings valid UTF-8 means UTF-8;
/// otherwise chardetng's guess.
pub(crate) fn detect(plugin: &Plugin, lookup: Option<FormLookup>) -> &'static Encoding {
    let opts = Options {
        localized: plugin.flags().has(RecordFlags::LOCALIZED),
        lookup,
    };
    let mut det = chardetng::EncodingDetector::new();
    let (mut any, mut utf8) = (false, true);
    let mut feed = |b: &[u8]| {
        if b.is_ascii() {
            return;
        }
        any = true;
        utf8 &= std::str::from_utf8(b).is_ok();
        det.feed(b, false);
        det.feed(b" ", false);
    };
    for rec in std::iter::once(&plugin.header).chain(plugin.records()) {
        let Ok(Some(v)) = decode_opts(rec, &opts) else {
            continue;
        };
        for it in &v.items {
            if let Item::Sub { value, .. } = it {
                walk(value, &mut feed);
            }
        }
    }
    match (any, utf8) {
        (false, _) => WINDOWS_1252,
        (true, true) => UTF_8,
        (true, false) => {
            det.feed(b"", true);
            det.guess(None, false)
        }
    }
}
