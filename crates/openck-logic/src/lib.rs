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
use openck_lang::tr;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error(transparent)]
    Condition(#[from] openck_conditions::Error),
    #[error("{}", tr!("{_0} is in the wrong place", "{_0} не на своём месте"))]
    Order(Sig),
    #[error("{}", tr!("{_0}: {_1} bytes, which never happens", "{_0}: {_1} байт — так не бывает"))]
    Size(Sig, usize),
    #[error("{}", tr!("no condition list {_0}", "списка условий {_0} нет"))]
    NoList(usize),
    #[error("{}", tr!("no input data with number {_0}", "входных данных с номером {_0} нет"))]
    NoInput(u8),
    #[error("{}", tr!("a value of the wrong kind: the input data are '{_0}'", "значение не того вида: у входных данных «{_0}»"))]
    Kind(String),
    #[error("{}", tr!("the package has its own data: {_0} is not its template", "у пакета свои данные: шаблон {_0} — не тот"))]
    Template(FormId),
    #[error("{}", tr!("the procedure tree does not match the number of branches", "дерево процедур не сходится с числом ветвей"))]
    Tree,
    #[error("{}", tr!("no free numbers for input data are left", "номера входных данных кончились"))]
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
