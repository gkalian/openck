//! Decoding a DDS level to RGBA8. BCn blocks via `bcdec_rs` (a bcdec port, MIT); uncompressed ones via masks.
//!
//! For previews: BC4 as grayscale, BC5 (normal maps) with X and Y in R and G and Z reconstructed into B,
//! BC6H (HDR) clamped to 0..1. sRGB is not converted: bytes as in the texture.

use crate::dds::{Dds, Error, Format, Result};

/// An RGBA8 image, rows top to bottom.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image {}×{}", self.width, self.height)
    }
}

impl Image {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        self.rgba[i..i + 4].try_into().unwrap()
    }
}

impl Dds {
    /// Number of faces (6 for a cubemap, × array size).
    pub fn faces(&self) -> u32 {
        (if self.cubemap { 6 } else { 1 }) * self.array_size
    }

    /// Decode mip `mip` of face `face`. `file` is the whole DDS file.
    pub fn decode(&self, file: &[u8], face: u32, mip: u32) -> Result<Image> {
        if face >= self.faces() || mip >= self.mip_count {
            return Err(Error::NoLevel {
                face,
                mip,
                mips: self.mip_count,
                faces: self.faces(),
            });
        }
        let (off, size) = self.levels()[(face * self.mip_count + mip) as usize];
        let data = file.get(off..off + size).ok_or(Error::DataTruncated {
            need: off + size,
            have: file.len(),
        })?;
        let (w, h) = ((self.width >> mip).max(1), (self.height >> mip).max(1));
        let mut img = Image {
            width: w,
            height: h,
            rgba: vec![0; w as usize * h as usize * 4],
        };
        match self.format.block_bytes() {
            Some(bb) => self.decode_blocks(data, bb, &mut img),
            None => self.decode_plain(data, &mut img),
        }
        Ok(img)
    }

    fn decode_blocks(&self, data: &[u8], bb: usize, img: &mut Image) {
        let (bw, bh) = (img.width.div_ceil(4), img.height.div_ceil(4));
        let mut px = [0u8; 64];
        for by in 0..bh {
            for bx in 0..bw {
                let i = (by * bw + bx) as usize * bb;
                self.block(&data[i..i + bb], &mut px);
                for y in 0..4 {
                    for x in 0..4 {
                        let (ix, iy) = (bx * 4 + x, by * 4 + y);
                        if ix < img.width && iy < img.height {
                            let d = ((iy * img.width + ix) * 4) as usize;
                            let s = ((y * 4 + x) * 4) as usize;
                            img.rgba[d..d + 4].copy_from_slice(&px[s..s + 4]);
                        }
                    }
                }
            }
        }
    }

    /// One 4×4 block → RGBA8 (row stride 16 bytes).
    fn block(&self, b: &[u8], out: &mut [u8; 64]) {
        match self.format {
            Format::Bc1 => bcdec_rs::bc1(b, out, 16),
            Format::Bc2 => bcdec_rs::bc2(b, out, 16),
            Format::Bc3 => bcdec_rs::bc3(b, out, 16),
            Format::Bc7 => bcdec_rs::bc7(b, out, 16),
            Format::Bc4 => {
                let mut r = [0u8; 16];
                bcdec_rs::bc4(b, &mut r, 4, self.signed);
                for (i, v) in r.iter().enumerate() {
                    out[i * 4..i * 4 + 4].copy_from_slice(&[*v, *v, *v, 255]);
                }
            }
            Format::Bc5 => {
                let mut rg = [0u8; 32];
                bcdec_rs::bc5(b, &mut rg, 8, self.signed);
                for i in 0..16 {
                    let (x, y) = (rg[i * 2], rg[i * 2 + 1]);
                    let (fx, fy) = (x as f32 / 127.5 - 1.0, y as f32 / 127.5 - 1.0);
                    let z = (1.0 - fx * fx - fy * fy).max(0.0).sqrt();
                    let z = ((z + 1.0) * 127.5).round() as u8;
                    out[i * 4..i * 4 + 4].copy_from_slice(&[x, y, z, 255]);
                }
            }
            Format::Bc6h => {
                let mut f = [0f32; 48];
                bcdec_rs::bc6h_float(b, &mut f, 12, self.signed);
                for i in 0..16 {
                    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                    out[i * 4..i * 4 + 4].copy_from_slice(&[
                        c(f[i * 3]),
                        c(f[i * 3 + 1]),
                        c(f[i * 3 + 2]),
                        255,
                    ]);
                }
            }
            Format::Uncompressed { .. } => unreachable!(),
        }
    }

    fn decode_plain(&self, data: &[u8], img: &mut Image) {
        let Format::Uncompressed { bits } = self.format else {
            unreachable!()
        };
        let bpp = bits.div_ceil(8) as usize;
        let row = (img.width as usize * bits as usize).div_ceil(8);
        let [mr, mg, mb, ma] = self.masks;
        // Without masks (old files): 32 bits is BGRA, 24 is BGR, 8 is luminance.
        let [mr, mg, mb, ma] = if mr | mg | mb | ma == 0 {
            match bpp {
                4 => [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000],
                3 => [0xFF_0000, 0xFF00, 0xFF, 0],
                _ => [0xFF, 0, 0, 0],
            }
        } else {
            [mr, mg, mb, ma]
        };
        let only_alpha = self.pf_flags & 0x2 != 0 && mr | mg | mb == 0;
        let grey = mg == 0 && mb == 0 && !only_alpha;
        for y in 0..img.height as usize {
            for x in 0..img.width as usize {
                let p = y * row + x * bpp;
                // When the bit count is not a multiple of 8, a row is shorter than whole pixels: the tail may be
                // missing.
                let mut v = 0u32;
                for (k, b) in data.iter().skip(p).take(bpp.min(4)).enumerate() {
                    v |= u32::from(*b) << (8 * k);
                }
                let px = if only_alpha {
                    [255, 255, 255, channel(v, ma)]
                } else if grey {
                    let l = channel(v, mr);
                    [l, l, l, if ma == 0 { 255 } else { channel(v, ma) }]
                } else {
                    [
                        channel(v, mr),
                        channel(v, mg),
                        channel(v, mb),
                        if ma == 0 { 255 } else { channel(v, ma) },
                    ]
                };
                let d = (y * img.width as usize + x) * 4;
                img.rgba[d..d + 4].copy_from_slice(&px);
            }
        }
    }
}

/// Channel value by mask, stretched to 0..255.
fn channel(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    let x = (v & mask) >> shift;
    ((x as u64 * 255 + max as u64 / 2) / max as u64) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(fourcc: &[u8; 4], w: u32, h: u32, bits: u32, masks: [u32; 4], pf: u32) -> Vec<u8> {
        let mut b = vec![0u8; 128];
        b[..4].copy_from_slice(b"DDS ");
        let mut put = |o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put(4, 124);
        put(12, h);
        put(16, w);
        put(28, 1);
        put(76, 32);
        put(80, pf);
        put(88, bits);
        for (i, m) in masks.iter().enumerate() {
            put(92 + i * 4, *m);
        }
        b[84..88].copy_from_slice(fourcc);
        b
    }

    #[test]
    fn bc1_solid_and_cropped() {
        // 2×2: one block; both endpoint colors are pure red (565: 0xF800).
        let mut f = header(b"DXT1", 2, 2, 0, [0; 4], 0x4);
        f.extend_from_slice(&[0x00, 0xF8, 0x00, 0xF8, 0, 0, 0, 0]);
        let d = Dds::parse(&f).unwrap();
        let img = d.decode(&f, 0, 0).unwrap();
        assert_eq!((img.width, img.height, img.rgba.len()), (2, 2, 16));
        assert_eq!(img.pixel(1, 1), [255, 0, 0, 255]);
    }

    #[test]
    fn uncompressed_bgra_and_rgb565() {
        let mut f = header(
            &[0; 4],
            1,
            1,
            32,
            [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000],
            0x41,
        );
        f.extend_from_slice(&[10, 20, 30, 40]); // B G R A
        let d = Dds::parse(&f).unwrap();
        assert_eq!(d.decode(&f, 0, 0).unwrap().pixel(0, 0), [30, 20, 10, 40]);

        let mut f = header(&[0; 4], 1, 1, 16, [0xF800, 0x07E0, 0x001F, 0], 0x40);
        f.extend_from_slice(&0xF81Fu16.to_le_bytes()); // red + blue
        let d = Dds::parse(&f).unwrap();
        assert_eq!(d.decode(&f, 0, 0).unwrap().pixel(0, 0), [255, 0, 255, 255]);
    }

    #[test]
    fn missing_level_and_short_data() {
        let mut f = header(b"DXT1", 4, 4, 0, [0; 4], 0x4);
        let d = Dds::parse(&f).unwrap();
        assert!(matches!(d.decode(&f, 0, 1), Err(Error::NoLevel { .. })));
        assert!(matches!(
            d.decode(&f, 0, 0),
            Err(Error::DataTruncated { .. })
        ));
        f.extend_from_slice(&[0; 8]);
        assert!(d.decode(&f, 0, 0).is_ok());
    }
}
