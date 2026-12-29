//! Record ↔ JSON object.
//!
//! ```json
//! { "type": "WEAP", "formId": "Mod.esp:000D62", "flags": ["Compressed"], "formVersion": 44,
//!   "fields": [ { "EDID": "Sword" }, { "DATA": { "Value": 10, … } }, { "XXXX": { "$raw": "0A0B" } } ] }
//! ```
//!
//! Subrecords as an array in file order (repeats and order matter). The key is the signature. If a signature
//! occurs in several places of the record schema with different meanings, `"$in"` is added next to it: a path by
//! member names. A subrecord that did not parse exactly or is not in the schema is `{"$raw": hex}`
//! (with the reason in `"$why"`). A record that cannot be shown as fields losslessly is `"$body"`: the body
//! as bytes, as on disk.

use std::collections::HashMap;
use std::sync::OnceLock;

use openck_esp::{Field, FormId, Record, RecordFlags, RecordHeader, Sig};
use openck_lang::{pick, tr};
use openck_model::defs::{MemberDef, RecordDef, SubRecordDef};
use openck_model::{FormLookup, Item, Options, RawReason, decode_opts, encode_value, sub_def};
use serde_json::{Map, Value as Json};

use crate::codec::{Codec, Here, Res, flags_from_json, flags_to_json, hex, unhex_json};

/// How much had to be left as bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Records (without TES4).
    pub records: usize,
    /// Whole records as bytes (`"$body"`).
    pub raw_bodies: usize,
    /// Subrecords as bytes (`"$raw"`).
    pub raw_fields: usize,
}

impl Stats {
    pub fn add(&mut self, o: Stats) {
        self.records += o.records;
        self.raw_bodies += o.raw_bodies;
        self.raw_fields += o.raw_fields;
    }
}

/// A signature as text: 4 characters `[A-Za-z0-9_]`, or `0x` and 8 hex digits of the bytes in order.
pub(crate) fn sig_str(s: [u8; 4]) -> String {
    if s.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_') {
        String::from_utf8(s.to_vec()).unwrap()
    } else {
        format!("0x{}", hex(&s))
    }
}

pub(crate) fn sig_parse(s: &str) -> Res<[u8; 4]> {
    if let Some(h) = s.strip_prefix("0x") {
        if let Ok(b) = crate::codec::unhex(h)
            && let Ok(a) = <[u8; 4]>::try_from(b)
        {
            return Ok(a);
        }
    } else if let Ok(a) = <[u8; 4]>::try_from(s.as_bytes()) {
        return Ok(a);
    }
    Err(tr!(
        "'{s}' is not a signature (4 characters, or 0x and 8 hex digits)",
            "«{s}» — не сигнатура (4 символа или 0x и 8 hex-цифр)"
    ))
}

// ---------- subrecord places in the schema ----------

/// A subrecord's place in the schema without array element indices (0 at their positions).
type Template = Vec<u16>;

struct Place {
    template: Template,
    label: String,
}

/// For each schema record: signature → its places. More than one place means `"$in"` is needed.
type Places = HashMap<[u8; 4], Vec<Place>>;

fn places(def: &'static RecordDef) -> &'static Places {
    static ALL: OnceLock<HashMap<[u8; 4], Places>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        openck_model::defs::RECORDS
            .iter()
            .map(|r| (r.sig, build_places(r)))
            .collect()
    });
    &all[&def.sig]
}

fn build_places(def: &'static RecordDef) -> Places {
    fn go(
        ms: &'static [MemberDef],
        path: &mut Vec<u16>,
        names: &mut Vec<&'static str>,
        out: &mut Vec<([u8; 4], Template, Vec<&'static str>)>,
    ) {
        for (i, m) in ms.iter().enumerate() {
            path.push(i as u16);
            one(m, path, names, out);
            path.pop();
        }
    }
    fn one(
        m: &'static MemberDef,
        path: &mut Vec<u16>,
        names: &mut Vec<&'static str>,
        out: &mut Vec<([u8; 4], Template, Vec<&'static str>)>,
    ) {
        match m {
            MemberDef::Sub(s) => out.push((s.sig, path.clone(), names.clone())),
            MemberDef::Struct(s) => {
                names.push(s.name);
                go(s.members, path, names, out);
                names.pop();
            }
            MemberDef::Union(u) => {
                names.push(u.name);
                go(u.members, path, names, out);
                names.pop();
            }
            MemberDef::Array(a) => {
                names.push(a.name);
                path.push(0);
                one(a.element, path, names, out);
                path.pop();
                names.pop();
            }
        }
    }
    let mut flat = Vec::new();
    go(def.members, &mut Vec::new(), &mut Vec::new(), &mut flat);
    let mut by: HashMap<[u8; 4], Vec<(Template, Vec<&str>)>> = HashMap::new();
    for (sig, t, n) in flat {
        by.entry(sig).or_default().push((t, n));
    }
    by.into_iter()
        .map(|(sig, v)| {
            let named: Vec<String> = v.iter().map(|(_, n)| n.join(" / ")).collect();
            let unique = (0..named.len()).all(|i| !named[..i].contains(&named[i]));
            let places = v
                .into_iter()
                .zip(named)
                .map(|((t, _), label)| Place {
                    label: if unique {
                        label
                    } else {
                        t.iter()
                            .map(|i| format!("#{i}"))
                            .collect::<Vec<_>>()
                            .join("/")
                    },
                    template: t,
                })
                .collect();
            (sig, places)
        })
        .collect()
}

/// Subrecord path → pattern (array element indices replaced with zeros). Traversal as in `sub_def`.
fn template_of(def: &'static RecordDef, path: &[u16]) -> Option<Template> {
    let (&first, mut rest) = path.split_first()?;
    let mut out = vec![first];
    let mut m = def.members.get(first as usize)?;
    loop {
        match m {
            MemberDef::Sub(_) => return rest.is_empty().then_some(out),
            MemberDef::Struct(s) => {
                let (&i, r) = rest.split_first()?;
                out.push(i);
                m = s.members.get(i as usize)?;
                rest = r;
            }
            MemberDef::Union(u) => {
                let (&i, r) = rest.split_first()?;
                out.push(i);
                m = u.members.get(i as usize)?;
                rest = r;
            }
            MemberDef::Array(a) => {
                let (_, r) = rest.split_first()?;
                out.push(0);
                m = a.element;
                rest = r;
            }
        }
    }
}

// ---------- record → JSON ----------

pub(crate) fn header_to_json(
    codec: &Codec,
    h: &RecordHeader,
    def: Option<&RecordDef>,
) -> Map<String, Json> {
    let mut m = Map::new();
    m.insert("type".into(), Json::String(sig_str(h.sig.0)));
    // In TES4 the number is not a reference (always 0): when reading, there are no masters yet.
    let id = match &h.sig.0 {
        b"TES4" if h.form_id.0 != 0 => Json::String(format!("0x{:08X}", h.form_id.0)),
        _ => codec.form_to_json(h.form_id.0),
    };
    m.insert("formId".into(), id);
    if h.flags.0 != 0 {
        let flags = match def.and_then(|d| d.flags) {
            Some(f) => flags_to_json(f, h.flags.0 as u64),
            None => flags_to_json(&NO_FLAGS, h.flags.0 as u64),
        };
        m.insert("flags".into(), flags);
    }
    m.insert("formVersion".into(), Json::from(h.form_version));
    for (k, v) in [
        ("vcStamp", h.vc_stamp),
        ("vcInfo", h.vc_info),
        ("unknown", h.unknown),
    ] {
        if v != 0 {
            m.insert(k.into(), Json::from(v));
        }
    }
    m
}

static NO_FLAGS: openck_model::defs::FlagsDef = openck_model::defs::FlagsDef { names: &[] };

/// Record → JSON. The result is checked by converting back: if the bytes do not match, the record goes
/// to `"$body"`, so the output is always lossless.
pub(crate) fn record_to_json(
    codec: &Codec,
    rec: &Record,
    lookup: Option<FormLookup>,
) -> (Json, Stats) {
    let mut stats = Stats {
        records: 1,
        ..Stats::default()
    };
    let def = openck_model::defs::record(rec.sig().0);
    if let Ok((fields, raw)) = fields_to_json(codec, rec, def, lookup) {
        let mut m = header_to_json(codec, &rec.header, def);
        m.insert("fields".into(), Json::Array(fields));
        let mut j = Json::Object(m);
        for level in levels(rec) {
            if let Some(l) = level {
                j["zlibLevel"] = Json::from(l);
            }
            match record_from_json(codec, &j) {
                Ok(back) if same_bytes(&back, rec) => {
                    stats.raw_fields = raw;
                    return (j, stats);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    stats.raw_bodies = 1;
    (raw_body(codec, rec, def), stats)
}

/// Why a record is not shown as fields (for debugging); `None` means it is.
pub(crate) fn why_raw_body(
    codec: &Codec,
    rec: &Record,
    lookup: Option<FormLookup>,
) -> Option<String> {
    if record_to_json(codec, rec, lookup).1.raw_bodies == 0 {
        return None;
    }
    let def = openck_model::defs::record(rec.sig().0);
    let (fields, _) = match fields_to_json(codec, rec, def, lookup) {
        Ok(x) => x,
        Err(e) => return Some(tr!("decoding: {e}", "разбор: {e}")),
    };
    let mut m = header_to_json(codec, &rec.header, def);
    m.insert("fields".into(), Json::Array(fields));
    let j = Json::Object(m);
    match record_from_json(codec, &j) {
        Err(e) => Some(tr!("back: {e}", "обратно: {e}")),
        Ok(back) if !same_bytes(&back, rec) => {
            let (a, b) = (
                rec.fields().unwrap_or_default(),
                back.fields().unwrap_or_default(),
            );
            if a == b {
                return Some(pick("the subrecords are the same, the bytes of the record differ (compression?)",
                    "подзаписи те же, байты записи другие (сжатие?)").into());
            }
            let i = a
                .iter()
                .zip(&b)
                .position(|(x, y)| x != y)
                .unwrap_or(a.len().min(b.len()));
            Some(tr!(
                "subrecord {i} ({}) differs: {} vs {}", "подзапись {i} ({}) другая: {} vs {}",
                a.get(i).map_or("-".into(), |f| sig_str(f.sig.0)),
                a.get(i).map_or("-".into(), |f| hex(&f.data)),
                b.get(i).map_or("-".into(), |f| hex(&f.data)),
            ))
        }
        Ok(_) => None,
    }
}

fn raw_body(codec: &Codec, rec: &Record, def: Option<&RecordDef>) -> Json {
    let mut out = Vec::new();
    rec.write(&mut out);
    let mut m = header_to_json(codec, &rec.header, def);
    m.insert(
        "$body".into(),
        Json::String(hex(&out[openck_esp::HEADER_LEN..])),
    );
    Json::Object(m)
}

/// zlib levels used to try to recompress a record: first 9 (as in the SE CK, the key is not written), then
/// by the level class from the zlib stream header (old LAND in `Skyrim.esm` are compressed at level 6,
/// docs/formats/plugin.md#сжатие).
fn levels(rec: &Record) -> Vec<Option<u32>> {
    let mut v = vec![None];
    if let openck_esp::Body::Raw(raw) = rec.body()
        && rec.is_compressed()
        && raw.len() > 5
    {
        let more: &[u32] = match raw[5] >> 6 {
            0 => &[1, 0],
            1 => &[5, 4, 3, 2],
            2 => &[6],
            _ => &[8, 7],
        };
        v.extend(more.iter().map(|&l| Some(l)));
    }
    v
}

/// The body of a record compressed at level `level`: u32 size + zlib.
fn compress(fields: &[Field], level: u32) -> Vec<u8> {
    use std::io::Write;
    let mut plain = Vec::new();
    openck_esp::encode_fields(fields, &mut plain);
    let mut out = (plain.len() as u32).to_le_bytes().to_vec();
    let mut enc = flate2::write::ZlibEncoder::new(&mut out, flate2::Compression::new(level));
    enc.write_all(&plain).expect("запись в Vec не падает");
    enc.finish().expect("запись в Vec не падает");
    out
}

fn same_bytes(a: &Record, b: &Record) -> bool {
    let (mut x, mut y) = (Vec::new(), Vec::new());
    a.write(&mut x);
    b.write(&mut y);
    x == y
}

fn why(r: &RawReason) -> String {
    match r {
        RawReason::Short => pick("not enough data", "мало данных").into(),
        RawReason::Trailing => pick("extra bytes at the end", "лишние байты в конце").into(),
        RawReason::Mismatch => pick("does not encode to the same bytes", "не кодируется в те же байты").into(),
        RawReason::Callback(c) => tr!("no callback {c}", "нет коллбэка {c}"),
        RawReason::NoFormLookup => pick("the type of the record is needed by its FormID",
            "нужен тип записи по FormID").into(),
        RawReason::CountPath(p) => tr!("counter at path {p}", "счётчик по пути {p}"),
    }
}

fn fields_to_json(
    codec: &Codec,
    rec: &Record,
    def: Option<&'static RecordDef>,
    lookup: Option<FormLookup>,
) -> Res<(Vec<Json>, usize)> {
    let raw_field = |f: &Field, reason: Option<&RawReason>| {
        let mut v = Map::new();
        v.insert("$raw".into(), Json::String(hex(&f.data)));
        if let Some(r) = reason {
            v.insert("$why".into(), Json::String(why(r)));
        }
        let mut m = Map::new();
        m.insert(sig_str(f.sig.0), Json::Object(v));
        Json::Object(m)
    };
    let Some(def) = def else {
        let fs = rec.fields().map_err(|e| e.to_string())?;
        let n = fs.len();
        return Ok((fs.iter().map(|f| raw_field(f, None)).collect(), n));
    };
    let opts = Options {
        localized: codec.localized,
        lookup,
    };
    let v = decode_opts(rec, &opts)
        .map_err(|e| e.to_string())?
        .ok_or(pick("not in the schema", "нет в схеме"))?;
    let mut out = Vec::with_capacity(v.items.len());
    let mut raw = 0;
    for it in &v.items {
        out.push(match it {
            Item::Sub { path, value } => {
                let sd = sub_def(def, path).ok_or(pick("the path is outside the schema", "путь вне схемы"))?;
                let here = Here {
                    rec: def.sig,
                    sub: sd.sig,
                };
                let mut m = Map::new();
                m.insert(
                    sig_str(sd.sig),
                    codec.value_to_json(&sd.value, value, here)?,
                );
                let ps = &places(def)[&sd.sig];
                if ps.len() > 1 {
                    let t = template_of(def, path);
                    let p = ps
                        .iter()
                        .find(|p| Some(&p.template) == t.as_ref())
                        .ok_or(pick("the place is outside the schema", "место вне схемы"))?;
                    m.insert("$in".into(), Json::String(p.label.clone()));
                }
                Json::Object(m)
            }
            Item::Raw { field, reason, .. } => {
                raw += 1;
                raw_field(field, Some(reason))
            }
            Item::Unknown(f) => {
                raw += 1;
                raw_field(f, None)
            }
        });
    }
    Ok((out, raw))
}

// ---------- JSON → record ----------

fn num<T: TryFrom<u64>>(m: &Map<String, Json>, key: &str, default: T) -> Res<T> {
    match m.get(key) {
        None => Ok(default),
        Some(Json::Number(n)) => n
            .as_u64()
            .and_then(|x| T::try_from(x).ok())
            .ok_or_else(|| tr!("'{key}': {n} is out of range", "«{key}»: {n} вне диапазона")),
        Some(x) => Err(tr!("'{key}': expected a number, not {x}", "«{key}»: ждём число, а не {x}")),
    }
}

pub(crate) fn header_from_json(codec: &Codec, m: &Map<String, Json>) -> Res<RecordHeader> {
    let sig = match m.get("type") {
        Some(Json::String(s)) => sig_parse(s)?,
        _ => return Err(pick("no 'type' (the signature of the record)", "нет «type» (сигнатура записи)").into()),
    };
    let form_id = match m.get("formId") {
        Some(j) => codec
            .form_from_json(j)
            .map_err(|e| format!("«formId»: {e}"))?,
        None => return Err(pick("no 'formId'", "нет «formId»").into()),
    };
    let flags = match m.get("flags") {
        None => 0,
        Some(Json::Number(n)) => n
            .as_u64()
            .and_then(|x| u32::try_from(x).ok())
            .ok_or_else(|| tr!("'flags': {n} is not u32", "«flags»: {n} — не u32"))?,
        Some(j) => {
            let f = openck_model::defs::record(sig)
                .and_then(|d| d.flags)
                .unwrap_or(&NO_FLAGS);
            let b = flags_from_json(f, j).map_err(|e| format!("«flags»: {e}"))?;
            u32::try_from(b).map_err(|_| pick("'flags': a bit above 31", "«flags»: бит старше 31").to_string())?
        }
    };
    Ok(RecordHeader {
        sig: Sig(sig),
        flags: RecordFlags(flags),
        form_id: FormId(form_id),
        vc_stamp: num(m, "vcStamp", 0)?,
        vc_info: num(m, "vcInfo", 0)?,
        form_version: num(m, "formVersion", 44)?,
        unknown: num(m, "unknown", 0)?,
    })
}

const RECORD_KEYS: [&str; 10] = [
    "type",
    "formId",
    "flags",
    "formVersion",
    "vcStamp",
    "vcInfo",
    "unknown",
    "zlibLevel",
    "fields",
    "$body",
];

pub(crate) fn record_from_json(codec: &Codec, j: &Json) -> Res<Record> {
    // A document of an older version is first brought to the current one.
    let migrated = (codec.format < crate::FORMAT).then(|| {
        let mut j = j.clone();
        crate::migrate::migrate(&mut j, codec.format, crate::FORMAT, crate::migrate::STEPS);
        j
    });
    let j = migrated.as_ref().unwrap_or(j);
    let Json::Object(m) = j else {
        return Err(tr!("record: expected an object, not {j}", "запись: ждём объект, а не {j}"));
    };
    if let Some(k) = m.keys().find(|k| !RECORD_KEYS.contains(&k.as_str())) {
        return Err(tr!("extra key '{k}' in a record", "лишний ключ «{k}» в записи"));
    }
    let header = header_from_json(codec, m)?;
    if let Some(b) = m.get("$body") {
        if m.contains_key("fields") {
            return Err(pick("the record has both 'fields' and '$body': only one is allowed",
                "у записи и «fields», и «$body» — нужно что-то одно").into());
        }
        return Ok(Record::from_raw(header, unhex_json(b)?.into()));
    }
    let fields = match m.get("fields") {
        None => &[][..],
        Some(Json::Array(a)) => a.as_slice(),
        Some(x) => return Err(tr!("'fields': expected an array, not {x}", "«fields»: ждём массив, а не {x}")),
    }
    .iter()
    .enumerate()
    .map(|(i, f)| field_from_json(codec, &header, f).map_err(|e| format!("fields[{i}]: {e}")))
    .collect::<Res<Vec<_>>>()?;
    match m.get("zlibLevel") {
        None => Ok(Record::new(header, fields)),
        Some(l) => {
            let level = l
                .as_u64()
                .filter(|&l| l <= 9)
                .ok_or_else(|| tr!("'zlibLevel': expected 0…9, not {l}", "«zlibLevel»: ждём 0…9, а не {l}"))?;
            if !header.flags.has(RecordFlags::COMPRESSED) {
                return Err(pick("'zlibLevel' in a record without the Compressed flag",
                    "«zlibLevel» у записи без флага Compressed").into());
            }
            Ok(Record::from_raw(
                header,
                compress(&fields, level as u32).into(),
            ))
        }
    }
}

fn field_from_json(codec: &Codec, h: &RecordHeader, j: &Json) -> Res<Field> {
    let Json::Object(m) = j else {
        return Err(tr!("subrecord: expected {{\"SIG\": value}}, not {j}",
            "подзапись: ждём {{\"SIG\": значение}}, а не {j}"));
    };
    let mut keys = m.keys().filter(|k| k.as_str() != "$in");
    let (Some(key), None) = (keys.next(), keys.next()) else {
        return Err(pick("subrecord: exactly one key, the signature (and maybe '$in')",
            "подзапись: ровно один ключ-сигнатура (и, может быть, «$in»)").into());
    };
    let sig = sig_parse(key)?;
    let v = &m[key];
    if let Json::Object(r) = v
        && r.contains_key("$raw")
    {
        if let Some(k) = r.keys().find(|k| *k != "$raw" && *k != "$why") {
            return Err(tr!("{key}: extra key '{k}' next to '$raw'", "{key}: лишний ключ «{k}» рядом с «$raw»"));
        }
        return Ok(Field::new(
            Sig(sig),
            unhex_json(&r["$raw"]).map_err(|e| format!("{key}: {e}"))?,
        ));
    }
    let def = openck_model::defs::record(h.sig.0).ok_or_else(|| {
        tr!(
            "{key}: type {} is not in the schema: only '$raw' is possible",
                "{key}: типа {} нет в схеме — только «$raw»",
            sig_str(h.sig.0)
        )
    })?;
    let sd = place_def(def, sig, m.get("$in")).map_err(|e| format!("{key}: {e}"))?;
    let value = codec
        .value_from_json(&sd.value, v)
        .map_err(|e| format!("{key}: {e}"))?;
    let mut data = Vec::new();
    encode_value(&sd.value, &value, &codec.context(h.form_version), &mut data)
        .map_err(|e| format!("{key}: {e}"))?;
    Ok(Field::new(Sig(sig), data))
}

fn place_def(
    def: &'static RecordDef,
    sig: [u8; 4],
    at: Option<&Json>,
) -> Res<&'static SubRecordDef> {
    let ps = places(def)
        .get(&sig)
        .ok_or_else(|| tr!("the schema of {} has no such subrecord: only '$raw' is possible",
            "в схеме {} нет такой подзаписи — только «$raw»", def.name))?;
    let p = match (ps.as_slice(), at) {
        ([one], None) => one,
        (_, Some(Json::String(l))) => ps.iter().find(|p| &p.label == l).ok_or_else(|| {
            let all: Vec<&str> = ps.iter().map(|p| p.label.as_str()).collect();
            tr!("'$in': no place '{l}'; there are: {}", "«$in»: нет места «{l}»; есть: {}", all.join("; "))
        })?,
        (_, None) => {
            let all: Vec<&str> = ps.iter().map(|p| p.label.as_str()).collect();
            return Err(tr!(
                "the subrecord is in several places of the schema: give '$in': {}",
                    "подзапись есть в схеме в нескольких местах — укажите «$in»: {}",
                all.join("; ")
            ));
        }
        (_, Some(x)) => return Err(tr!("'$in': expected a string, not {x}", "«$in»: ждём строку, а не {x}")),
    };
    sub_def(def, &p.template).ok_or_else(|| pick("the place is outside the schema", "место вне схемы").into())
}
