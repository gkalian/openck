//! Landscape: LAND records and the related LTEX/GRAS.
//!
//! Modules: [`format`](mod@format) — LAND subrecords; [`normals`] — recomputing normals from heights; [`terrain`] —
//! world heights across cells and brushes; [`grass`] — where grass grows; [`map`] — the map of the Heightmap Editor; [`check`] — LAND, LTEX and GRAS checks. The rules are in
//! docs/formats/land.md.

pub mod check;
pub mod format;
pub mod grass;
pub mod map;
pub mod normals;
pub mod terrain;

pub use format::{Heights, Land, Layer, LayerHeader};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    World(#[from] crate::Error),
    #[error(transparent)]
    History(#[from] openck_history::Error),
    #[error(transparent)]
    TooSteep(#[from] format::TooSteep),
    #[error("у ячейки {0} нет LAND")]
    NoLand(openck_plugins::GlobalId),
    #[error("в мире {world} нет ячейки ({x}, {y})")]
    NoCell {
        world: openck_plugins::GlobalId,
        x: i32,
        y: i32,
    },
    #[error("в ячейке ({x}, {y}) уже есть LAND {land}")]
    HasLand {
        x: i32,
        y: i32,
        land: openck_plugins::GlobalId,
    },
    #[error("мир {0} берёт ландшафт родительского мира (флаг Use Land Data)")]
    ParentLand(openck_plugins::GlobalId),
    #[error("ячейку ({x}, {y}) не видно из плагина {plugin}")]
    HiddenCell { plugin: String, x: i32, y: i32 },
    #[error("в плагине {0} кончились object ID")]
    NoObjectIds(String),
    #[error("у LAND {0} нет высот")]
    NoHeights(openck_plugins::GlobalId),
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
