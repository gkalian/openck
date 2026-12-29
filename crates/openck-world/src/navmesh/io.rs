//! Reading and writing little-endian fields.

use openck_lang::tr;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{}", tr!("{what}: the data ended at byte {at}", "{what}: данные кончились на байте {at}"))]
pub struct Eof {
    pub what: &'static str,
    pub at: usize,
}

pub struct Reader<'a> {
    pub b: &'a [u8],
    pub at: usize,
    pub what: &'static str,
}

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8], what: &'static str) -> Self {
        Reader { b, at: 0, what }
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], Eof> {
        let s = self.b.get(self.at..self.at + n).ok_or(Eof {
            what: self.what,
            at: self.at,
        })?;
        self.at += n;
        Ok(s)
    }

    pub fn u8(&mut self) -> Result<u8, Eof> {
        Ok(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, Eof> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }

    pub fn i16(&mut self) -> Result<i16, Eof> {
        Ok(i16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }

    pub fn u32(&mut self) -> Result<u32, Eof> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    pub fn f32(&mut self) -> Result<f32, Eof> {
        Ok(f32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    pub fn vec3(&mut self) -> Result<[f32; 3], Eof> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }

    /// A u32 counter with a check that this many elements of size `size` fit at all.
    pub fn count(&mut self, size: usize) -> Result<usize, Eof> {
        let n = self.u32()? as usize;
        if n.saturating_mul(size) > self.b.len() - self.at {
            return Err(Eof {
                what: self.what,
                at: self.at,
            });
        }
        Ok(n)
    }

    pub fn rest(&mut self) -> &'a [u8] {
        let s = &self.b[self.at..];
        self.at = self.b.len();
        s
    }
}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn vec3(&mut self, v: [f32; 3]) {
        for x in v {
            self.f32(x);
        }
    }
    pub fn count(&mut self, n: usize) {
        self.u32(n as u32);
    }
}
