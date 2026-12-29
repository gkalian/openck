//! FUZ (lip + sound in one file) and the RIFF header of the sound (WAV, xWMA).

use crate::voice::Error;
use openck_lang::pick;

/// FUZ signature.
pub const FUZE: [u8; 4] = *b"FUZE";

/// FUZ: `char[4] "FUZE"`, `u32 version`, `u32 lip size`, lip, then the sound (xWMA) to the end of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fuz {
    pub version: u32,
    /// LIP data as is; empty means the response has no lip.
    pub lip: Vec<u8>,
    /// The sound as is (usually RIFF `XWMA`).
    pub audio: Vec<u8>,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

impl Fuz {
    pub fn new(lip: Vec<u8>, audio: Vec<u8>) -> Fuz {
        Fuz {
            version: 1,
            lip,
            audio,
        }
    }

    pub fn decode(b: &[u8]) -> Result<Fuz, Error> {
        if b.get(..4) != Some(&FUZE[..]) {
            return Err(Error::NotFuz);
        }
        let version = u32_at(b, 4).ok_or(Error::Eof(pick("FUZ header", "заголовок FUZ")))?;
        let size = u32_at(b, 8).ok_or(Error::Eof(pick("FUZ header", "заголовок FUZ")))? as usize;
        let lip = b.get(12..12 + size).ok_or(Error::Eof(pick("lip in the FUZ", "lip в FUZ")))?;
        Ok(Fuz {
            version,
            lip: lip.to_vec(),
            audio: b[12 + size..].to_vec(),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.lip.len() + self.audio.len());
        out.extend_from_slice(&FUZE);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&(self.lip.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.lip);
        out.extend_from_slice(&self.audio);
        out
    }
}

/// A RIFF container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiffKind {
    /// `WAVE` is a regular WAV.
    Wave,
    /// `XWMA` is xWMA (WMA in RIFF, `xwmaencode`).
    Xwma,
}

/// What is known about the sound from the RIFF header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audio {
    pub kind: RiffKind,
    /// `wFormatTag`: 1 — PCM, 0x161 — WMA v2, 0x162 — WMA Pro.
    pub format: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub bytes_per_sec: u32,
    pub block_align: u16,
    pub bits: u16,
    /// Size of the `data` chunk.
    pub data_len: u32,
    /// The last number of xWMA's `dpds`: how many PCM bytes the whole file gives.
    pub decoded_len: Option<u32>,
}

impl Audio {
    /// Parse RIFF: the `fmt ` and `data` chunks are needed.
    pub fn parse(b: &[u8]) -> Result<Audio, Error> {
        if b.get(..4) != Some(b"RIFF") {
            return Err(Error::NotRiff);
        }
        let kind = match b.get(8..12) {
            Some(b"WAVE") => RiffKind::Wave,
            Some(b"XWMA") => RiffKind::Xwma,
            _ => return Err(Error::NotRiff),
        };
        let mut fmt = None;
        let mut data_len = None;
        let mut decoded_len = None;
        let mut at = 12;
        while at + 8 <= b.len() {
            let id = &b[at..at + 4];
            let size = u32_at(b, at + 4).unwrap() as usize;
            let body = &b[at + 8..(at + 8 + size).min(b.len())];
            match id {
                b"fmt " => fmt = Some(body),
                b"data" => data_len = Some(size as u32),
                b"dpds" if body.len() >= 4 => decoded_len = u32_at(body, body.len() / 4 * 4 - 4),
                _ => {}
            }
            at += 8 + size + (size & 1);
        }
        let fmt = fmt.ok_or(Error::Eof(pick("fmt chunk", "чанк fmt")))?;
        let get16 = |o| u16_at(fmt, o).ok_or(Error::Eof(pick("fmt chunk", "чанк fmt")));
        let get32 = |o| u32_at(fmt, o).ok_or(Error::Eof(pick("fmt chunk", "чанк fmt")));
        Ok(Audio {
            kind,
            format: get16(0)?,
            channels: get16(2)?,
            sample_rate: get32(4)?,
            bytes_per_sec: get32(8)?,
            block_align: get16(12)?,
            bits: get16(14)?,
            data_len: data_len.ok_or(Error::Eof(pick("data chunk", "чанк data")))?,
            decoded_len,
        })
    }

    /// Duration in seconds. For xWMA from `dpds` (16-bit PCM), otherwise from bytes per second.
    pub fn seconds(&self) -> f64 {
        let pcm = self.sample_rate as f64 * self.channels as f64 * 2.0;
        match self.decoded_len {
            Some(d) if self.kind == RiffKind::Xwma && pcm > 0.0 => d as f64 / pcm,
            _ if self.bytes_per_sec > 0 => self.data_len as f64 / self.bytes_per_sec as f64,
            _ => 0.0,
        }
    }
}
