//! Values inside a subrecord: parsing and encoding by [`ValueDef`].

use openck_defs::{ArrayCount, IntType, StringDef, ValueDef};
use openck_lang::pick;

use crate::callbacks::{self, Frame, Rec};
use crate::{Context, Error, Result};

/// A field value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// An integer of any size (u64 is stored as bits in an i64). A FormID is an integer too (u32).
    Int(i64),
    /// f32 as is (bits are kept, including NaN).
    Float(f32),
    /// String bytes in the plugin's encoding, without the trailing zero and the length prefix.
    Str(Vec<u8>),
    /// A localized string ID (an lstring in a localized plugin).
    LStringId(u32),
    /// Unstructured bytes.
    Bytes(Vec<u8>),
    /// Structure fields in schema order (an optional tail may be missing).
    Struct(Vec<Value>),
    /// Array elements (the counter prefix is not stored: it equals the length).
    Array(Vec<Value>),
    /// The chosen union variant and its value.
    Union(u16, Box<Value>),
    /// An empty value (a marker).
    Empty,
}

/// Why a subrecord stayed as bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RawReason {
    /// Less data than the schema requires.
    Short,
    /// Bytes left over after parsing.
    Trailing,
    /// The value parsed, but encodes to different bytes.
    Mismatch,
    /// An xEdit callback is needed that has not been translated yet.
    Callback(&'static str),
    /// A callback needs a record type by FormID, but no lookup was passed (`Options::lookup`).
    NoFormLookup,
    /// An array counter at a path the model cannot follow yet (outside the subrecord).
    CountPath(&'static str),
}

/// The value, if parsing consumes all the bytes and encoding gives the same ones.
pub(crate) fn decode_exact(
    def: &ValueDef,
    data: &[u8],
    rec: &Rec,
) -> std::result::Result<Value, RawReason> {
    let mut rest = data;
    let v = decode_in(def, &mut rest, rec, None, data.len())?;
    if !rest.is_empty() {
        return Err(RawReason::Trailing);
    }
    let mut again = Vec::with_capacity(data.len());
    encode_value(def, &v, &rec.ctx, &mut again).map_err(|_| RawReason::Mismatch)?;
    if again == data {
        Ok(v)
    } else {
        Err(RawReason::Mismatch)
    }
}

/// Read a value from the start of `data` (advances the slice). Callbacks see only the fields of the value itself:
/// there are no record subrecords around.
pub fn decode_value(
    def: &ValueDef,
    data: &mut &[u8],
    ctx: &Context,
) -> std::result::Result<Value, RawReason> {
    let size = data.len();
    decode_in(def, data, &Rec::bare(*ctx), None, size)
}

/// The same with the record around the value.
pub(crate) fn decode_start(def: &ValueDef, mut data: &[u8], rec: &Rec) -> std::result::Result<Value, RawReason> {
    let size = data.len();
    decode_in(def, &mut data, rec, None, size)
}

fn take<'a>(data: &mut &'a [u8], n: usize) -> std::result::Result<&'a [u8], RawReason> {
    if data.len() < n {
        return Err(RawReason::Short);
    }
    let (a, b) = data.split_at(n);
    *data = b;
    Ok(a)
}

fn read_uint(data: &mut &[u8], n: usize) -> std::result::Result<u64, RawReason> {
    let b = take(data, n)?;
    let mut buf = [0u8; 8];
    buf[..n].copy_from_slice(b);
    Ok(u64::from_le_bytes(buf))
}

/// `frame` is the structure the value lies in (for callbacks); `sub_size` is the data size of the whole
/// subrecord (for `wbRecordSizeDecider`).
fn decode_in(
    def: &ValueDef,
    data: &mut &[u8],
    rec: &Rec,
    frame: Option<&Frame>,
    sub_size: usize,
) -> std::result::Result<Value, RawReason> {
    let ctx = &rec.ctx;
    Ok(match def {
        ValueDef::Int(d) => {
            let n = d.ty.size();
            let mut v = read_uint(data, n)? as i64;
            if d.ty.signed() && n < 8 {
                let shift = 64 - 8 * n as u32;
                v = (v << shift) >> shift;
            }
            Value::Int(v)
        }
        ValueDef::Float(_) => Value::Float(f32::from_le_bytes(take(data, 4)?.try_into().unwrap())),
        ValueDef::String(StringDef {
            prefix: p @ 1.., ..
        }) => {
            let n = read_uint(data, *p as usize)? as usize;
            Value::Str(take(data, n)?.to_vec())
        }
        ValueDef::String(StringDef { size: 0, .. }) => zstring(data),
        ValueDef::String(StringDef { size, .. }) => {
            Value::Str(take(data, *size as usize)?.to_vec())
        }
        ValueDef::LString(_) if ctx.localized => Value::LStringId(read_uint(data, 4)? as u32),
        ValueDef::LString(_) => zstring(data),
        ValueDef::Bytes(d) if d.size == 0 => Value::Bytes(std::mem::take(data).to_vec()),
        ValueDef::Bytes(d) => Value::Bytes(take(data, d.size as usize)?.to_vec()),
        ValueDef::Empty(_) => Value::Empty,
        ValueDef::Struct(d) => {
            let mut v = Vec::with_capacity(d.fields.len());
            for (i, f) in d.fields.iter().enumerate() {
                if data.is_empty() && i >= d.optional_from as usize {
                    break;
                }
                let here = Frame {
                    defs: d.fields,
                    vals: &v,
                    up: frame,
                };
                let x = decode_in(f, data, rec, Some(&here), sub_size)?;
                v.push(x);
            }
            Value::Struct(v)
        }
        ValueDef::Array(d) => {
            let count = match d.count {
                ArrayCount::Rest => None,
                ArrayCount::Fixed(n) => Some(n as usize),
                ArrayCount::Prefix(b) => Some(read_uint(data, b as usize)? as usize),
                ArrayCount::Callback(c) => Some(callbacks::array_count(c, rec, frame)?),
                ArrayCount::Path(p) => Some(callbacks::count_from_path(p, rec, frame)?),
            };
            let mut v = Vec::new();
            match count {
                Some(n) => {
                    for _ in 0..n {
                        v.push(decode_in(d.element, data, rec, frame, sub_size)?);
                    }
                }
                None => {
                    while !data.is_empty() {
                        let before = data.len();
                        v.push(decode_in(d.element, data, rec, frame, sub_size)?);
                        if data.len() == before {
                            // A zero-size element makes "up to the end" undefined.
                            return Err(RawReason::Mismatch);
                        }
                    }
                }
            }
            Value::Array(v)
        }
        ValueDef::Union(d) => {
            let i = callbacks::value_union(d.decider, rec, frame, data, sub_size)?;
            let variant = d.variants.get(i).ok_or(RawReason::Mismatch)?;
            Value::Union(
                i as u16,
                Box::new(decode_in(variant, data, rec, frame, sub_size)?),
            )
        }
    })
}

/// A string up to a zero byte (the zero is consumed). Without a zero, everything to the end; encoding will add a zero,
/// and the subrecord will stay as bytes.
fn zstring(data: &mut &[u8]) -> Value {
    match data.iter().position(|&c| c == 0) {
        Some(e) => {
            let s = data[..e].to_vec();
            *data = &data[e + 1..];
            Value::Str(s)
        }
        None => Value::Str(std::mem::take(data).to_vec()),
    }
}

fn bad(def: &ValueDef, v: &Value, expected: &'static str) -> Error {
    Error::BadValue {
        field: def.name(),
        value: v.clone(),
        expected,
    }
}

fn write_uint(out: &mut Vec<u8>, x: u64, n: usize) {
    out.extend_from_slice(&x.to_le_bytes()[..n]);
}

fn fits(x: u64, n: usize) -> bool {
    n >= 8 || x < (1u64 << (8 * n))
}

/// Write a value by schema.
pub fn encode_value(def: &ValueDef, v: &Value, ctx: &Context, out: &mut Vec<u8>) -> Result<()> {
    match (def, v) {
        (ValueDef::Int(d), Value::Int(x)) => {
            let ok = match d.ty {
                IntType::U8 => (0..=u8::MAX as i64).contains(x),
                IntType::S8 => (i8::MIN as i64..=i8::MAX as i64).contains(x),
                IntType::U16 => (0..=u16::MAX as i64).contains(x),
                IntType::S16 => (i16::MIN as i64..=i16::MAX as i64).contains(x),
                IntType::U32 => (0..=u32::MAX as i64).contains(x),
                IntType::S32 => (i32::MIN as i64..=i32::MAX as i64).contains(x),
                IntType::U64 | IntType::S64 => true,
            };
            if !ok {
                return Err(bad(def, v, pick("an integer outside the range of the type", "целое вне диапазона типа")));
            }
            write_uint(out, *x as u64, d.ty.size());
        }
        (ValueDef::Float(_), Value::Float(x)) => out.extend_from_slice(&x.to_le_bytes()),
        (
            ValueDef::String(StringDef {
                prefix: p @ 1.., ..
            }),
            Value::Str(s),
        ) => {
            let n = *p as usize;
            if !fits(s.len() as u64, n) {
                return Err(bad(def, v, pick("a string longer than its prefix", "строка длиннее префикса")));
            }
            write_uint(out, s.len() as u64, n);
            out.extend_from_slice(s);
        }
        (ValueDef::String(StringDef { size: 0, .. }), Value::Str(s)) => {
            zstring_out(def, v, s, out)?
        }
        (ValueDef::String(StringDef { size, .. }), Value::Str(s)) => {
            if s.len() != *size as usize {
                return Err(bad(def, v, pick("a string of fixed length", "строка фиксированной длины")));
            }
            out.extend_from_slice(s);
        }
        (ValueDef::LString(_), Value::LStringId(id)) if ctx.localized => {
            out.extend_from_slice(&id.to_le_bytes())
        }
        (ValueDef::LString(_), Value::Str(s)) if !ctx.localized => zstring_out(def, v, s, out)?,
        (ValueDef::LString(_), _) => {
            return Err(bad(
                def,
                v,
                pick("lstring: an ID in a localized plugin, a string in a non-localized one",
                    "lstring: ID в локализованном плагине, строка — в нелокализованном"),
            ));
        }
        (ValueDef::Bytes(d), Value::Bytes(b)) => {
            if d.size != 0 && b.len() != d.size as usize {
                return Err(bad(def, v, pick("bytes of fixed size", "байты фиксированного размера")));
            }
            out.extend_from_slice(b);
        }
        (ValueDef::Empty(_), Value::Empty) => {}
        (ValueDef::Struct(d), Value::Struct(fs))
            if fs.len() <= d.fields.len() && fs.len() >= d.optional_from as usize =>
        {
            for (fd, fv) in d.fields.iter().zip(fs) {
                encode_value(fd, fv, ctx, out)?;
            }
        }
        (ValueDef::Array(d), Value::Array(items)) => {
            match d.count {
                ArrayCount::Rest | ArrayCount::Callback(_) | ArrayCount::Path(_) => {}
                ArrayCount::Fixed(n) => {
                    if items.len() != n as usize {
                        return Err(bad(def, v, pick("an array of fixed length", "массив фиксированной длины")));
                    }
                }
                ArrayCount::Prefix(b) => {
                    if !fits(items.len() as u64, b as usize) {
                        return Err(bad(def, v, pick("more elements than the counter can hold",
                            "элементов больше, чем вмещает счётчик")));
                    }
                    write_uint(out, items.len() as u64, b as usize);
                }
            }
            for it in items {
                encode_value(d.element, it, ctx, out)?;
            }
        }
        (ValueDef::Union(d), Value::Union(i, inner)) => match d.variants.get(*i as usize) {
            Some(vd) => encode_value(vd, inner, ctx, out)?,
            None => return Err(bad(def, v, pick("the number of a union variant", "номер варианта union"))),
        },
        (ValueDef::Int(_), _) => return Err(bad(def, v, pick("an integer", "целое"))),
        (ValueDef::Float(_), _) => return Err(bad(def, v, "float")),
        (ValueDef::String(_), _) => return Err(bad(def, v, pick("a string", "строка"))),
        (ValueDef::Bytes(_), _) => return Err(bad(def, v, pick("bytes", "байты"))),
        (ValueDef::Empty(_), _) => return Err(bad(def, v, pick("an empty value", "пустое значение"))),
        (ValueDef::Struct(_), _) => return Err(bad(def, v, pick("a structure with the fields of the schema",
            "структура с полями по схеме"))),
        (ValueDef::Array(_), _) => return Err(bad(def, v, pick("an array", "массив"))),
        (ValueDef::Union(_), _) => return Err(bad(def, v, "union")),
    }
    Ok(())
}

fn zstring_out(def: &ValueDef, v: &Value, s: &[u8], out: &mut Vec<u8>) -> Result<()> {
    if s.contains(&0) {
        return Err(bad(def, v, pick("a string without zero bytes", "строка без нулевых байт")));
    }
    out.extend_from_slice(s);
    out.push(0);
    Ok(())
}
