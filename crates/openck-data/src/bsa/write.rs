//! Writing BSA v105. Layout as in Bethesda archives (docs/formats/bsa.md#запись): folders and files by
//! hash, data in record order, LZ4 frame with the smallest fitting block size.
//!
//! Untouched files can be carried over from another archive as raw bytes ([`Payload::Stored`]); then
//! repacking an archive without changes gives exactly the original file (same principle as for plugins, ADR-0006).
//! New files ([`Payload::Data`]) are compressed with liblz4 HC level 9, as Bethesda does ([`lz4`]).

use openck_lang::pick;
use std::collections::BTreeMap;
use std::io::Write;

use crate::bsa::{
    Archive, Error, Result, SIZE_COMPRESSION_TOGGLE, archive_flags, hash_file, hash_folder,
    normalize,
};

/// File data to write.
pub enum Payload<'a> {
    /// File contents. Compressed on write if the file is compressed.
    Data(Vec<u8>),
    /// The body as in the archive (after the embedded name): if compressed, u32 original size + LZ4 frame.
    /// Written as is; `read` is called on write and must return exactly `len` bytes.
    Stored {
        len: u32,
        compressed: bool,
        read: Box<dyn Fn() -> Result<Vec<u8>> + 'a>,
    },
}

struct NewFile<'a> {
    name: Vec<u8>,
    payload: Payload<'a>,
    /// Whether to compress (for `Data`); `None` means as the archive flag says.
    compress: Option<bool>,
}

struct NewFolder<'a> {
    name: Vec<u8>,
    /// The unknown field of a folder record: Bethesda sometimes leaves garbage there; kept when repacking.
    unknown: u32,
    files: BTreeMap<u64, NewFile<'a>>,
}

/// Archive builder.
pub struct ArchiveBuilder<'a> {
    pub archive_flags: u32,
    pub file_flags: u32,
    folders: BTreeMap<u64, NewFolder<'a>>,
}

/// Default archive flags for a content kind (as in vanilla).
pub mod presets {
    use super::archive_flags::*;
    /// Meshes, animations: names, compression, retain strings.
    pub const MESHES: u32 = DIRECTORY_NAMES | FILE_NAMES | COMPRESSED | 0x80;
    /// Textures: names, compression, embedded names.
    pub const TEXTURES: u32 = DIRECTORY_NAMES | FILE_NAMES | COMPRESSED | EMBED_NAMES;
    /// Sound, voice, interface, scripts: no compression.
    pub const UNCOMPRESSED: u32 = DIRECTORY_NAMES | FILE_NAMES;
}

/// Whether to compress a file by default: the game streams sound, so it is not compressed, as in the vanilla archives.
/// Archive.exe itself compresses every file of an archive, sound too (docs/formats/bsa.md).
pub fn should_compress(path: &[u8]) -> bool {
    let p = normalize(path);
    !(p.ends_with(b".wav") || p.ends_with(b".xwm") || p.ends_with(b".fuz"))
}

impl<'a> ArchiveBuilder<'a> {
    pub fn new(archive_flags: u32, file_flags: u32) -> Self {
        ArchiveBuilder {
            archive_flags,
            file_flags,
            folders: BTreeMap::new(),
        }
    }

    /// A builder with all files of archive `a` carried over as raw bytes (and all its fields);
    /// writing it without changes gives the original file.
    pub fn from_archive(a: &'a Archive) -> Result<Self> {
        let mut b = ArchiveBuilder::new(a.header.archive_flags, a.header.file_flags);
        for (fi, f) in a.folders.iter().enumerate() {
            for i in f.files.clone() {
                let path = a.path_of(i);
                b.insert(
                    &path,
                    Payload::Stored {
                        len: a.stored_body_len(i)?,
                        compressed: a.is_compressed(i),
                        read: Box::new(move || a.read_stored(i)),
                    },
                    None,
                )?;
            }
            if let Some(nf) = b.folders.get_mut(&f.hash) {
                nf.unknown = a.folder_unknown[fi];
            }
        }
        Ok(b)
    }

    /// Add a file (`folder\name`, case and `/` do not matter). Compression follows the archive flag and
    /// [`should_compress`].
    pub fn add(&mut self, path: &[u8], data: Vec<u8>) -> Result<()> {
        let compress =
            Some(self.archive_flags & archive_flags::COMPRESSED != 0 && should_compress(path));
        self.insert(path, Payload::Data(data), compress)
    }

    /// Add a file with an explicit compression choice.
    pub fn add_with(
        &mut self,
        path: &[u8],
        payload: Payload<'a>,
        compress: Option<bool>,
    ) -> Result<()> {
        self.insert(path, payload, compress)
    }

    /// Remove a file; `true` if it was there.
    pub fn remove(&mut self, path: &[u8]) -> bool {
        let Some((folder, name)) = split(path) else {
            return false;
        };
        let fh = hash_folder(&folder);
        let Some(f) = self.folders.get_mut(&fh) else {
            return false;
        };
        let removed = f.files.remove(&hash_file(&name)).is_some();
        if f.files.is_empty() {
            self.folders.remove(&fh);
        }
        removed
    }

    pub fn file_count(&self) -> usize {
        self.folders.values().map(|f| f.files.len()).sum()
    }

    fn insert(&mut self, path: &[u8], payload: Payload<'a>, compress: Option<bool>) -> Result<()> {
        let (folder, name) =
            split(path).ok_or(Error::BadPath(String::from_utf8_lossy(path).into_owned()))?;
        if folder.len() > 254 || name.len() > 254 || folder.len() + 1 + name.len() > 255 {
            return Err(Error::BadPath(String::from_utf8_lossy(path).into_owned()));
        }
        let fh = hash_folder(&folder);
        let f = self.folders.entry(fh).or_insert_with(|| NewFolder {
            name: folder.clone(),
            unknown: 0,
            files: BTreeMap::new(),
        });
        if f.name != folder {
            return Err(Error::HashCollision(
                String::from_utf8_lossy(&f.name).into_owned(),
                String::from_utf8_lossy(&folder).into_owned(),
            ));
        }
        let h = hash_file(&name);
        if let Some(old) = f.files.get(&h) {
            let p =
                |n: &[u8]| String::from_utf8_lossy(&[&folder[..], b"\\", n].concat()).into_owned();
            return Err(if old.name == name {
                Error::Duplicate(p(&name))
            } else {
                Error::HashCollision(p(&old.name), p(&name))
            });
        }
        f.files.insert(
            h,
            NewFile {
                name,
                payload,
                compress,
            },
        );
        Ok(())
    }

    /// Write the archive.
    pub fn write(&self, out: &mut impl Write) -> Result<()> {
        let af = self.archive_flags;
        let default_compressed = af & archive_flags::COMPRESSED != 0;
        let embed = af & archive_flags::EMBED_NAMES != 0;

        // Bodies of new files are prepared in advance: the directory needs their sizes.
        struct Prepared {
            body: Option<Vec<u8>>,
            len: u32,
            compressed: bool,
        }
        let mut prepared: Vec<Vec<Prepared>> = Vec::with_capacity(self.folders.len());
        for f in self.folders.values() {
            let mut v = Vec::with_capacity(f.files.len());
            for nf in f.files.values() {
                v.push(match &nf.payload {
                    Payload::Data(d) => {
                        let compressed = nf.compress.unwrap_or(default_compressed);
                        let body = if compressed { lz4(d)? } else { d.clone() };
                        Prepared {
                            len: u32::try_from(body.len()).map_err(|_| Error::TooLarge)?,
                            body: Some(body),
                            compressed,
                        }
                    }
                    Payload::Stored {
                        len, compressed, ..
                    } => Prepared {
                        body: None,
                        len: *len,
                        compressed: *compressed,
                    },
                });
            }
            prepared.push(v);
        }

        let folder_count = self.folders.len();
        let file_count = self.file_count();
        let total_folder_names: usize = self.folders.values().map(|f| f.name.len() + 1).sum();
        let total_file_names: usize = self
            .folders
            .values()
            .flat_map(|f| f.files.values())
            .map(|f| f.name.len() + 1)
            .sum();
        let records_end = 36 + 24 * folder_count;
        let blocks_len = total_folder_names + folder_count + 16 * file_count;
        let data_start = records_end + blocks_len + total_file_names;

        let mut head = Vec::with_capacity(data_start);
        head.extend_from_slice(b"BSA\0");
        for v in [
            105,
            36,
            af,
            folder_count as u32,
            file_count as u32,
            total_folder_names as u32,
            total_file_names as u32,
            self.file_flags,
        ] {
            head.extend_from_slice(&u32::to_le_bytes(v));
        }

        // Folder records: offset of the folder block + length of the file name block (as Bethesda does).
        let mut block_pos = records_end;
        for f in self.folders.values() {
            head.extend_from_slice(&hash_folder(&f.name).to_le_bytes());
            head.extend_from_slice(&(f.files.len() as u32).to_le_bytes());
            head.extend_from_slice(&f.unknown.to_le_bytes());
            head.extend_from_slice(&((block_pos + total_file_names) as u64).to_le_bytes());
            block_pos += 1 + f.name.len() + 1 + 16 * f.files.len();
        }

        // File blocks; data follows in the same order.
        let mut offset = data_start as u64;
        for (f, prep) in self.folders.values().zip(&prepared) {
            head.push((f.name.len() + 1) as u8);
            head.extend_from_slice(&f.name);
            head.push(0);
            for ((h, nf), p) in f.files.iter().zip(prep) {
                let name_len = if embed {
                    1 + f.name.len() + 1 + nf.name.len()
                } else {
                    0
                };
                let size = name_len as u64 + p.len as u64;
                if size > 0x3FFF_FFFF || offset > u32::MAX as u64 {
                    return Err(Error::TooLarge);
                }
                let toggle = if p.compressed != default_compressed {
                    SIZE_COMPRESSION_TOGGLE
                } else {
                    0
                };
                head.extend_from_slice(&h.to_le_bytes());
                head.extend_from_slice(&(size as u32 | toggle).to_le_bytes());
                head.extend_from_slice(&(offset as u32).to_le_bytes());
                offset += size;
            }
        }
        for f in self.folders.values() {
            for nf in f.files.values() {
                head.extend_from_slice(&nf.name);
                head.push(0);
            }
        }
        debug_assert_eq!(head.len(), data_start);
        out.write_all(&head)?;

        for (f, prep) in self.folders.values().zip(&prepared) {
            for (nf, p) in f.files.values().zip(prep) {
                if embed {
                    out.write_all(&[(f.name.len() + 1 + nf.name.len()) as u8])?;
                    out.write_all(&f.name)?;
                    out.write_all(b"\\")?;
                    out.write_all(&nf.name)?;
                }
                match (&p.body, &nf.payload) {
                    (Some(b), _) => out.write_all(b)?,
                    (None, Payload::Stored { read, len, .. }) => {
                        let b = read()?;
                        if b.len() != *len as usize {
                            return Err(Error::Corrupt(
                                pick("Payload::Stored returned a different number of bytes than declared",
                                    "Payload::Stored вернул не столько байт, сколько заявлено"),
                            ));
                        }
                        out.write_all(&b)?;
                    }
                    (None, Payload::Data(_)) => unreachable!(),
                }
            }
        }
        Ok(())
    }
}

/// `folder\name` → (folder, name), normalized.
fn split(path: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let p = normalize(path);
    let p = p.strip_prefix(b"\\").unwrap_or(&p).to_vec();
    let i = p.iter().rposition(|&b| b == b'\\')?;
    let (folder, name) = (p[..i].to_vec(), p[i + 1..].to_vec());
    (!folder.is_empty() && !name.is_empty()).then_some((folder, name))
}

/// LZ4 HC level used in Bethesda archives (verified: size matches within 0.1 %, some blocks are
/// byte-exact; the rest differ because of another liblz4 version — docs/formats/bsa.md#сжатие).
pub const LZ4_HC_LEVEL: u32 = 9;

/// u32 original size + LZ4 frame: HC level 9, independent blocks, no checksums, the smallest
/// block size that fits the file (as in Bethesda archives).
pub fn lz4(data: &[u8]) -> Result<Vec<u8>> {
    use lz4_sys::*;
    let block_size_id = match data.len() {
        n if n <= 64 << 10 => BlockSize::Max64KB,
        n if n <= 256 << 10 => BlockSize::Max256KB,
        n if n <= 1 << 20 => BlockSize::Max1MB,
        _ => BlockSize::Max4MB,
    };
    let prefs = LZ4FPreferences {
        frame_info: LZ4FFrameInfo {
            block_size_id,
            block_mode: BlockMode::Independent,
            content_checksum_flag: ContentChecksum::NoChecksum,
            frame_type: FrameType::Frame,
            content_size: 0,
            dict_id: 0,
            block_checksum_flag: BlockChecksum::NoBlockChecksum,
        },
        compression_level: LZ4_HC_LEVEL,
        auto_flush: 0,
        favor_dec_speed: 0,
        reserved: [0; 3],
    };
    let check = |code: usize| -> Result<usize> {
        // SAFETY: liblz4 error check functions do not touch memory.
        if unsafe { LZ4F_isError(code) } != 0 {
            let name = unsafe { std::ffi::CStr::from_ptr(LZ4F_getErrorName(code)) };
            return Err(Error::Io(std::io::Error::other(format!(
                "LZ4: {}",
                name.to_string_lossy()
            ))));
        }
        Ok(code)
    };
    // Frame header is up to 19 bytes; the rest of the bound comes from liblz4.
    let bound = 19 + unsafe { LZ4F_compressBound(data.len(), &prefs) };
    let mut out = vec![0u8; 4 + bound];
    out[..4].copy_from_slice(&(data.len() as u32).to_le_bytes());
    let mut ctx = LZ4FCompressionContext(std::ptr::null_mut());
    // SAFETY: the context is created and freed right here; all pointers stay within `out`/`data`,
    // the destination capacity is passed to every function.
    unsafe {
        check(LZ4F_createCompressionContext(&mut ctx, LZ4F_VERSION))?;
        let result = (|| -> Result<usize> {
            let mut n = 4;
            n += check(LZ4F_compressBegin(
                ctx,
                out[n..].as_mut_ptr(),
                out.len() - n,
                &prefs,
            ))?;
            n += check(LZ4F_compressUpdate(
                ctx,
                out[n..].as_mut_ptr(),
                out.len() - n,
                data.as_ptr(),
                data.len(),
                std::ptr::null(),
            ))?;
            n += check(LZ4F_compressEnd(
                ctx,
                out[n..].as_mut_ptr(),
                out.len() - n,
                std::ptr::null(),
            ))?;
            Ok(n)
        })();
        LZ4F_freeCompressionContext(ctx);
        out.truncate(result?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicates_collisions_and_bad_paths() {
        let mut b = ArchiveBuilder::new(presets::MESHES, 1);
        b.add(b"Meshes/Clutter/Cup.nif", vec![1]).unwrap();
        assert!(matches!(
            b.add(br"meshes\clutter\cup.nif", vec![2]),
            Err(Error::Duplicate(_))
        ));
        assert!(matches!(
            b.add(b"nofolder.nif", vec![]),
            Err(Error::BadPath(_))
        ));
        let long = [b"meshes/".as_slice(), &[b'a'; 250], b".nif"].concat();
        assert!(matches!(b.add(&long, vec![]), Err(Error::BadPath(_))));
        assert_eq!(b.file_count(), 1);
        assert!(b.remove(b"MESHES/clutter/cup.nif"));
        assert_eq!(b.file_count(), 0);
    }

    #[test]
    fn lz4_frame_header_like_bethesda() {
        // Independent blocks, no checksums (FLG 0x60), 64 KB block (BD 0x40) for a small file.
        let z = lz4(&[7u8; 1000]).unwrap();
        assert_eq!(&z[..4], &1000u32.to_le_bytes());
        assert_eq!(&z[4..10], &[0x04, 0x22, 0x4D, 0x18, 0x60, 0x40]);
        let z = lz4(&vec![0u8; 300 << 10]).unwrap();
        assert_eq!(z[9], 0x60); // 1 MB
    }

    #[test]
    fn sound_is_not_compressed() {
        assert!(!should_compress(b"sound/fx/a.WAV"));
        assert!(should_compress(b"meshes/a.nif"));
    }
}
