use std::io::{Read, Write};

use bytes::Bytes;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};

use crate::{Error, Field, FormId, Result, Sig, decode_fields, encode_fields};

/// Record header flags. The meaning of most bits depends on the type: docs/formats/record-flags.md.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct RecordFlags(pub u32);

impl RecordFlags {
    /// TES4: master.
    pub const ESM: u32 = 0x0000_0001;
    pub const DELETED: u32 = 0x0000_0020;
    /// TES4: localized (strings in .STRINGS).
    pub const LOCALIZED: u32 = 0x0000_0080;
    /// TES4: light plugin.
    pub const ESL: u32 = 0x0000_0200;
    pub const IGNORED: u32 = 0x0000_1000;
    pub const COMPRESSED: u32 = 0x0004_0000;

    pub fn has(self, mask: u32) -> bool {
        self.0 & mask != 0
    }

    pub fn set(&mut self, mask: u32, on: bool) {
        if on { self.0 |= mask } else { self.0 &= !mask }
    }
}

/// Record header without the size field (it is computed from the body on write).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RecordHeader {
    pub sig: Sig,
    pub flags: RecordFlags,
    pub form_id: FormId,
    /// Version control: timestamp.
    pub vc_stamp: u16,
    /// Version control: info.
    pub vc_info: u16,
    /// Record format version (44 in SSE).
    pub form_version: u16,
    /// The last 2 bytes of the header (usually 0).
    pub unknown: u16,
}

impl RecordHeader {
    pub fn new(sig: Sig, form_id: FormId) -> Self {
        RecordHeader {
            sig,
            flags: RecordFlags(0),
            form_id,
            vc_stamp: 0,
            vc_info: 0,
            form_version: 44,
            unknown: 0,
        }
    }

    /// Parse 24 bytes. Returns the header and the declared data size.
    pub(crate) fn parse(b: &[u8]) -> (Self, u32) {
        let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let u16_at = |o: usize| u16::from_le_bytes(b[o..o + 2].try_into().unwrap());
        let h = RecordHeader {
            sig: Sig(b[0..4].try_into().unwrap()),
            flags: RecordFlags(u32_at(8)),
            form_id: FormId(u32_at(12)),
            vc_stamp: u16_at(16),
            vc_info: u16_at(18),
            form_version: u16_at(20),
            unknown: u16_at(22),
        };
        (h, u32_at(4))
    }

    pub(crate) fn write(&self, data_size: u32, out: &mut Vec<u8>) {
        out.extend_from_slice(self.sig.as_bytes());
        out.extend_from_slice(&data_size.to_le_bytes());
        out.extend_from_slice(&self.flags.0.to_le_bytes());
        out.extend_from_slice(&self.form_id.0.to_le_bytes());
        out.extend_from_slice(&self.vc_stamp.to_le_bytes());
        out.extend_from_slice(&self.vc_info.to_le_bytes());
        out.extend_from_slice(&self.form_version.to_le_bytes());
        out.extend_from_slice(&self.unknown.to_le_bytes());
    }
}

/// Record body.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Body {
    /// Bytes as on disk (compressed if the header has COMPRESSED). Written back unchanged.
    Raw(Bytes),
    /// Subrecords set by a program. Encoded on write and compressed if COMPRESSED is set.
    Fields(Vec<Field>),
}

/// A record (a form or TES4).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Record {
    pub header: RecordHeader,
    body: Body,
}

impl Record {
    /// A new record with subrecords (considered changed).
    pub fn new(header: RecordHeader, fields: Vec<Field>) -> Self {
        Record {
            header,
            body: Body::Fields(fields),
        }
    }

    /// A record from the original body bytes (as on disk).
    pub fn from_raw(header: RecordHeader, raw: Bytes) -> Self {
        Record {
            header,
            body: Body::Raw(raw),
        }
    }

    pub fn sig(&self) -> Sig {
        self.header.sig
    }

    pub fn form_id(&self) -> FormId {
        self.header.form_id
    }

    pub fn body(&self) -> &Body {
        &self.body
    }

    /// Whether the body changed after reading (the header is compared a level up if needed).
    pub fn is_body_modified(&self) -> bool {
        matches!(self.body, Body::Fields(_))
    }

    pub fn is_compressed(&self) -> bool {
        self.header.flags.has(RecordFlags::COMPRESSED)
    }

    /// The decompressed body (for uncompressed `Raw`, without copying).
    pub fn decompressed(&self) -> Result<Bytes> {
        match &self.body {
            Body::Fields(f) => {
                let mut v = Vec::new();
                encode_fields(f, &mut v);
                Ok(v.into())
            }
            Body::Raw(raw) if !self.is_compressed() => Ok(raw.clone()),
            Body::Raw(raw) => decompress(self.header.sig, self.header.form_id, raw),
        }
    }

    /// The record's subrecords.
    pub fn fields(&self) -> Result<Vec<Field>> {
        match &self.body {
            Body::Fields(f) => Ok(f.clone()),
            Body::Raw(_) => decode_fields(&self.decompressed()?),
        }
    }

    /// Replace the subrecords. The record will then be encoded anew on save.
    pub fn set_fields(&mut self, fields: Vec<Field>) {
        self.body = Body::Fields(fields);
    }

    /// Write the record (header + body) to `out`.
    pub fn write(&self, out: &mut Vec<u8>) {
        match &self.body {
            Body::Raw(raw) => {
                self.header.write(raw.len() as u32, out);
                out.extend_from_slice(raw);
            }
            Body::Fields(fields) => {
                let mut plain = Vec::new();
                encode_fields(fields, &mut plain);
                let body = if self.is_compressed() {
                    compress(&plain)
                } else {
                    plain
                };
                self.header.write(body.len() as u32, out);
                out.extend_from_slice(&body);
            }
        }
    }

    /// Record size on disk including the header (encodes the body for `Fields`).
    pub fn encoded_len(&self) -> usize {
        if let Body::Raw(raw) = &self.body {
            return crate::HEADER_LEN + raw.len();
        }
        let mut v = Vec::new();
        self.write(&mut v);
        v.len()
    }
}

fn decompress(sig: Sig, form_id: FormId, raw: &Bytes) -> Result<Bytes> {
    if raw.len() < 4 {
        return Err(Error::UnexpectedEof {
            offset: 0,
            need: 4,
            have: raw.len(),
        });
    }
    let expected = u32::from_le_bytes(raw[0..4].try_into().unwrap());
    // zlib compresses at most 1032 times: a declared size beyond that is not trusted, and the excess is not
    // decompressed.
    let mut out = Vec::with_capacity((expected as usize).min(raw.len().saturating_mul(1032)));
    ZlibDecoder::new(&raw[4..])
        .take(expected as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|source| Error::Decompress {
            sig,
            form_id: form_id.0,
            source,
        })?;
    if out.len() != expected as usize {
        return Err(Error::DecompressedSize {
            sig,
            form_id: form_id.0,
            expected,
            got: out.len(),
        });
    }
    Ok(out.into())
}

/// Body compression: u32 original size + zlib. Stock zlib at level 9 gives exactly the CK bytes
/// (verified on all compressed records of the test files, docs/formats/plugin.md#сжатие).
fn compress(plain: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(plain.len() / 2 + 8);
    out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    let mut enc = ZlibEncoder::new(out, Compression::best());
    enc.write_all(plain).expect("запись в Vec не падает");
    enc.finish().expect("запись в Vec не падает")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Field> {
        vec![
            Field::new(Sig::new(b"EDID"), b"IronSword\0".to_vec()),
            Field::new(Sig::new(b"DATA"), vec![1, 2, 3, 4]),
        ]
    }

    #[test]
    fn compressed_record_roundtrip() {
        let mut h = RecordHeader::new(Sig::new(b"NPC_"), FormId(0x0100_0800));
        h.flags.set(RecordFlags::COMPRESSED, true);
        let rec = Record::new(h, sample());
        let mut buf = Vec::new();
        rec.write(&mut buf);
        let (h2, size) = RecordHeader::parse(&buf[..24]);
        assert_eq!(h2, h);
        assert_eq!(size as usize, buf.len() - 24);
        let raw = Record::from_raw(h2, Bytes::copy_from_slice(&buf[24..]));
        assert_eq!(raw.fields().unwrap(), sample());
        // an untouched raw record is written with the same bytes
        let mut again = Vec::new();
        raw.write(&mut again);
        assert_eq!(again, buf);
    }

    #[test]
    fn bad_decompressed_size_is_error() {
        let mut h = RecordHeader::new(Sig::new(b"CELL"), FormId(1));
        h.flags.set(RecordFlags::COMPRESSED, true);
        let mut body = compress(b"EDID\x01\x00\x00");
        body[0] = 99;
        let rec = Record::from_raw(h, body.into());
        assert!(matches!(
            rec.fields(),
            Err(Error::DecompressedSize { expected: 99, .. })
        ));
    }
}
