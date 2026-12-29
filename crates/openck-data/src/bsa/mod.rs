//! BSA v105 archives (Skyrim SE): reading the directory and files, name hash, writing ([`ArchiveBuilder`]).
//!
//! Format and checks: docs/formats/bsa.md. Version 104 (Skyrim LE) is deliberately unsupported
//! (docs/decisions/0003-target-sse-ae.md).

mod hash;
mod write;

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

pub use hash::{hash_file, hash_folder, normalize};
use openck_lang::{pick, tr};
pub use write::{ArchiveBuilder, Payload, lz4, presets, should_compress};

/// Archive flags (header offset 12).
pub mod archive_flags {
    pub const DIRECTORY_NAMES: u32 = 0x1;
    pub const FILE_NAMES: u32 = 0x2;
    pub const COMPRESSED: u32 = 0x4;
    pub const XBOX: u32 = 0x40;
    pub const EMBED_NAMES: u32 = 0x100;
}

/// A bit in the file size that inverts "compressed" relative to the archive flag.
pub const SIZE_COMPRESSION_TOGGLE: u32 = 0x4000_0000;
const SIZE_MASK: u32 = 0x3FFF_FFFF;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("input/output: {_0}", "ввод-вывод: {_0}"))]
    Io(#[from] std::io::Error),
    #[error("{}", tr!("not a BSA (signature {_0:?})", "это не BSA (сигнатура {_0:?})"))]
    NotBsa([u8; 4]),
    #[error(
        "{}", tr!("BSA version {_0} is not supported: Skyrim SE (105) is needed. An LE archive (104) has to be repacked",
            "версия BSA {_0} не поддерживается: нужен Skyrim SE (105). Архив LE (104) нужно переупаковать")
    )]
    UnsupportedVersion(u32),
    #[error("{}", tr!("Xbox 360 archives (big-endian) are not supported", "архив Xbox 360 (big-endian) не поддерживается"))]
    Xbox,
    #[error("{}", tr!("archives without names of files or folders are not supported (archive flags {_0:#x})",
        "архив без имён файлов/папок не поддерживается (archive flags {_0:#x})"))]
    NoNames(u32),
    #[error("{}", tr!("damaged directory: {_0}", "повреждённый каталог: {_0}"))]
    Corrupt(&'static str),
    #[error("{}", tr!("{path}: {got} bytes unpacked, {expected} declared",
        "{path}: распаковано {got} байт, заявлено {expected}"))]
    BadSize {
        path: String,
        expected: u32,
        got: usize,
    },
    #[error("{}", tr!("bad path for an archive: '{_0}' (needed: 'folder/name', up to 255 characters)",
        "плохой путь для архива: «{_0}» (нужно «папка/имя», до 255 символов)"))]
    BadPath(String),
    #[error("{}", tr!("the file is already in the archive: {_0}", "файл уже есть в архиве: {_0}"))]
    Duplicate(String),
    #[error("{}", tr!("the hashes of '{_0}' and '{_1}' are the same: they cannot be in one archive",
        "совпали хэши «{_0}» и «{_1}» — в одном архиве их хранить нельзя"))]
    HashCollision(String, String),
    #[error("{}", tr!("the archive is over 4 GB or a file is over 1 GB: the BSA format does not allow it",
        "архив больше 4 ГБ или файл больше 1 ГБ — формат BSA такого не допускает"))]
    TooLarge,
    #[error("{}", tr!("{path}: LZ4 error: {source}", "{path}: ошибка LZ4: {source}"))]
    Lz4 {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Archive header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: u32,
    pub archive_flags: u32,
    pub folder_count: u32,
    pub file_count: u32,
    pub total_folder_name_length: u32,
    pub total_file_name_length: u32,
    /// Content type (meshes/textures/…); the game does not check it, kept as is.
    pub file_flags: u32,
}

/// Archive folder.
#[derive(Clone, Debug)]
pub struct Folder {
    pub hash: u64,
    /// Name as in the archive (lowercase, `\`), cp1252 bytes.
    pub name: Vec<u8>,
    /// Indices of this folder's files in [`Archive::files`].
    pub files: std::ops::Range<usize>,
}

/// Archive file.
#[derive(Clone, Debug)]
pub struct FileEntry {
    pub hash: u64,
    pub folder: usize,
    /// File name (without the folder), cp1252 bytes.
    pub name: Vec<u8>,
    /// The size field as on disk (with the [`SIZE_COMPRESSION_TOGGLE`] bit).
    pub raw_size: u32,
    pub offset: u32,
}

impl FileEntry {
    /// Size of the data in the archive (compressed, with prefixes).
    pub fn stored_size(&self) -> u32 {
        self.raw_size & SIZE_MASK
    }
}

/// An open archive. The directory is in memory, data is read on demand.
pub struct Archive {
    pub header: Header,
    pub folders: Vec<Folder>,
    pub files: Vec<FileEntry>,
    /// The unknown field of folder records (Bethesda sometimes leaves garbage there; kept for byte-exact repacking).
    pub folder_unknown: Vec<u32>,
    index: HashMap<Vec<u8>, usize>,
    file: Mutex<File>,
    /// Archive file size: nothing declared in the directory can exceed it.
    len: u64,
}

/// A buffer of `n` bytes from a file of size `len`. A broken size must not allocate gigabytes.
fn buffer(n: u64, len: u64) -> Result<Vec<u8>> {
    if n > len {
        return Err(Error::Corrupt(pick("the declared size is larger than the file", "заявленный размер больше файла")));
    }
    Ok(vec![0; n as usize])
}

impl Archive {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut f = File::open(path)?;
        let len = f.metadata()?.len();
        let mut h = [0u8; 36];
        f.read_exact(&mut h)?;
        let u = |o: usize| u32::from_le_bytes(h[o..o + 4].try_into().unwrap());
        let sig: [u8; 4] = h[0..4].try_into().unwrap();
        if &sig != b"BSA\0" {
            return Err(Error::NotBsa(sig));
        }
        let header = Header {
            version: u(4),
            archive_flags: u(12),
            folder_count: u(16),
            file_count: u(20),
            total_folder_name_length: u(24),
            total_file_name_length: u(28),
            file_flags: u(32),
        };
        if header.version != 105 {
            return Err(Error::UnsupportedVersion(header.version));
        }
        let af = header.archive_flags;
        if af & archive_flags::XBOX != 0 {
            return Err(Error::Xbox);
        }
        if af & archive_flags::DIRECTORY_NAMES == 0 || af & archive_flags::FILE_NAMES == 0 {
            return Err(Error::NoNames(af));
        }
        let folder_offset = u(8) as u64;
        f.seek(SeekFrom::Start(folder_offset))?;

        // v105 folder records: u64 hash, u32 count, u32 unknown, u64 offset.
        let mut raw = buffer(header.folder_count as u64 * 24, len)?;
        f.read_exact(&mut raw)?;
        let folder_unknown: Vec<u32> = raw
            .as_chunks::<24>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(c[12..16].try_into().unwrap()))
            .collect();
        let folder_recs: Vec<(u64, u32)> = raw
            .as_chunks::<24>()
            .0
            .iter()
            .map(|c| {
                (
                    u64::from_le_bytes(c[0..8].try_into().unwrap()),
                    u32::from_le_bytes(c[8..12].try_into().unwrap()),
                )
            })
            .collect();

        // File blocks: bstring folder name + file records; then the file name block.
        let total_files: usize = folder_recs.iter().map(|&(_, c)| c as usize).sum();
        if total_files != header.file_count as usize {
            return Err(Error::Corrupt(pick("the files of the folders do not add up to the file count",
                "сумма файлов по папкам не равна file count")));
        }
        let block_len =
            header.total_folder_name_length as u64 + header.folder_count as u64 + total_files as u64 * 16;
        let mut block = buffer(block_len, len)?;
        f.read_exact(&mut block)?;
        let mut names_blob = buffer(header.total_file_name_length as u64, len)?;
        f.read_exact(&mut names_blob)?;
        let mut names = names_blob.split(|&b| b == 0);

        let mut folders = Vec::with_capacity(folder_recs.len());
        let mut files = Vec::with_capacity(total_files);
        let mut p = 0usize;
        for (fi, &(fhash, count)) in folder_recs.iter().enumerate() {
            let len = *block
                .get(p)
                .ok_or(Error::Corrupt(pick("the block of folder names is cut off", "обрыв блока имён папок")))? as usize;
            let name = block
                .get(p + 1..p + 1 + len)
                .ok_or(Error::Corrupt(pick("a folder name is cut off", "обрыв имени папки")))?;
            let name = name.strip_suffix(&[0]).unwrap_or(name).to_vec();
            p += 1 + len;
            let start = files.len();
            for _ in 0..count {
                let c = block
                    .get(p..p + 16)
                    .ok_or(Error::Corrupt(pick("the file records are cut off", "обрыв записей файлов")))?;
                p += 16;
                let fname = names
                    .next()
                    .ok_or(Error::Corrupt(pick("fewer file names than files", "имён файлов меньше, чем файлов")))?;
                files.push(FileEntry {
                    hash: u64::from_le_bytes(c[0..8].try_into().unwrap()),
                    folder: fi,
                    name: fname.to_vec(),
                    raw_size: u32::from_le_bytes(c[8..12].try_into().unwrap()),
                    offset: u32::from_le_bytes(c[12..16].try_into().unwrap()),
                });
            }
            folders.push(Folder {
                hash: fhash,
                name,
                files: start..files.len(),
            });
        }

        let mut index = HashMap::with_capacity(files.len());
        for (i, fe) in files.iter().enumerate() {
            let mut key = folders[fe.folder].name.clone();
            key.push(b'\\');
            key.extend_from_slice(&fe.name);
            index.insert(normalize(&key), i);
        }
        Ok(Archive {
            header,
            folders,
            files,
            folder_unknown,
            index,
            file: Mutex::new(f),
            len,
        })
    }

    /// Full file path `folder\name` (cp1252 bytes).
    pub fn path_of(&self, i: usize) -> Vec<u8> {
        let fe = &self.files[i];
        let mut p = self.folders[fe.folder].name.clone();
        p.push(b'\\');
        p.extend_from_slice(&fe.name);
        p
    }

    /// Find a file by path (case and `/` do not matter).
    pub fn find(&self, path: &str) -> Option<usize> {
        self.index.get(&normalize(path.as_bytes())).copied()
    }

    /// Whether the file is compressed.
    pub fn is_compressed(&self, i: usize) -> bool {
        let default = self.header.archive_flags & archive_flags::COMPRESSED != 0;
        default ^ (self.files[i].raw_size & SIZE_COMPRESSION_TOGGLE != 0)
    }

    /// Length of the embedded file name (0 if the archive has no embedded names).
    fn embedded_len(&self, i: usize) -> usize {
        if self.header.archive_flags & archive_flags::EMBED_NAMES != 0 {
            1 + self.path_of(i).len()
        } else {
            0
        }
    }

    /// Length of the file body in the archive (without the embedded name).
    pub fn stored_body_len(&self, i: usize) -> Result<u32> {
        let n = self.embedded_len(i) as u32;
        self.files[i]
            .stored_size()
            .checked_sub(n)
            .ok_or(Error::Corrupt(pick("the size of a file is less than its embedded name",
                "размер файла меньше встроенного имени")))
    }

    /// The file body as in the archive, without the embedded name: if compressed, u32 original size + LZ4 frame.
    pub fn read_stored(&self, i: usize) -> Result<Vec<u8>> {
        let fe = &self.files[i];
        let mut data = buffer(fe.stored_size() as u64, self.len)?;
        {
            let mut f = self.file.lock().expect("мьютекс файла архива отравлен");
            f.seek(SeekFrom::Start(fe.offset as u64))?;
            f.read_exact(&mut data)?;
        }
        if self.header.archive_flags & archive_flags::EMBED_NAMES != 0 {
            let len = *data.first().ok_or(Error::Corrupt(pick("empty file data", "пустые данные файла")))? as usize;
            if data.len() < 1 + len {
                return Err(Error::Corrupt(pick("an embedded name is cut off", "обрыв встроенного имени")));
            }
            data.drain(..1 + len);
        }
        Ok(data)
    }

    /// Read the whole file (decompressed).
    pub fn read(&self, i: usize) -> Result<Vec<u8>> {
        let data = self.read_stored(i)?;
        let body: &[u8] = &data;
        if !self.is_compressed(i) {
            return Ok(body.to_vec());
        }
        let path = || String::from_utf8_lossy(&self.path_of(i)).into_owned();
        if body.len() < 4 {
            return Err(Error::Corrupt(pick("a compressed file is shorter than 4 bytes", "сжатый файл короче 4 байт")));
        }
        let expected = u32::from_le_bytes(body[0..4].try_into().unwrap());
        // LZ4 compresses at most 255 times: a declared size beyond that is not trusted.
        let mut out = Vec::with_capacity((expected as usize).min(body.len().saturating_mul(255)));
        lz4_flex::frame::FrameDecoder::new(&body[4..])
            .take(expected as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|source| Error::Lz4 {
                path: path(),
                source,
            })?;
        if out.len() != expected as usize {
            return Err(Error::BadSize {
                path: path(),
                expected,
                got: out.len(),
            });
        }
        Ok(out)
    }
}
