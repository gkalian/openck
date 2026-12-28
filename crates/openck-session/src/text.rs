//! Plugin string bytes ↔ text.
//!
//! ⚠ Plugins carry no encoding mark. Strings are read as UTF-8 if valid, otherwise in the code page of the
//! CK language (`sLanguage`): Cyrillic for Russian, Central European for Polish and Czech, Western for the
//! rest. Edited text is written in that code page; characters it lacks are replaced (encoding_rs
//! writes `&#NNNN;`), so [`Encoding::encode`] reports them.

use encoding_rs::{WINDOWS_1250, WINDOWS_1251, WINDOWS_1252};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoding(&'static encoding_rs::Encoding);

impl Encoding {
    /// The code page of language `language` as written in the ini.
    pub fn for_language(language: &str) -> Encoding {
        match language.to_ascii_lowercase().as_str() {
            "russian" => Encoding(WINDOWS_1251),
            "polish" | "czech" => Encoding(WINDOWS_1250),
            _ => Encoding(WINDOWS_1252),
        }
    }

    /// The encoding_rs encoding.
    pub fn inner(self) -> &'static encoding_rs::Encoding {
        self.0
    }

    pub fn name(self) -> &'static str {
        self.0.name()
    }

    /// Text of string bytes (without a trailing zero).
    pub fn decode(self, b: &[u8]) -> String {
        let b = b.strip_suffix(b"\0").unwrap_or(b);
        match std::str::from_utf8(b) {
            Ok(s) => s.into(),
            Err(_) => self.0.decode_without_bom_handling(b).0.into_owned(),
        }
    }

    /// Bytes of text; `Err` names a character the code page lacks.
    pub fn encode(self, s: &str) -> Result<Vec<u8>, char> {
        if let Some(c) = s.chars().find(|&c| {
            let mut buf = [0u8; 4];
            self.0.encode(c.encode_utf8(&mut buf)).2
        }) {
            return Err(c);
        }
        Ok(self.0.encode(s).0.into_owned())
    }
}
