//! A take of a voice before it is packed: WAV of any usual kind → 16-bit mono, as the voice of the game is
//! (docs/formats/audio-lip.md#форматы).

use openck_lang::pick;

use crate::voice::{Audio, Error, RiffKind};

/// The sample rate of the game's voice.
pub const VOICE_RATE: u32 = 44_100;

/// 16-bit mono sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pcm {
    pub rate: u32,
    pub samples: Vec<i16>,
}

fn chunk<'a>(b: &'a [u8], id: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 12;
    while let Some(head) = b.get(at..at + 8) {
        let size = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        if head[..4] == id[..] {
            // A program that was stopped leaves a size larger than the file.
            return Some(&b[at + 8..at.saturating_add(8).saturating_add(size).min(b.len())]);
        }
        at = at.checked_add(8)?.checked_add(size)?.checked_add(size & 1)?;
    }
    None
}

impl Pcm {
    /// Read WAV: 8, 16, 24 and 32 bits or float; the channels are mixed into one.
    pub fn from_wav(b: &[u8]) -> Result<Pcm, Error> {
        let a = Audio::parse(b)?;
        let unknown = Err(Error::Kind(pick("a WAV with PCM or float samples is needed", "нужен WAV с отсчётами PCM или float")));
        if a.kind != RiffKind::Wave || a.sample_rate == 0 || a.channels == 0 {
            return unknown;
        }
        let fmt = chunk(b, b"fmt ").unwrap_or_default();
        // WAVE_FORMAT_EXTENSIBLE keeps the format at the start of its GUID.
        let format = match a.format {
            0xFFFE => fmt.get(24..26).map_or(0, |x| u16::from_le_bytes([x[0], x[1]])),
            f => f,
        };
        let one: fn(&[u8]) -> f32 = match (format, a.bits) {
            (1, 8) => |x| (f32::from(x[0]) - 128.0) / 128.0,
            (1, 16) => |x| f32::from(i16::from_le_bytes([x[0], x[1]])) / 32768.0,
            (1, 24) => |x| (i32::from_le_bytes([0, x[0], x[1], x[2]]) >> 8) as f32 / 8_388_608.0,
            (1, 32) => |x| i32::from_le_bytes([x[0], x[1], x[2], x[3]]) as f32 / 2_147_483_648.0,
            (3, 32) => |x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]),
            _ => return unknown,
        };
        let (size, channels) = (usize::from(a.bits / 8), usize::from(a.channels));
        let data = chunk(b, b"data").unwrap_or_default();
        let samples = data
            .chunks_exact(size * channels)
            .map(|f| {
                let sum: f32 = f.chunks_exact(size).map(one).sum();
                (sum / channels as f32 * 32768.0).round().clamp(-32768.0, 32767.0) as i16
            })
            .collect();
        Ok(Pcm { rate: a.sample_rate, samples })
    }

    pub fn to_wav(&self) -> Vec<u8> {
        let size = (self.samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + size as usize);
        out.extend(b"RIFF");
        out.extend((36 + size).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(self.rate.to_le_bytes());
        out.extend((self.rate * 2).to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend(size.to_le_bytes());
        out.extend(self.samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }

    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.rate.max(1))
    }

    /// The loudest sample, from 0 to 1.
    pub fn peak(&self) -> f32 {
        peak(&self.samples)
    }

    /// The same sound at another rate. Going down, each sample is the mean of those it stands for: else the high tones
    /// that do not fit come back as noise.
    pub fn at_rate(&self, rate: u32) -> Pcm {
        if rate == self.rate || self.samples.is_empty() || self.rate == 0 || rate == 0 {
            return Pcm { rate, samples: self.samples.clone() };
        }
        let step = f64::from(self.rate) / f64::from(rate);
        let n = (self.samples.len() as f64 / step).round().max(1.0) as usize;
        let last = self.samples.len() - 1;
        let samples = (0..n)
            .map(|i| {
                let at = i as f64 * step;
                if step > 1.0 {
                    let (from, to) = (at as usize, ((at + step).ceil() as usize).min(last + 1));
                    let part = &self.samples[from.min(last)..to.max(from.min(last) + 1)];
                    return (part.iter().map(|s| f64::from(*s)).sum::<f64>() / part.len() as f64).round() as i16;
                }
                let k = (at as usize).min(last);
                let (a, b) = (f64::from(self.samples[k]), f64::from(self.samples[(k + 1).min(last)]));
                (a + (b - a) * (at - k as f64)).round() as i16
            })
            .collect();
        Pcm { rate, samples }
    }

    /// Without the silence at both ends: what is quieter than a fiftieth of the loudest place. A tenth of a second is left
    /// before the voice and a fifth after it.
    pub fn trimmed(&self) -> Pcm {
        let floor = (f32::from(self.samples.iter().map(|s| s.saturating_abs()).max().unwrap_or(0)) / 50.0) as i16;
        let loud = |s: &i16| s.saturating_abs() > floor;
        let (Some(from), Some(to)) = (self.samples.iter().position(loud), self.samples.iter().rposition(loud)) else { return self.clone() };
        let from = from.saturating_sub(self.rate as usize / 10);
        let to = (to + 1 + self.rate as usize / 5).min(self.samples.len());
        Pcm { rate: self.rate, samples: self.samples[from..to].to_vec() }
    }
}

/// The loudest of the samples, from 0 to 1.
pub fn peak(samples: &[i16]) -> f32 {
    samples.iter().map(|s| f32::from(*s).abs()).fold(0.0, f32::max) / 32768.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(format: u16, bits: u16, channels: u16, data: &[u8]) -> Vec<u8> {
        let block = channels * bits / 8;
        let mut fmt = [format, channels].map(u16::to_le_bytes).concat();
        fmt.extend(8000u32.to_le_bytes());
        fmt.extend((8000 * u32::from(block)).to_le_bytes());
        fmt.extend([block, bits].map(u16::to_le_bytes).concat());
        if format == 0xFFFE {
            fmt.extend([22u16, bits].map(u16::to_le_bytes).concat());
            fmt.extend(4u32.to_le_bytes());
            fmt.extend(3u16.to_le_bytes());
            fmt.extend([0; 14]);
        }
        let body = [&b"WAVEfmt "[..], &(fmt.len() as u32).to_le_bytes(), &fmt, b"LIST", &2u32.to_le_bytes(), b"ab", b"data", &(data.len() as u32).to_le_bytes(), data].concat();
        [&b"RIFF"[..], &(body.len() as u32).to_le_bytes(), &body].concat()
    }

    #[test]
    fn every_kind_of_wav() {
        let read = |w: Vec<u8>| Pcm::from_wav(&w).unwrap().samples;
        assert_eq!(read(wav(1, 8, 1, &[128, 255, 0])), [0, 32512, -32768]);
        assert_eq!(read(wav(1, 16, 1, &[0, 0x40, 0, 0x80])), [16384, -32768]);
        // Two channels are one: the mean.
        assert_eq!(read(wav(1, 16, 2, &[0, 0x40, 0, 0])), [8192]);
        assert_eq!(read(wav(1, 24, 1, &[0, 0, 0x40, 0, 0, 0x80])), [16384, -32768]);
        assert_eq!(read(wav(1, 32, 1, &0x4000_0000u32.to_le_bytes())), [16384]);
        // A float past its bounds does not wrap round.
        let float = [0.5f32, -2.0].map(f32::to_le_bytes).concat();
        assert_eq!(read(wav(3, 32, 1, &float)), [16384, -32768]);
        assert_eq!(read(wav(0xFFFE, 32, 1, &float)), [16384, -32768]);
        assert!(Pcm::from_wav(&wav(1, 12, 1, &[0; 4])).is_err() && Pcm::from_wav(&wav(0x55, 16, 1, &[0; 4])).is_err());
        assert!(Pcm::from_wav(b"RIFF").is_err() && Pcm::from_wav(&wav(1, 16, 0, &[0; 4])).is_err());
    }

    #[test]
    fn written_and_read_back() {
        let p = Pcm { rate: VOICE_RATE, samples: vec![1, -2, 300] };
        let w = p.to_wav();
        assert_eq!(Pcm::from_wav(&w).unwrap(), p);
        let a = Audio::parse(&w).unwrap();
        assert_eq!((a.kind, a.format, a.channels, a.bits, a.data_len), (RiffKind::Wave, 1, 1, 16, 6));
        // The size of the last chunk is larger than the file.
        let mut torn = w.clone();
        torn[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Pcm::from_wav(&torn).unwrap(), p);
    }

    #[test]
    fn another_rate() {
        let p = Pcm { rate: 4, samples: vec![0, 100, 200, 300] };
        assert_eq!(p.at_rate(8).samples, [0, 50, 100, 150, 200, 250, 300, 300]);
        assert_eq!(p.at_rate(2).samples, [50, 250]);
        assert_eq!(p.at_rate(4), p);
        assert_eq!(Pcm { rate: 4, samples: vec![] }.at_rate(8).samples, Vec::<i16>::new());
        let long = Pcm { rate: 48_000, samples: vec![7; 48_000] };
        assert_eq!((long.at_rate(VOICE_RATE).samples.len(), long.at_rate(VOICE_RATE).samples[44_000]), (44_100, 7));
    }

    #[test]
    fn silence_is_cut() {
        let mut samples = vec![3; 1000];
        samples.extend([5000; 100]);
        samples.extend([-3; 1000]);
        let t = Pcm { rate: 1000, samples }.trimmed();
        assert_eq!(t.samples.len(), 100 + 100 + 200);
        assert_eq!((t.samples[99], t.samples[100], t.samples[199], t.samples[200]), (3, 5000, 5000, -3));
        let quiet = Pcm { rate: 1000, samples: vec![0; 50] };
        assert_eq!(quiet.trimmed(), quiet);
        assert!((t.peak() - 5000.0 / 32768.0).abs() < 1e-6);
    }
}
