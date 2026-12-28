//! BSA name hash (TES4/TES5). The algorithm is verified on all vanilla SSE archives —
//! docs/formats/bsa.md#хэш-проверен.

/// Path normalization: ASCII lowercase, `/` → `\` (as the game does).
pub fn normalize(path: &[u8]) -> Vec<u8> {
    path.iter()
        .map(|&b| match b {
            b'/' => b'\\',
            b => b.to_ascii_lowercase(),
        })
        .collect()
}

fn mix(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(0u32, |h, &c| h.wrapping_mul(0x1003F).wrapping_add(c as u32))
}

fn hash_parts(root: &[u8], ext: &[u8]) -> u64 {
    let n = root.len();
    let mut h1: u32 = 0;
    if n > 0 {
        let second_last = if n > 2 { root[n - 2] as u32 } else { 0 };
        h1 = root[n - 1] as u32 | second_last << 8 | (n as u32) << 16 | (root[0] as u32) << 24;
    }
    h1 |= match ext {
        b".kf" => 0x80,
        b".nif" => 0x8000,
        b".dds" => 0x8080,
        b".wav" => 0x8000_0000,
        _ => 0,
    };
    let middle = if n > 3 { mix(&root[1..n - 2]) } else { 0 };
    let h2 = middle.wrapping_add(mix(ext));
    (h2 as u64) << 32 | h1 as u64
}

/// Hash of a folder name (`meshes\clutter`).
pub fn hash_folder(path: &[u8]) -> u64 {
    hash_parts(&normalize(path), b"")
}

/// Hash of a file name without the folder (`ironsword.nif`).
pub fn hash_file(name: &[u8]) -> u64 {
    let name = normalize(name);
    match name.iter().rposition(|&b| b == b'.') {
        Some(i) => hash_parts(&name[..i], &name[i..]),
        None => hash_parts(&name, b""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_do_not_panic() {
        for s in [&b""[..], b"a", b"ab", b"abc", b".nif", b"a.dds"] {
            hash_file(s);
            hash_folder(s);
        }
    }

    #[test]
    fn case_and_slashes_are_ignored() {
        assert_eq!(
            hash_folder(b"Meshes/Clutter"),
            hash_folder(b"meshes\\clutter")
        );
        assert_eq!(hash_file(b"IronSword.NIF"), hash_file(b"ironsword.nif"));
    }
}
