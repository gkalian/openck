//! DDS: header, format, mip layout — docs/formats/textures.md. The renderer uploads BCn to the
//! GPU as is; CPU decoding to RGBA8 (previews, icons, checks) is [`Dds::decode`].

mod decode;

use openck_lang::tr;
pub use decode::Image;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("the sizes or the number of levels in the DDS header are impossible",
        "размеры или число уровней в заголовке DDS невозможны"))]
    BadHeader,
    #[error("{}", tr!("not a DDS", "не DDS"))]
    NotDds,
    #[error("{}", tr!("the file is shorter than its header", "файл короче заголовка"))]
    Truncated,
    #[error("{}", tr!("no level {mip} of face {face}: the file has {mips} mips and {faces} faces",
        "уровня {mip} грани {face} нет: в файле {mips} мипов, {faces} граней"))]
    NoLevel {
        face: u32,
        mip: u32,
        mips: u32,
        faces: u32,
    },
    #[error("{}", tr!("less data than the level needs: {need} bytes are needed, the file has {have}",
        "данных меньше, чем нужно уровню: надо до {need} байт, в файле {have}"))]
    DataTruncated { need: usize, have: usize },
    #[error("{}", tr!("unsupported format: FourCC {fourcc:?}, DXGI {dxgi}, bitcount {bits}",
        "неподдерживаемый формат: FourCC {fourcc:?}, DXGI {dxgi}, bitcount {bits}"))]
    UnsupportedFormat {
        fourcc: [u8; 4],
        dxgi: u32,
        bits: u32,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Pixel format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Bc1,
    Bc2,
    Bc3,
    Bc4,
    Bc5,
    Bc6h,
    Bc7,
    /// Uncompressed, `bits` per pixel (masks in [`Dds::masks`]).
    Uncompressed {
        bits: u32,
    },
}

impl Format {
    /// Bytes per 4×4 block for BCn.
    pub fn block_bytes(self) -> Option<usize> {
        match self {
            Format::Bc1 | Format::Bc4 => Some(8),
            Format::Bc2 | Format::Bc3 | Format::Bc5 | Format::Bc6h | Format::Bc7 => Some(16),
            Format::Uncompressed { .. } => None,
        }
    }

    /// Size of one mip level.
    pub fn level_size(self, w: u32, h: u32) -> usize {
        let (w, h) = (w.max(1) as usize, h.max(1) as usize);
        match self.block_bytes() {
            Some(bb) => w.div_ceil(4) * h.div_ceil(4) * bb,
            None => {
                let Format::Uncompressed { bits } = self else {
                    unreachable!()
                };
                (w * bits as usize).div_ceil(8) * h
            }
        }
    }
}

const MAX_SIZE: u32 = 32_768;
const DDSCAPS2_CUBEMAP: u32 = 0x200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dds {
    pub width: u32,
    pub height: u32,
    pub mip_count: u32,
    pub format: Format,
    /// DXGI code from the DX10 header (0 if there is none).
    pub dxgi: u32,
    /// sRGB variant of the format (DX10 only).
    pub srgb: bool,
    /// Signed variant of BC4/BC5/BC6H (SNORM, SF16).
    pub signed: bool,
    /// Header pixel format flags (for uncompressed: 0x1 has alpha, 0x2 alpha only, 0x20000 luminance).
    pub pf_flags: u32,
    pub cubemap: bool,
    pub array_size: u32,
    /// RGBA masks for uncompressed formats.
    pub masks: [u32; 4],
    /// Offset of the start of pixel data in the file.
    pub data_offset: usize,
}

impl Dds {
    pub fn parse(b: &[u8]) -> Result<Dds> {
        if !b.starts_with(b"DDS ") {
            return Err(Error::NotDds);
        }
        if b.len() < 128 {
            return Err(Error::Truncated);
        }
        let u = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let height = u(12);
        let width = u(16);
        let mip_count = u(28).max(1);
        // D3D11 cannot do more; without a limit a broken header gives billions of levels.
        if width > MAX_SIZE || height > MAX_SIZE || mip_count > 32 {
            return Err(Error::BadHeader);
        }
        let pf_flags = u(80);
        let fourcc: [u8; 4] = b[84..88].try_into().unwrap();
        let bits = u(88);
        let masks = [u(92), u(96), u(100), u(104)];
        let caps2 = u(112);
        let mut cubemap = caps2 & DDSCAPS2_CUBEMAP != 0;
        let (mut dxgi, mut srgb, mut array_size, mut data_offset) = (0, false, 1, 128);
        let mut signed = matches!(&fourcc, b"BC4S" | b"BC5S");
        let mut masks = masks;
        let format = if pf_flags & 0x4 != 0 {
            match &fourcc {
                b"DXT1" => Format::Bc1,
                b"DXT2" | b"DXT3" => Format::Bc2,
                b"DXT4" | b"DXT5" => Format::Bc3,
                b"ATI1" | b"BC4U" | b"BC4S" => Format::Bc4,
                b"ATI2" | b"BC5U" | b"BC5S" => Format::Bc5,
                b"DX10" => {
                    if b.len() < 148 {
                        return Err(Error::Truncated);
                    }
                    dxgi = u(128);
                    cubemap |= u(136) & 0x4 != 0;
                    array_size = u(140).max(1);
                    if array_size > 2048 {
                        return Err(Error::BadHeader);
                    }
                    data_offset = 148;
                    let (f, s) =
                        from_dxgi(dxgi).ok_or(Error::UnsupportedFormat { fourcc, dxgi, bits })?;
                    srgb = s;
                    signed = matches!(dxgi, 81 | 84 | 96);
                    if let Some(m) = dxgi_masks(dxgi) {
                        masks = m;
                    }
                    f
                }
                _ => return Err(Error::UnsupportedFormat { fourcc, dxgi, bits }),
            }
        } else if bits != 0 && bits <= 128 {
            Format::Uncompressed { bits }
        } else {
            return Err(Error::UnsupportedFormat { fourcc, dxgi, bits });
        };
        Ok(Dds {
            width,
            height,
            mip_count,
            format,
            dxgi,
            srgb,
            signed,
            pf_flags,
            cubemap,
            array_size,
            masks,
            data_offset,
        })
    }

    /// Offsets and sizes of all mip levels (for a cubemap/array, face after face).
    pub fn levels(&self) -> Vec<(usize, usize)> {
        let faces = if self.cubemap { 6 } else { 1 } * self.array_size as usize;
        let mut out = Vec::new();
        let mut off = self.data_offset;
        for _ in 0..faces {
            for m in 0..self.mip_count {
                let sz = self.format.level_size(self.width >> m, self.height >> m);
                out.push((off, sz));
                off += sz;
            }
        }
        out
    }

    /// Expected file size from the header.
    pub fn expected_len(&self) -> usize {
        self.levels()
            .last()
            .map(|&(o, s)| o + s)
            .unwrap_or(self.data_offset)
    }
}

/// Channel masks of uncompressed DXGI formats (the DX10 header does not have them).
fn dxgi_masks(d: u32) -> Option<[u32; 4]> {
    Some(match d {
        28 | 29 => [0xFF, 0xFF00, 0xFF_0000, 0xFF00_0000],
        87 | 91 => [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000],
        88 | 93 => [0xFF_0000, 0xFF00, 0xFF, 0],
        61 => [0xFF, 0, 0, 0],
        _ => return None,
    })
}

fn from_dxgi(d: u32) -> Option<(Format, bool)> {
    Some(match d {
        71 => (Format::Bc1, false),
        72 => (Format::Bc1, true),
        74 => (Format::Bc2, false),
        75 => (Format::Bc2, true),
        77 => (Format::Bc3, false),
        78 => (Format::Bc3, true),
        80 | 81 => (Format::Bc4, false),
        83 | 84 => (Format::Bc5, false),
        95 | 96 => (Format::Bc6h, false),
        98 => (Format::Bc7, false),
        99 => (Format::Bc7, true),
        28 | 87 | 88 => (Format::Uncompressed { bits: 32 }, false),
        29 | 91 | 93 => (Format::Uncompressed { bits: 32 }, true),
        61 => (Format::Uncompressed { bits: 8 }, false),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_sizes() {
        assert_eq!(Format::Bc1.level_size(256, 256), 64 * 64 * 8);
        assert_eq!(Format::Bc3.level_size(1, 1), 16);
        assert_eq!(Format::Bc7.level_size(6, 2), 2 * 16);
        assert_eq!(Format::Uncompressed { bits: 32 }.level_size(3, 2), 24);
    }

    /// Found by fuzzing: impossible sizes and a bit count not a multiple of 8.
    #[test]
    fn broken_headers() {
        let make = |w: u32, mips: u32, bits: u32| {
            let mut b = vec![0u8; 128];
            b[..4].copy_from_slice(b"DDS ");
            b[12..16].copy_from_slice(&4u32.to_le_bytes());
            b[16..20].copy_from_slice(&w.to_le_bytes());
            b[28..32].copy_from_slice(&mips.to_le_bytes());
            b[88..92].copy_from_slice(&bits.to_le_bytes());
            b
        };
        assert!(Dds::parse(&make(u32::MAX, 1, 32)).is_err());
        assert!(Dds::parse(&make(4, u32::MAX, 32)).is_err());
        let mut b = make(4, 1, 9);
        b.extend([0; 20]);
        let d = Dds::parse(&b).unwrap();
        assert!(d.decode(&b, 0, 0).is_ok());
    }
}
