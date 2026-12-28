//! Typed editing of records where subrecord order matters: conditions ([`conditions`]), perks ([`perk`]), packages
//! ([`package`], [`procedures`]). Parsing is lossless: what we do not know stays as bytes, `encode` of an untouched one gives the same
//! subrecords.
//!
//! The rules are in docs/formats/logic.md.

pub mod conditions;
pub mod package;
pub mod perk;
pub mod procedures;

use openck_esp::{Field, FormId, Sig};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error(transparent)]
    Condition(#[from] openck_conditions::Error),
    #[error("{0} не на своём месте")]
    Order(Sig),
    #[error("{0}: {1} байт — так не бывает")]
    Size(Sig, usize),
    #[error("списка условий {0} нет")]
    NoList(usize),
    #[error("входных данных с номером {0} нет")]
    NoInput(u8),
    #[error("значение не того вида: у входных данных «{0}»")]
    Kind(String),
    #[error("у пакета свои данные: шаблон {0} — не тот")]
    Template(FormId),
    #[error("дерево процедур не сходится с числом ветвей")]
    Tree,
    #[error("номера входных данных кончились")]
    Full,
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn field(sig: &[u8; 4], data: impl Into<Vec<u8>>) -> Field {
    Field {
        sig: Sig(*sig),
        data: data.into().into(),
    }
}

pub(crate) fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}
