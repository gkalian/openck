//! The plugin document: header, TES4 and group tree. Written and read as a stream, record by record,
//! so that `Skyrim.esm` is not assembled in memory as one JSON tree.
//!
//! ```json
//! { "format": 1, "plugin": "Mod.esp", "encoding": "windows-1252",
//!   "header": { "type": "TES4", … },
//!   "entries": [ { "group": "Top", "label": "WEAP", "entries": [ { "type": "WEAP", … } ] } ] }
//! ```
//!
//! In a folder (see `split`) a string with the path to its file stands in place of the record object.

use std::fmt;
use std::io::Write;

use openck_esp::{Entry, Group, GroupHeader, GroupType, Plugin, Record, RecordFlags};
use openck_lang::{pick, tr};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value as Json};

use crate::codec::{Codec, Res, hex, unhex};
use crate::pretty::pretty;
use crate::record::{Stats, header_from_json, record_from_json, sig_parse, sig_str};
use crate::{Error, FORMAT, Records, Result};

// ---------- record ----------

/// Where a record goes: into the document whole or into a separate file (then the document gets the path).
pub(crate) type Sink<'s> = dyn FnMut(&Record, Json) -> Result<Json> + 's;

pub(crate) fn write_doc(
    recs: &Records,
    plugin: &Plugin,
    out: &mut dyn Write,
    sink: &mut Sink,
) -> Result<Stats> {
    let mut stats = Stats::default();
    let (header, hs) = recs.to_json(&plugin.header);
    stats.raw_bodies += hs.raw_bodies;
    stats.raw_fields += hs.raw_fields;
    writeln!(out, "{{")?;
    writeln!(out, "  \"format\": {FORMAT},")?;
    writeln!(
        out,
        "  \"plugin\": {},",
        Json::String(recs.plugin_name().into())
    )?;
    writeln!(
        out,
        "  \"encoding\": {},",
        Json::String(recs.encoding().name().into())
    )?;
    writeln!(out, "  \"header\": {},", pretty(&header, "  "))?;
    write!(out, "  \"entries\": ")?;
    write_entries(recs, &plugin.entries, "  ", out, sink, &mut stats)?;
    writeln!(out, "\n}}")?;
    Ok(stats)
}

fn write_entries(
    recs: &Records,
    entries: &[Entry],
    indent: &str,
    out: &mut dyn Write,
    sink: &mut Sink,
    stats: &mut Stats,
) -> Result<()> {
    if entries.is_empty() {
        write!(out, "[]")?;
        return Ok(());
    }
    let inner = format!("{indent}  ");
    writeln!(out, "[")?;
    for (i, e) in entries.iter().enumerate() {
        write!(out, "{inner}")?;
        match e {
            Entry::Record(r) => {
                let (j, s) = recs.to_json(r);
                stats.add(s);
                let j = sink(r, j)?;
                write!(out, "{}", pretty(&j, &inner))?;
            }
            Entry::Group(g) => {
                let deeper = format!("{inner}  ");
                writeln!(out, "{{")?;
                for (k, v) in group_header_to_json(recs.codec(), &g.header) {
                    writeln!(out, "{deeper}{}: {v},", Json::String(k))?;
                }
                write!(out, "{deeper}\"entries\": ")?;
                write_entries(recs, &g.entries, &deeper, out, sink, stats)?;
                write!(out, "\n{inner}}}")?;
            }
        }
        writeln!(out, "{}", if i + 1 < entries.len() { "," } else { "" })?;
    }
    write!(out, "{indent}]")?;
    Ok(())
}

const GROUP_TYPES: [&str; 11] = [
    "Top",
    "WorldChildren",
    "InteriorBlock",
    "InteriorSubBlock",
    "ExteriorBlock",
    "ExteriorSubBlock",
    "CellChildren",
    "TopicChildren",
    "CellPersistent",
    "CellTemporary",
    "CellVisibleDistant",
];

/// The label depends on the group type: signature, FormID, block number or `[x, y]`.
fn group_header_to_json(codec: &Codec, h: &GroupHeader) -> Map<String, Json> {
    use GroupType::*;
    let mut m = Map::new();
    let t = h.group_type.to_raw();
    let label = match h.group_type {
        Top => Json::String(sig_str(h.label)),
        WorldChildren | CellChildren | TopicChildren | CellPersistent | CellTemporary
        | CellVisibleDistant => codec.form_to_json(h.label_form_id().0),
        InteriorBlock | InteriorSubBlock => Json::from(i32::from_le_bytes(h.label)),
        ExteriorBlock | ExteriorSubBlock => {
            let (x, y) = h.label_grid();
            Json::Array(vec![Json::from(x), Json::from(y)])
        }
        Unknown(_) => Json::String(hex(&h.label)),
    };
    let ty = match usize::try_from(t).ok().and_then(|i| GROUP_TYPES.get(i)) {
        Some(n) => Json::String((*n).into()),
        None => Json::from(t),
    };
    m.insert("group".into(), ty);
    m.insert("label".into(), label);
    for (k, v) in [
        ("vcStamp", h.vc_stamp as u32),
        ("vcInfo", h.vc_info as u32),
        ("unknown", h.unknown),
    ] {
        if v != 0 {
            m.insert(k.into(), Json::from(v));
        }
    }
    m
}

fn group_header_from_json(codec: &Codec, m: &Map<String, Json>) -> Res<GroupHeader> {
    use GroupType::*;
    if let Some(k) = m
        .keys()
        .find(|k| !["group", "label", "vcStamp", "vcInfo", "unknown"].contains(&k.as_str()))
    {
        return Err(tr!("extra key '{k}' in a group", "лишний ключ «{k}» в группе"));
    }
    let ty = match &m["group"] {
        Json::String(s) => GROUP_TYPES
            .iter()
            .position(|n| n == s)
            .map(|i| GroupType::from_raw(i as i32))
            .ok_or_else(|| tr!("group type '{s}'; there are: {}",
                "тип группы «{s}»; есть: {}", GROUP_TYPES.join(", ")))?,
        Json::Number(n) => GroupType::from_raw(
            n.as_i64()
                .and_then(|x| i32::try_from(x).ok())
                .ok_or_else(|| tr!("group type {n} is not i32", "тип группы {n} — не i32"))?,
        ),
        x => return Err(tr!("'group': expected the name of a type, not {x}", "«group»: ждём имя типа, а не {x}")),
    };
    let l = m.get("label").ok_or(pick("the group has no 'label'", "у группы нет «label»"))?;
    let label: [u8; 4] = match ty {
        Top => match l {
            Json::String(s) => sig_parse(s)?,
            _ => return Err(tr!("the label of a top group is a signature, not {l}",
                "метка top-группы — сигнатура, а не {l}")),
        },
        WorldChildren | CellChildren | TopicChildren | CellPersistent | CellTemporary
        | CellVisibleDistant => codec.form_from_json(l)?.to_le_bytes(),
        InteriorBlock | InteriorSubBlock => l
            .as_i64()
            .and_then(|x| i32::try_from(x).ok())
            .ok_or_else(|| tr!("the label of a block is i32, not {l}", "метка блока — i32, а не {l}"))?
            .to_le_bytes(),
        ExteriorBlock | ExteriorSubBlock => {
            let xy = l.as_array().filter(|a| a.len() == 2);
            let c = |j: &Json| j.as_i64().and_then(|v| i16::try_from(v).ok());
            match xy.map(|a| (c(&a[0]), c(&a[1]))) {
                Some((Some(x), Some(y))) => {
                    let (y, x) = (y.to_le_bytes(), x.to_le_bytes());
                    [y[0], y[1], x[0], x[1]]
                }
                _ => return Err(tr!("the label of an exterior block is [x, y], not {l}",
                    "метка блока экстерьера — [x, y], а не {l}")),
            }
        }
        Unknown(_) => match l {
            Json::String(s) => unhex(s)?
                .try_into()
                .map_err(|_| tr!("label '{s}': 4 bytes of hex", "метка «{s}»: 4 байта hex"))?,
            _ => return Err(tr!("a label is 8 hex digits, not {l}", "метка — 8 hex-цифр, а не {l}")),
        },
    };
    let n = |k: &str| -> Res<u32> {
        match m.get(k) {
            None => Ok(0),
            Some(j) => j
                .as_u64()
                .and_then(|x| u32::try_from(x).ok())
                .ok_or_else(|| tr!("'{k}': {j} is not u32", "«{k}»: {j} — не u32")),
        }
    };
    let u16_of =
        |k: &str| -> Res<u16> { u16::try_from(n(k)?).map_err(|_| format!("«{k}» > 65535")) };
    Ok(GroupHeader {
        label,
        group_type: ty,
        vc_stamp: u16_of("vcStamp")?,
        vc_info: u16_of("vcInfo")?,
        unknown: n("unknown")?,
    })
}

// ---------- reading ----------

/// What to replace a path string (folder) with: the record.
pub(crate) type Resolve<'r> = dyn FnMut(&str, &Codec) -> Result<Record> + 'r;

pub(crate) struct Reader<'r> {
    codec: Option<Codec<'static>>,
    resolve: Option<&'r mut Resolve<'r>>,
}

impl<'r> Reader<'r> {
    pub fn new(resolve: Option<&'r mut Resolve<'r>>) -> Self {
        Reader {
            codec: None,
            resolve,
        }
    }

    pub fn into_codec(self) -> Option<Codec<'static>> {
        self.codec
    }
}

impl<'de> DeserializeSeed<'de> for &mut Reader<'_> {
    type Value = Plugin;

    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> std::result::Result<Plugin, D::Error> {
        d.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for &mut Reader<'_> {
    type Value = Plugin;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(pick("a document of an OpenCK plugin", "документ плагина OpenCK"))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Plugin, A::Error> {
        let mut format = FORMAT;
        let mut plugin: Option<String> = None;
        let mut encoding: Option<String> = None;
        let mut header: Option<Record> = None;
        let mut entries: Option<Vec<Entry>> = None;
        while let Some(k) = map.next_key::<String>()? {
            match k.as_str() {
                "format" => {
                    let f: u32 = map.next_value()?;
                    if f == 0 || f > FORMAT {
                        return Err(de::Error::custom(tr!(
                            "format version {f}, but this program knows 1–{FORMAT}",
                                "версия формата {f}, а эта программа знает 1–{FORMAT}"
                        )));
                    }
                    format = f;
                }
                "plugin" => plugin = Some(map.next_value()?),
                "encoding" => encoding = Some(map.next_value()?),
                "header" => {
                    let j: Json = map.next_value()?;
                    let name = plugin
                        .as_deref()
                        .ok_or_else(|| de::Error::custom(pick("'plugin' must stand before 'header'",
                            "«plugin» должен стоять до «header»")))?;
                    let mut codec = header_codec(name, encoding.as_deref(), &j)
                        .map_err(|e| de::Error::custom(format!("header: {e}")))?;
                    codec.format = format;
                    let rec = record_from_json(&codec, &j)
                        .map_err(|e| de::Error::custom(format!("header: {e}")))?;
                    self.codec = Some(codec);
                    header = Some(rec);
                }
                "entries" => {
                    if self.codec.is_none() {
                        return Err(de::Error::custom(pick("'header' must stand before 'entries'",
                            "«header» должен стоять до «entries»")));
                    }
                    entries = Some(map.next_value_seed(EntriesSeed(&mut *self))?);
                }
                _ => return Err(de::Error::custom(tr!("extra key '{k}' in the document",
                    "лишний ключ «{k}» в документе"))),
            }
        }
        Ok(Plugin {
            header: header.ok_or_else(|| de::Error::custom(pick("no 'header' (the TES4 record)",
                "нет «header» (запись TES4)")))?,
            entries: entries.unwrap_or_default(),
        })
    }
}

/// A codec from the header: masters from the MAST of the TES4 record, localization from its flags.
fn header_codec(name: &str, encoding: Option<&str>, j: &Json) -> Res<Codec<'static>> {
    let enc = match encoding {
        None => encoding_rs::WINDOWS_1252,
        Some(e) => encoding_rs::Encoding::for_label(e.as_bytes())
            .ok_or_else(|| tr!("unknown encoding '{e}'", "неизвестная кодировка «{e}»"))?,
    };
    let mut codec = Codec::new(Vec::new(), name, enc, false);
    let Json::Object(m) = j else {
        return Err(pick("expected the object of the TES4 record", "ждём объект записи TES4").into());
    };
    let h = header_from_json(&codec, m)?;
    let mut masters = Vec::new();
    if let Some(Json::Array(fs)) = m.get("fields") {
        for f in fs {
            if let Some(v) = f.get("MAST") {
                let b = match v.get("$raw") {
                    Some(r) => {
                        let mut b = crate::codec::unhex_json(r)?;
                        if b.last() == Some(&0) {
                            b.pop();
                        }
                        b
                    }
                    None => codec.str_from_json(v)?,
                };
                masters.push(String::from_utf8_lossy(&b).into_owned());
            }
        }
    }
    codec = Codec::new(masters, name, enc, h.flags.has(RecordFlags::LOCALIZED));
    Ok(codec)
}

struct EntriesSeed<'a, 'r>(&'a mut Reader<'r>);

impl<'de> DeserializeSeed<'de> for EntriesSeed<'_, '_> {
    type Value = Vec<Entry>;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        d: D,
    ) -> std::result::Result<Vec<Entry>, D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for EntriesSeed<'_, '_> {
    type Value = Vec<Entry>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(pick("an array of records and groups", "массив записей и групп"))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Vec<Entry>, A::Error> {
        let mut out = Vec::new();
        while let Some(e) = seq.next_element_seed(EntrySeed(&mut *self.0))? {
            out.push(e);
        }
        Ok(out)
    }
}

struct EntrySeed<'a, 'r>(&'a mut Reader<'r>);

impl<'de> DeserializeSeed<'de> for EntrySeed<'_, '_> {
    type Value = Entry;

    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> std::result::Result<Entry, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for EntrySeed<'_, '_> {
    type Value = Entry;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(pick("a record, a group or the path to the file of a record", "запись, группа или путь к файлу записи"))
    }

    fn visit_str<E: de::Error>(self, path: &str) -> std::result::Result<Entry, E> {
        let reader = self.0;
        let codec = reader.codec.as_ref().expect("кодек есть до entries");
        match reader.resolve.as_mut() {
            Some(r) => r(path, codec).map(Entry::Record).map_err(E::custom),
            None => Err(E::custom(tr!(
                "'{path}': the path to the file of a record is possible only in the plugin.json of a folder",
                    "«{path}»: путь к файлу записи бывает только в plugin.json папки"
            ))),
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Entry, A::Error> {
        let mut fields = Map::new();
        let mut children = None;
        while let Some(k) = map.next_key::<String>()? {
            if k == "entries" {
                children = Some(map.next_value_seed(EntriesSeed(&mut *self.0))?);
            } else {
                let v: Json = map.next_value()?;
                fields.insert(k, v);
            }
        }
        let codec = self.0.codec.as_ref().expect("кодек есть до entries");
        if fields.contains_key("group") {
            let header = group_header_from_json(codec, &fields).map_err(de::Error::custom)?;
            return Ok(Entry::Group(Group {
                header,
                entries: children.unwrap_or_default(),
            }));
        }
        if children.is_some() {
            return Err(de::Error::custom(
                pick("only a group has 'entries' (no 'group')", "«entries» бывает только у группы (нет «group»)"),
            ));
        }
        let j = Json::Object(fields);
        record_from_json(codec, &j)
            .map(Entry::Record)
            .map_err(|e| de::Error::custom(tr!("record {}: {e}", "запись {}: {e}", record_name(&j))))
    }
}

/// "WEAP Mod.esp:000D62", for messages.
pub(crate) fn record_name(j: &Json) -> String {
    let t = j.get("type").and_then(Json::as_str).unwrap_or("?");
    let id = match j.get("formId") {
        Some(Json::String(s)) => s.clone(),
        Some(x) => x.to_string(),
        None => "?".into(),
    };
    format!("{t} {id}")
}

/// Read a document; together with the plugin, the codec (masters, encoding) for the folder's files.
pub(crate) fn read_doc<'r>(
    r: impl std::io::Read,
    resolve: Option<&'r mut Resolve<'r>>,
) -> Result<(Plugin, Codec<'static>)> {
    let mut de = serde_json::Deserializer::from_reader(std::io::BufReader::new(r));
    let mut reader = Reader::new(resolve);
    let p = (&mut reader).deserialize(&mut de).map_err(Error::Json)?;
    de.end().map_err(Error::Json)?;
    let codec = reader.into_codec().expect("header прочитан");
    Ok((p, codec))
}
