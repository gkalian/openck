//! A Skyrim SE plugin set: load order, slots (regular and light `FE`), FormID translation
//! local ↔ global, override chains, ONAM checked against masters.
//!
//! The format and rules are in docs/formats/plugin.md#formid-и-esl.

mod load_order;
mod set;

pub use load_order::{
    IMPLICIT_MASTERS, LoadEntry, LoadOrder, MAX_FULL, MAX_LIGHT, Slot, find_file, parse_ccc, parse_plugins_txt,
};
pub use set::{GlobalId, LAID, Loaded, PluginSet};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{name}: {source}")]
    Plugin {
        name: String,
        #[source]
        source: openck_esp::Error,
    },
    #[error("{plugin}: нет мастера {master}")]
    MissingMaster { plugin: String, master: String },
    #[error("{plugin}: мастер {master} грузится после плагина")]
    MasterAfterPlugin { plugin: String, master: String },
    #[error("слишком много {} плагинов", if *light { "light" } else { "обычных" })]
    TooManyPlugins { light: bool },
    #[error("{name} нет в порядке загрузки")]
    NotInLoadOrder { name: String },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
