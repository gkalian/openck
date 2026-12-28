//! Texture paths in NIF: absolute, with `/`, after moving files.

use openck_mesh::nif::Nif;

/// A single replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub old: String,
    pub new: String,
}

/// The path as the game expects it: `textures\…`, `\`, no drive and no repeated separators. Case is preserved.
pub fn canonical(path: &str) -> String {
    let mut p = path.trim_end_matches('\0').trim().replace('/', "\\");
    while p.contains("\\\\") {
        p = p.replace("\\\\", "\\");
    }
    // ASCII case changes do not change the length: an offset in the copy is valid for the original string.
    let low = p.to_ascii_lowercase();
    let at = match low.starts_with("textures\\") {
        true => Some(0),
        false => low.find("\\textures\\").map(|i| i + 1),
    };
    match at {
        Some(i) => p[i..].to_string(),
        None => {
            let p = p.trim_start_matches('\\');
            match p.get(..5).is_some_and(|h| h.eq_ignore_ascii_case("data\\")) {
                true => format!("textures\\{}", &p[5..]),
                false => format!("textures\\{p}"),
            }
        }
    }
}

/// Fix the paths. `moved(path)` (lowercase path, relative to `textures\`) returns the new location of a moved file.
/// A relative path without `textures\` or with `data\` is left alone: 3,371 game models (FaceGeom from the CK) name
/// their textures this way, and the game finds them. If there is nothing to fix, the NIF is unchanged.
pub fn fix_textures(
    nif: &mut Nif,
    moved: impl Fn(&str) -> Option<String>,
) -> Vec<Fix> {
    let mut out = Vec::new();
    nif.replace_texture_paths(|b| {
        // A path that is not UTF-8 (Cyrillic in cp1251) is left alone: re-encoding would break the file name.
        let old = std::str::from_utf8(b).ok()?;
        let zero = old.ends_with('\0');
        let text = old.trim_end_matches('\0');
        let canon = canonical(text);
        let low = canon.to_lowercase();
        let new = match moved(&low) {
            Some(n) => n,
            None => {
                let bad = text.contains([':', '/'])
                    || text.contains("\\\\")
                    || text.starts_with('\\')
                    || text.trim() != text;
                // An absolute path without a Textures folder cannot be fixed: it is unclear where the file is in Data.
                let lost = text.contains(':') && !text.to_ascii_lowercase().contains("textures");
                if !bad || lost {
                    return None;
                }
                canon
            }
        };
        if new == text {
            return None;
        }
        out.push(Fix {
            old: text.to_string(),
            new: new.clone(),
        });
        let mut bytes = new.into_bytes();
        if zero {
            bytes.push(0);
        }
        Some(bytes)
    });
    out
}
