//! Papyrus sources (docs/formats/papyrus.md#разбор-psc).
//!
//! - [`parse`]: the script tree and parse errors; parsing continues after an error.
//! - [`Library`]: scripts from import folders: the first one where the file is found wins.
//! - [`check`]: types, names, calls: what the compiler would say, without the compiler.
//! - [`Analysis::definition`], [`references`]: go to definition and all references to a name.
//! - [`complete`]: the names that suit a place while the text is being typed.

pub mod ast;
mod check;
mod compile;
mod complete;
mod lexer;
mod optimize;
mod library;
mod parser;

pub use ast::{Script, Span};
pub use check::{Analysis, Def, DefKind, Reference, Type, check, references};
pub use compile::{Stamp, compile, compile_with};
pub use complete::{Completion, Offer, OfferKind, complete};
pub use lexer::{Paint, paint};
pub use library::{Library, Source};
pub use parser::parse;

/// Error kind (as in `openck-papyrus::Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Syntax,
    TypeMismatch,
    UnknownType,
    UnknownMember,
    UndefinedVariable,
    MissingScript,
    FileName,
    ReadOnly,
    /// An extra, missing or unknown argument.
    Arguments,
    /// The name is already taken.
    Duplicate,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{text}")]
pub struct Error {
    pub kind: Kind,
    pub span: Span,
    pub text: String,
    /// The compiler accepts this, but the author hardly meant it.
    pub warning: bool,
}

impl Error {
    pub(crate) fn new(kind: Kind, span: Span, text: &str) -> Error {
        Error { kind, span, text: text.into(), warning: false }
    }
}

/// Line and column of a place (1-based).
pub fn line_col(src: &[u8], at: u32) -> (u32, u32) {
    let before = &src[..(at as usize).min(src.len())];
    let mut line = 1;
    let mut start = 0;
    for (i, b) in before.iter().enumerate() {
        if *b == b'\n' || (*b == b'\r' && src.get(i + 1) != Some(&b'\n')) {
            line += 1;
            start = i + 1;
        }
    }
    (line, (before.len() - start) as u32 + 1)
}
