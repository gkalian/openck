use bytes::Bytes;
use openck_lang::{pick, tr};

use crate::{Error, Result, Sig, error::need};

/// A subrecord: signature + data. The header (6 bytes) and `XXXX` for large data are an encoding
/// detail and are not in the model.
#[derive(Clone, PartialEq, Eq)]
pub struct Field {
    pub sig: Sig,
    pub data: Bytes,
}

impl Field {
    pub fn new(sig: Sig, data: impl Into<Bytes>) -> Self {
        Field {
            sig,
            data: data.into(),
        }
    }
}

impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", tr!("{} ({} bytes)", "{} ({} байт)", self.sig, self.data.len()))
    }
}

/// Parsing a decompressed record body into subrecords.
///
/// `XXXX` (u32 size of the next subrecord) is absorbed: the next subrecord takes its size from
/// it, and its own size field is ignored (it is 0 in Bethesda files).
pub fn decode_fields(body: &Bytes) -> Result<Vec<Field>> {
    let mut out = Vec::new();
    let mut p = 0usize;
    let mut big: Option<usize> = None;
    while p < body.len() {
        need(body, p, 6)?;
        let sig = Sig(body[p..p + 4].try_into().unwrap());
        let small = u16::from_le_bytes([body[p + 4], body[p + 5]]) as usize;
        p += 6;
        if sig == Sig::XXXX {
            if small != 4 {
                return Err(Error::BadField {
                    offset: p - 6,
                    message: pick("XXXX whose size is not 4", "XXXX с размером не 4"),
                });
            }
            need(body, p, 4)?;
            big = Some(u32::from_le_bytes(body[p..p + 4].try_into().unwrap()) as usize);
            p += 4;
            continue;
        }
        let len = big.take().unwrap_or(small);
        need(body, p, len)?;
        out.push(Field {
            sig,
            data: body.slice(p..p + len),
        });
        p += len;
    }
    if big.is_some() {
        return Err(Error::BadField {
            offset: p,
            message: pick("XXXX at the end of the record without a subrecord", "XXXX в конце записи без подзаписи"),
        });
    }
    Ok(out)
}

/// Encoding subrecords into a record body (uncompressed). Data longer than 65535 bytes is written via
/// `XXXX` + a subrecord with size 0, as the CK does.
pub fn encode_fields(fields: &[Field], out: &mut Vec<u8>) {
    for f in fields {
        let len = f.data.len();
        if len > u16::MAX as usize {
            out.extend_from_slice(Sig::XXXX.as_bytes());
            out.extend_from_slice(&4u16.to_le_bytes());
            out.extend_from_slice(&(len as u32).to_le_bytes());
            out.extend_from_slice(f.sig.as_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        } else {
            out.extend_from_slice(f.sig.as_bytes());
            out.extend_from_slice(&(len as u16).to_le_bytes());
        }
        out.extend_from_slice(&f.data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_and_big_fields_roundtrip() {
        let fields = vec![
            Field::new(Sig::new(b"EDID"), b"Test\0".to_vec()),
            Field::new(Sig::new(b"NVNM"), vec![7u8; 70_000]),
            Field::new(Sig::new(b"DATA"), Vec::<u8>::new()),
        ];
        let mut buf = Vec::new();
        encode_fields(&fields, &mut buf);
        assert_eq!(buf.len(), 6 + 5 + 10 + 6 + 70_000 + 6);
        assert_eq!(&buf[11..15], b"XXXX");
        let back = decode_fields(&Bytes::from(buf)).unwrap();
        assert_eq!(back, fields);
    }

    #[test]
    fn truncated_field_is_error() {
        let body = Bytes::from_static(b"EDID\x05\x00Te");
        assert!(matches!(
            decode_fields(&body),
            Err(Error::UnexpectedEof { .. })
        ));
    }
}
