//! File paths inside NIF: textures in blocks and file names in the string table.
//!
//! A texture in a block is a string with a `u32` length, for all kinds of shaders, particles and NiSourceTexture. So
//! paths are looked up directly in the block bytes without parsing the block itself: this also finds those that
//! [`crate::nif::parse_block`] does not parse (sky, water, particles).

use crate::nif::Nif;

/// No path is longer: Windows would not open it.
const MAX_PATH: usize = 260;

/// A texture path in a block.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PathRef {
    pub block: usize,
    /// Offset of the length field in the block data.
    pub offset: usize,
    /// Bytes as in the file.
    pub path: Vec<u8>,
}

fn has_extension(s: &[u8], ext: &[u8]) -> bool {
    s.len() > ext.len() && s[s.len() - ext.len()..].eq_ignore_ascii_case(ext)
}

fn scan(data: &[u8], mut f: impl FnMut(usize, &[u8])) {
    let mut p = 0;
    while p + 4 < data.len() {
        let n = u32::from_le_bytes(data[p..p + 4].try_into().unwrap()) as usize;
        if (5..=MAX_PATH).contains(&n)
            && let Some(s) = data.get(p + 4..p + 4 + n)
            && has_extension(s.strip_suffix(b"\0").unwrap_or(s), b".dds")
            && s.strip_suffix(b"\0").unwrap_or(s).iter().all(|c| *c >= 0x20)
        {
            f(p, s);
            p += 4 + n;
        } else {
            p += 1;
        }
    }
}

impl Nif {
    /// Texture paths (`.dds`) in all blocks, in file order, with repeats.
    pub fn texture_refs(&self) -> Vec<PathRef> {
        let mut out = Vec::new();
        for (block, b) in self.blocks.iter().enumerate() {
            scan(&b.data, |offset, path| {
                out.push(PathRef {
                    block,
                    offset,
                    path: path.to_vec(),
                })
            });
        }
        out
    }

    /// Header strings with extension `ext` (`.hkx` is a behavior graph, `.tri` body morphs).
    pub fn file_strings(&self, ext: &str) -> impl Iterator<Item = &[u8]> {
        self.header
            .strings
            .iter()
            .map(Vec::as_slice)
            .filter(move |s| has_extension(s, ext.as_bytes()))
    }

    /// Replace texture paths: `f` gets a path and returns a new one (`None` means keep it). Other block bytes
    /// do not change. Returns the number of replacements.
    pub fn replace_texture_paths(&mut self, mut f: impl FnMut(&[u8]) -> Option<Vec<u8>>) -> usize {
        let mut count = 0;
        for b in &mut self.blocks {
            let mut edits = Vec::new();
            scan(&b.data, |offset, old| {
                if let Some(new) = f(old).filter(|n| n != old) {
                    edits.push((offset, old.len(), new));
                }
            });
            count += edits.len();
            // From the end, so offsets ahead do not shift.
            for (offset, len, new) in edits.into_iter().rev() {
                let mut bytes = (new.len() as u32).to_le_bytes().to_vec();
                bytes.extend_from_slice(&new);
                b.data.splice(offset..offset + 4 + len, bytes);
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nif::{BS_VERSION_SSE, Block, Header, USER_VERSION_SSE, VERSION_SSE};

    fn nif(data: Vec<u8>) -> Nif {
        Nif {
            header: Header {
                header_string: b"Gamebryo File Format, Version 20.2.0.7".to_vec(),
                version: VERSION_SSE,
                endian: 1,
                user_version: USER_VERSION_SSE,
                bs_version: BS_VERSION_SSE,
                author: vec![0],
                process_script: vec![0],
                export_script: vec![0],
                block_types: vec!["BSShaderTextureSet".into()],
                block_type_index: vec![0],
                strings: vec![b"a\\b.hkx".to_vec()],
                max_string_length: 7,
                groups: vec![],
            },
            blocks: vec![Block {
                type_name: "BSShaderTextureSet".into(),
                data,
            }],
            roots: vec![0],
        }
    }

    fn sized(s: &[u8]) -> Vec<u8> {
        [&(s.len() as u32).to_le_bytes()[..], s].concat()
    }

    #[test]
    fn find_and_replace() {
        let mut data = 3u32.to_le_bytes().to_vec();
        data.extend(sized(b"textures\\a.dds"));
        data.extend(sized(b""));
        data.extend(sized(b"TEXTURES\\b_n.DDS"));
        data.extend([1, 2, 3]);
        let mut n = nif(data);
        let refs = n.texture_refs();
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[1].path, b"TEXTURES\\b_n.DDS");
        assert_eq!(n.file_strings(".hkx").count(), 1);
        let before = n.to_bytes();
        assert_eq!(n.replace_texture_paths(|p| Some(p.to_vec())), 0);
        assert_eq!(n.to_bytes(), before);
        let grow = |p: &[u8]| Some([b"textures\\long\\", &p[9..]].concat());
        assert_eq!(n.replace_texture_paths(grow), 2);
        let n = Nif::parse(&n.to_bytes()).unwrap();
        let got: Vec<_> = n.texture_refs().into_iter().map(|r| r.path).collect();
        assert_eq!(got, [b"textures\\long\\a.dds".to_vec(), b"textures\\long\\b_n.DDS".to_vec()]);
        assert!(n.blocks[0].data.ends_with(&[1, 2, 3]));
    }

    /// Found by fuzzing: a non-ASCII type name gave different bytes when written back.
    #[test]
    fn non_ascii_type_is_error() {
        let mut b = nif(vec![1, 2, 3]).to_bytes();
        let at = b.windows(8).position(|w| w == b"BSShader").unwrap();
        b[at] = 0xDF;
        assert!(matches!(Nif::parse(&b), Err(crate::nif::Error::BadTypeName(_))));
    }
}
