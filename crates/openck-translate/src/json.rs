//! Our own format: lossless JSON.
//!
//! ```json
//! { "plugin": "A.esp", "source_language": "english", "dest_language": "russian", "strings": [
//!   { "form": "0501A2B3", "record": "WEAP", "field": "FULL", "index": 0, "edid": "…", "source": "…", "dest": "…" } ] }
//! ```
//! `index`, `edid` and `id` (the string ID of a localized plugin) are written only if present.

use openck_esp::{FormId, Sig};
use openck_lang::{pick, tr};
use serde_json::{Map, Value, json};

use crate::{Error, Place, Result, Unit};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    pub plugin: String,
    pub source_language: String,
    pub dest_language: String,
    pub strings: Vec<Unit>,
}

pub fn write(f: &File) -> Result<String> {
    let strings: Vec<Value> = f
        .strings
        .iter()
        .map(|u| {
            let mut m = Map::new();
            m.insert("form".into(), format!("{:08X}", u.place.form.0).into());
            m.insert("record".into(), u.place.sig.to_string().into());
            m.insert("field".into(), u.place.field.to_string().into());
            if u.place.index != 0 {
                m.insert("index".into(), u.place.index.into());
            }
            if !u.edid.is_empty() {
                m.insert("edid".into(), u.edid.clone().into());
            }
            if let Some(id) = u.id {
                m.insert("id".into(), id.into());
            }
            m.insert("source".into(), u.source.clone().into());
            m.insert("dest".into(), u.dest.clone().into());
            m.into()
        })
        .collect();
    let v = json!({
        "plugin": f.plugin,
        "source_language": f.source_language,
        "dest_language": f.dest_language,
        "strings": strings,
    });
    Ok(serde_json::to_string_pretty(&v)?)
}

pub fn read(s: &str) -> Result<File> {
    let v: Value = serde_json::from_str(s.trim_start_matches('\u{FEFF}'))?;
    let strings = v["strings"].as_array().ok_or_else(|| bad(pick("no array 'strings'", "нет массива strings").into()))?;
    Ok(File {
        plugin: text(&v, "plugin")?,
        source_language: text(&v, "source_language")?,
        dest_language: text(&v, "dest_language")?,
        strings: strings
            .iter()
            .enumerate()
            .map(|(i, x)| unit(x).map_err(|e| bad(tr!("string {}: {e}", "строка {}: {e}", i + 1))))
            .collect::<Result<_>>()?,
    })
}

fn bad(message: String) -> Error {
    Error::Format(message)
}

/// A string field; if missing, an empty string; another type is an error.
fn text(v: &Value, key: &str) -> Result<String> {
    match &v[key] {
        Value::Null => Ok(String::new()),
        Value::String(s) => Ok(s.clone()),
        _ => Err(bad(tr!("'{key}' is not a string", "«{key}» — не строка"))),
    }
}

fn number<T: TryFrom<u64>>(v: &Value, key: &str) -> Result<Option<T>> {
    match &v[key] {
        Value::Null => Ok(None),
        x => match x.as_u64().and_then(|n| T::try_from(n).ok()) {
            Some(n) => Ok(Some(n)),
            None => Err(bad(tr!("'{key}' is not a suitable number", "«{key}» — не подходящее число"))),
        },
    }
}

fn unit(v: &Value) -> Result<Unit> {
    let sig = |key: &str| -> Result<Sig> {
        let s = text(v, key)?;
        <[u8; 4]>::try_from(s.as_bytes())
            .map(Sig)
            .map_err(|_| bad(tr!("'{key}' is not 4 characters: '{s}'", "«{key}» — не 4 символа: «{s}»")))
    };
    let form = text(v, "form")?;
    let source = text(v, "source")?;
    if source.is_empty() {
        return Err(bad(pick("no source text", "нет исходного текста").into()));
    }
    Ok(Unit {
        place: Place {
            form: FormId(u32::from_str_radix(&form, 16).map_err(|_| bad(tr!("FormID '{form}' is not a number",
                "FormID «{form}» — не число")))?),
            sig: sig("record")?,
            field: sig("field")?,
            index: number(v, "index")?.unwrap_or(0),
        },
        edid: text(v, "edid")?,
        source,
        dest: text(v, "dest")?,
        id: number(v, "id")?,
    })
}
