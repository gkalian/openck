//! LOD: world files ([`files`]), checks of data and finished LOD ([`check`]), what changed since the last
//! generation ([`state`]), running external generators ([`tools`]). OpenCK does not build LOD itself (ADR-0009).
//! The rules are in docs/formats/lod.md.

pub mod check;
pub mod files;
pub mod state;
pub mod tools;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Data(#[from] openck_data::Error),
    #[error("{what}: данные не той длины")]
    Format { what: &'static str },
    #[error("файл состояния LOD: строка {0} не читается")]
    State(usize),
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
