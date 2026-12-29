//! Schema value ↔ JSON: integers with enumeration and flag names, FormIDs as "master:number", strings in the
//! plugin's encoding, f32 as exact text. Anything that cannot be shown losslessly is written as a service
//! object with a `$` key (schema names never start with `$`).

use std::collections::HashMap;

use encoding_rs::Encoding;
use openck_lang::tr;
use openck_model::defs::{EnumDef, FlagsDef, IntDef, IntFormat, IntType, ValueDef};
use openck_model::{Context, Value};
use serde_json::{Map, Number, Value as Json};

/// lstring text by ID, for reading: (record type, subrecord, ID) → text.
pub type LStrings<'a> = &'a dyn Fn([u8; 4], [u8; 4], u32) -> Option<String>;

/// Where the value lies (for the string table and messages).
#[derive(Clone, Copy)]
pub(crate) struct Here {
    pub rec: [u8; 4],
    pub sub: [u8; 4],
}

/// Everything needed to convert a plugin's values.
pub(crate) struct Codec<'a> {
    masters: Vec<String>,
    own: String,
    /// File name (lowercase) → index; `None` means the name occurs twice, and then the FormID is written as a number.
    by_name: HashMap<String, Option<u8>>,
    pub encoding: &'static Encoding,
    pub localized: bool,
    pub lstrings: Option<LStrings<'a>>,
    /// Format version of the document being read.
    pub format: u32,
}

pub(crate) type Res<T> = std::result::Result<T, String>;

impl<'a> Codec<'a> {
    pub fn new(
        masters: Vec<String>,
        own: &str,
        encoding: &'static Encoding,
        localized: bool,
    ) -> Self {
        let mut by_name: HashMap<String, Option<u8>> = HashMap::new();
        for (i, n) in masters
            .iter()
            .chain(std::iter::once(&own.to_string()))
            .enumerate()
        {
            by_name
                .entry(n.to_lowercase())
                .and_modify(|v| *v = None)
                .or_insert(u8::try_from(i).ok());
        }
        Codec {
            masters,
            own: own.to_string(),
            by_name,
            encoding,
            localized,
            lstrings: None,
            format: crate::FORMAT,
        }
    }

    /// The plugin's own name.
    pub fn own(&self) -> &str {
        &self.own
    }

    pub fn context(&self, form_version: u16) -> Context {
        Context {
            localized: self.localized,
            form_version,
        }
    }

    // ---------- FormID ----------

    /// 0 → `null`; a master or the file itself → `"Name.esm:01ABCD"`; otherwise `"0x0A01ABCD"`.
    pub fn form_to_json(&self, id: u32) -> Json {
        if id == 0 {
            return Json::Null;
        }
        let i = (id >> 24) as usize;
        let name = match i.cmp(&self.masters.len()) {
            std::cmp::Ordering::Less => Some(&self.masters[i]),
            std::cmp::Ordering::Equal => Some(&self.own),
            std::cmp::Ordering::Greater => None,
        };
        match name {
            Some(n) if self.by_name.get(&n.to_lowercase()) == Some(&Some(i as u8)) => {
                Json::String(format!("{n}:{:06X}", id & 0x00FF_FFFF))
            }
            _ => Json::String(format!("0x{id:08X}")),
        }
    }

    pub fn form_from_json(&self, j: &Json) -> Res<u32> {
        match j {
            Json::Null => Ok(0),
            Json::Number(n) => n
                .as_u64()
                .and_then(|x| u32::try_from(x).ok())
                .ok_or_else(|| tr!("FormID {n} does not fit in u32", "FormID {n} не помещается в u32")),
            Json::String(s) => {
                if let Some(h) = s.strip_prefix("0x") {
                    return u32::from_str_radix(h, 16).map_err(|_| tr!("FormID '{s}': not hex",
                        "FormID «{s}»: не hex"));
                }
                let (file, obj) = s
                    .rsplit_once(':')
                    .ok_or_else(|| tr!("FormID '{s}': expected 'File.esm:01ABCD' or '0x…'",
                        "FormID «{s}»: ждём «Файл.esm:01ABCD» или «0x…»"))?;
                let o = u32::from_str_radix(obj, 16)
                    .ok()
                    .filter(|&o| o <= 0x00FF_FFFF)
                    .ok_or_else(|| tr!("FormID '{s}': the number has up to 6 hex digits",
                        "FormID «{s}»: номер — до 6 hex-цифр"))?;
                match self.by_name.get(&file.to_lowercase()) {
                    Some(Some(i)) => Ok((*i as u32) << 24 | o),
                    Some(None) => Err(tr!(
                        "FormID '{s}': file '{file}' is in the master list twice; write '0x…'",
                            "FormID «{s}»: файл «{file}» в списке мастеров дважды — пишите «0x…»"
                    )),
                    None => Err(tr!(
                        "FormID '{s}': '{file}' is not among the masters ({}) and is not the plugin itself ({})",
                            "FormID «{s}»: «{file}» нет среди мастеров ({}) и это не сам плагин ({})",
                        self.masters.join(", "),
                        self.own
                    )),
                }
            }
            _ => Err(tr!("FormID: expected a string or null, not {j}", "FormID: ждём строку или null, а не {j}")),
        }
    }

    // ---------- strings ----------

    /// String bytes → text if the encoding converts them there and back losslessly; otherwise `{"$hex"}`.
    pub fn str_to_json(&self, b: &[u8]) -> Json {
        if let Some(s) = self
            .encoding
            .decode_without_bom_handling_and_without_replacement(b)
            && self.encode_str(&s).as_deref() == Ok(b)
        {
            return Json::String(s.into_owned());
        }
        special("$hex", Json::String(hex(b)))
    }

    pub fn str_from_json(&self, j: &Json) -> Res<Vec<u8>> {
        match j {
            Json::String(s) => self.encode_str(s),
            Json::Object(m) if m.len() == 1 && m.contains_key("$hex") => unhex_json(&m["$hex"]),
            _ => Err(tr!("expected a string, not {j}", "ждём строку, а не {j}")),
        }
    }

    fn encode_str(&self, s: &str) -> Res<Vec<u8>> {
        let (b, _, bad) = self.encoding.encode(s);
        if bad {
            return Err(tr!(
                "string '{s}' cannot be written in encoding {} (field \"encoding\" of the document)",
                    "строка «{s}» не представима в кодировке {} (поле \"encoding\" документа)",
                self.encoding.name()
            ));
        }
        Ok(b.into_owned())
    }

    // ---------- values ----------

    pub fn value_to_json(&self, def: &ValueDef, v: &Value, here: Here) -> Res<Json> {
        Ok(match (def, v) {
            (ValueDef::Int(d), Value::Int(x)) => self.int_to_json(d, *x),
            (ValueDef::Float(_), Value::Float(f)) => float_to_json(*f),
            (ValueDef::String(_) | ValueDef::LString(_), Value::Str(b)) => self.str_to_json(b),
            (ValueDef::LString(_), Value::LStringId(id)) => {
                let text = self.lstrings.and_then(|f| f(here.rec, here.sub, *id));
                match text {
                    Some(t) => {
                        let mut m = Map::new();
                        m.insert("$id".into(), Json::from(*id));
                        m.insert("$text".into(), Json::String(t));
                        Json::Object(m)
                    }
                    None => Json::from(*id),
                }
            }
            (ValueDef::Bytes(_), Value::Bytes(b)) => Json::String(hex(b)),
            (ValueDef::Empty(_), Value::Empty) => Json::Bool(true),
            (ValueDef::Struct(d), Value::Struct(fs)) => {
                let keys = labels(d.fields.iter().map(|f| f.name()));
                let mut m = Map::new();
                for ((fd, fv), k) in d.fields.iter().zip(fs).zip(keys) {
                    m.insert(k, self.value_to_json(fd, fv, here)?);
                }
                Json::Object(m)
            }
            (ValueDef::Array(d), Value::Array(items)) => Json::Array(
                items
                    .iter()
                    .map(|it| self.value_to_json(d.element, it, here))
                    .collect::<Res<_>>()?,
            ),
            (ValueDef::Union(d), Value::Union(i, inner)) => {
                let keys = labels(d.variants.iter().map(|f| f.name()));
                let vd = d
                    .variants
                    .get(*i as usize)
                    .ok_or_else(|| tr!("'{}': no variant {i}", "«{}»: нет варианта {i}", d.name))?;
                special(&keys[*i as usize], self.value_to_json(vd, inner, here)?)
            }
            _ => return Err(tr!("'{}': value {v:?} does not follow the schema",
                "«{}»: значение {v:?} не по схеме", def.name())),
        })
    }

    pub fn value_from_json(&self, def: &ValueDef, j: &Json) -> Res<Value> {
        let at = |e: String| format!("«{}»: {e}", def.name());
        Ok(match def {
            ValueDef::Int(d) => Value::Int(self.int_from_json(d, j).map_err(at)?),
            ValueDef::Float(_) => Value::Float(float_from_json(j).map_err(at)?),
            ValueDef::String(_) => Value::Str(self.str_from_json(j).map_err(at)?),
            ValueDef::LString(_) if self.localized => Value::LStringId(lstring_id(j).map_err(at)?),
            ValueDef::LString(_) => Value::Str(self.str_from_json(j).map_err(at)?),
            ValueDef::Bytes(_) => Value::Bytes(unhex_json(j).map_err(at)?),
            ValueDef::Empty(_) => match j {
                Json::Bool(true) => Value::Empty,
                _ => return Err(at(tr!("marker subrecord: expected true, not {j}",
                    "подзапись-маркер: ждём true, а не {j}"))),
            },
            ValueDef::Struct(d) => {
                let Json::Object(m) = j else {
                    return Err(at(tr!("expected an object with fields, not {j}",
                        "ждём объект с полями, а не {j}")));
                };
                let keys = labels(d.fields.iter().map(|f| f.name()));
                if let Some(extra) = m.keys().find(|k| !keys.contains(k)) {
                    return Err(at(tr!(
                        "extra field '{extra}'; fields of the schema: {}", "лишнее поле «{extra}»; поля по схеме: {}",
                        keys.join(", ")
                    )));
                }
                let n = keys.iter().take_while(|k| m.contains_key(*k)).count();
                if n < d.optional_from as usize {
                    return Err(at(tr!("no field '{}'", "нет поля «{}»", keys[n])));
                }
                if let Some(k) = keys[n..].iter().find(|k| m.contains_key(*k)) {
                    return Err(at(tr!(
                        "there is '{k}' but no '{}': optional fields are left out only from the end",
                            "есть «{k}», но нет «{}»: необязательные поля отбрасываются только с конца",
                        keys[n]
                    )));
                }
                let mut fs = Vec::with_capacity(n);
                for (fd, k) in d.fields.iter().zip(&keys).take(n) {
                    fs.push(self.value_from_json(fd, &m[k]).map_err(at)?);
                }
                Value::Struct(fs)
            }
            ValueDef::Array(d) => {
                let Json::Array(items) = j else {
                    return Err(at(tr!("expected an array, not {j}", "ждём массив, а не {j}")));
                };
                Value::Array(
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, it)| {
                            self.value_from_json(d.element, it)
                                .map_err(|e| at(format!("[{i}] {e}")))
                        })
                        .collect::<Res<_>>()?,
                )
            }
            ValueDef::Union(d) => {
                let keys = labels(d.variants.iter().map(|f| f.name()));
                let one = match j {
                    Json::Object(m) if m.len() == 1 => m.iter().next(),
                    _ => None,
                };
                let Some((k, inner)) = one else {
                    return Err(at(tr!(
                        "union: expected an object with one key, the variant ({})",
                            "union: ждём объект с одним ключом-вариантом ({})",
                        keys.join(", ")
                    )));
                };
                let i = keys.iter().position(|x| x == k).ok_or_else(|| {
                    at(tr!("no variant '{k}'; variants: {}", "нет варианта «{k}»; варианты: {}", keys.join(", ")))
                })?;
                Value::Union(
                    i as u16,
                    Box::new(self.value_from_json(&d.variants[i], inner).map_err(at)?),
                )
            }
        })
    }

    fn int_to_json(&self, d: &IntDef, x: i64) -> Json {
        match d.format {
            IntFormat::FormId(_) => self.form_to_json(x as u32),
            IntFormat::Enum(e) => match e.name_of(x) {
                Some(n) if enum_value(e, n) == Some(x) => Json::String(n.into()),
                _ => int_json(d.ty, x),
            },
            IntFormat::Flags(f) => flags_to_json(f, x as u64 & mask(d.ty)),
            IntFormat::Plain => int_json(d.ty, x),
        }
    }

    fn int_from_json(&self, d: &IntDef, j: &Json) -> Res<i64> {
        match (&d.format, j) {
            (_, Json::Number(n)) => n
                .as_i64()
                .or_else(|| n.as_u64().map(|u| u as i64))
                .ok_or_else(|| tr!("{n} is not an integer", "{n} — не целое")),
            (IntFormat::FormId(_), _) => Ok(self.form_from_json(j)? as i64),
            (IntFormat::Enum(e), Json::String(s)) => enum_value(e, s).ok_or_else(|| {
                let names: Vec<&str> = e.names.iter().map(|(_, n)| *n).collect();
                tr!("no value '{s}'; there are: {}", "нет значения «{s}»; есть: {}", names.join(", "))
            }),
            (IntFormat::Flags(f), Json::Array(_)) => Ok(sign_extend(flags_from_json(f, j)?, d.ty)),
            _ => Err(tr!("expected a number, not {j}", "ждём число, а не {j}")),
        }
    }
}

/// Record header flags: names of known bits, numbers of the rest.
pub(crate) fn flags_to_json(f: &FlagsDef, bits: u64) -> Json {
    Json::Array(
        (0..64u8)
            .filter(|b| bits >> b & 1 == 1)
            .map(|b| match f.name_of(b) {
                Some(n) if flag_bit(f, n) == Some(b) => Json::String(n.into()),
                _ => Json::from(b),
            })
            .collect(),
    )
}

/// An array of bit names and numbers (or a whole number) → bits.
pub(crate) fn flags_from_json(f: &FlagsDef, j: &Json) -> Res<u64> {
    let Json::Array(items) = j else {
        return Err(tr!("flags: expected an array of names, not {j}", "флаги: ждём массив имён, а не {j}"));
    };
    let mut bits = 0u64;
    for it in items {
        let b = match it {
            Json::String(s) => flag_bit(f, s).ok_or_else(|| {
                let names: Vec<&str> = f.names.iter().map(|(_, n)| *n).collect();
                tr!("no flag '{s}'; there are: {}", "нет флага «{s}»; есть: {}", names.join(", "))
            })?,
            Json::Number(n) => {
                n.as_u64()
                    .filter(|&b| b < 64)
                    .ok_or_else(|| tr!("bit number {n} is not 0…63", "номер бита {n} — не 0…63"))? as u8
            }
            _ => return Err(tr!("flag: expected a name or a bit number, not {it}",
                "флаг: ждём имя или номер бита, а не {it}")),
        };
        bits |= 1 << b;
    }
    Ok(bits)
}

/// A bit by name, if the name is unambiguous and not empty.
fn flag_bit(f: &FlagsDef, name: &str) -> Option<u8> {
    let mut it = f.names.iter().filter(|(_, n)| !n.is_empty() && *n == name);
    match (it.next(), it.next()) {
        (Some((b, _)), None) => Some(*b),
        _ => None,
    }
}

fn enum_value(e: &EnumDef, name: &str) -> Option<i64> {
    let mut it = e.names.iter().filter(|(_, n)| !n.is_empty() && *n == name);
    match (it.next(), it.next()) {
        (Some((v, _)), None) => Some(*v),
        _ => None,
    }
}

fn mask(ty: IntType) -> u64 {
    match ty.size() {
        8 => u64::MAX,
        n => (1u64 << (8 * n)) - 1,
    }
}

fn sign_extend(bits: u64, ty: IntType) -> i64 {
    let n = ty.size() as u32;
    if ty.signed() && n < 8 {
        let s = 64 - 8 * n;
        ((bits << s) as i64) >> s
    } else {
        bits as i64
    }
}

fn int_json(ty: IntType, x: i64) -> Json {
    if ty == IntType::U64 {
        Json::from(x as u64)
    } else {
        Json::from(x)
    }
}

/// f32 as the shortest text that reads back to the same bits; NaN and infinities as `{"$bits"}`.
pub(crate) fn float_to_json(f: f32) -> Json {
    if !f.is_finite() {
        return special("$bits", Json::String(format!("0x{:08X}", f.to_bits())));
    }
    let a = f.abs();
    let s = if a == 0.0 || (1e-4..1e15).contains(&a) {
        let s = f.to_string();
        if s.contains('.') { s } else { s + ".0" }
    } else {
        format!("{f:e}")
    };
    Json::Number(s.parse::<Number>().expect("текст f32 — число JSON"))
}

pub(crate) fn float_from_json(j: &Json) -> Res<f32> {
    match j {
        // With arbitrary_precision a number keeps its original text, which is parsed straight into f32, without f64.
        Json::Number(n) => n
            .to_string()
            .parse::<f32>()
            .map_err(|_| tr!("{n} is not f32", "{n} — не f32")),
        Json::Object(m) if m.len() == 1 && m.contains_key("$bits") => match &m["$bits"] {
            Json::String(s) => s
                .strip_prefix("0x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .map(f32::from_bits)
                .ok_or_else(|| tr!("$bits '{s}': expected '0x' and 8 hex digits",
                    "$bits «{s}»: ждём «0x» и 8 hex-цифр")),
            x => Err(tr!("$bits: expected a string, not {x}", "$bits: ждём строку, а не {x}")),
        },
        _ => Err(tr!("expected a number, not {j}", "ждём число, а не {j}")),
    }
}

fn lstring_id(j: &Json) -> Res<u32> {
    let n = match j {
        Json::Number(n) => n,
        Json::Object(m) => match m.get("$id") {
            Some(Json::Number(n)) => n,
            _ => return Err(tr!("lstring: expected an ID or {{\"$id\": …}}, not {j}",
                "lstring: ждём ID или {{\"$id\": …}}, а не {j}")),
        },
        _ => {
            return Err(tr!(
                "the plugin is localized: lstring is a string ID (a number), not {j}",
                    "плагин локализован: lstring — ID строки (число), а не {j}"
            ));
        }
    };
    n.as_u64()
        .and_then(|x| u32::try_from(x).ok())
        .ok_or_else(|| tr!("string ID {n} is not u32", "ID строки {n} — не u32"))
}

/// Field labels: the schema name; an empty one becomes `#number`, a repeat `Name #2`, `Name #3`…
pub(crate) fn labels<'n>(names: impl Iterator<Item = &'n str>) -> Vec<String> {
    let names: Vec<&str> = names.collect();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if n.is_empty() {
                return format!("#{i}");
            }
            let c = seen.entry(n).or_insert(0);
            *c += 1;
            if *c == 1 {
                n.to_string()
            } else {
                format!("{n} #{c}")
            }
        })
        .collect()
}

pub(crate) fn special(key: &str, v: Json) -> Json {
    let mut m = Map::new();
    m.insert(key.into(), v);
    Json::Object(m)
}

pub(crate) fn hex(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(b.len() * 2);
    for &c in b {
        s.push(D[(c >> 4) as usize] as char);
        s.push(D[(c & 15) as usize] as char);
    }
    s
}

pub(crate) fn unhex(s: &str) -> Res<Vec<u8>> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return Err(tr!("hex of odd length ({} characters)", "hex нечётной длины ({} символов)", b.len()));
    }
    let d = |c: u8| (c as char).to_digit(16).map(|x| x as u8);
    b.chunks(2)
        .map(|p| match (d(p[0]), d(p[1])) {
            (Some(h), Some(l)) => Ok(h << 4 | l),
            _ => Err(tr!("'{}{}' is not hex", "«{}{}» — не hex", p[0] as char, p[1] as char)),
        })
        .collect()
}

pub(crate) fn unhex_json(j: &Json) -> Res<Vec<u8>> {
    match j {
        Json::String(s) => unhex(s),
        _ => Err(tr!("expected a hex string, not {j}", "ждём hex-строку, а не {j}")),
    }
}
