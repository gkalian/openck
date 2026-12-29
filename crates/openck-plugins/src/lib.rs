//! A Skyrim SE plugin set: load order, slots (regular and light `FE`), FormID translation
//! local ↔ global, override chains, ONAM checked against masters.
//!
//! The format and rules are in docs/formats/plugin.md#formid-и-esl.

mod load_order;
mod set;

pub use load_order::{
    IMPLICIT_MASTERS, LoadEntry, LoadOrder, MAX_FULL, MAX_LIGHT, Slot, find_file, parse_ccc, parse_plugins_txt,
};
use openck_lang::{pick, tr};
pub use set::{GlobalId, LAID, Loaded, PluginSet};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{name}: {source}")]
    Plugin {
        name: String,
        #[source]
        source: openck_esp::Error,
    },
    #[error("{}", tr!("{plugin}: master {master} is missing", "{plugin}: нет мастера {master}"))]
    MissingMaster { plugin: String, master: String },
    #[error("{}", tr!("{plugin}: master {master} loads after the plugin", "{plugin}: мастер {master} грузится после плагина"))]
    MasterAfterPlugin { plugin: String, master: String },
    #[error("{}", tr!("too many {} plugins", "слишком много {} плагинов", if *light { "light" } else { pick("regular", "обычных") }))]
    TooManyPlugins { light: bool },
    #[error("{}", tr!("{name} is not in the load order", "{name} нет в порядке загрузки"))]
    NotInLoadOrder { name: String },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
