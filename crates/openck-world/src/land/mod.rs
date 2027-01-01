//! Landscape: LAND records and the related LTEX/GRAS.
//!
//! Modules: [`format`](mod@format) — LAND subrecords; [`normals`] — recomputing normals from heights; [`quad`] — the textures of a quadrant; [`terrain`] —
//! world heights across cells and brushes; [`grass`] — where grass grows; [`map`] — the map of the Heightmap Editor; [`check`] — LAND, LTEX and GRAS checks. The rules are in
//! docs/formats/land.md.

pub mod check;
pub mod format;
pub mod grass;
pub mod map;
pub mod normals;
pub mod quad;
pub mod terrain;

use openck_lang::tr;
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
    #[error("{}", tr!("cell {_0} has no LAND", "у ячейки {_0} нет LAND"))]
    NoLand(openck_plugins::GlobalId),
    #[error("{}", tr!("world {world} has no cell ({x}, {y})", "в мире {world} нет ячейки ({x}, {y})"))]
    NoCell {
        world: openck_plugins::GlobalId,
        x: i32,
        y: i32,
    },
    #[error("{}", tr!("cell ({x}, {y}) already has LAND {land}", "в ячейке ({x}, {y}) уже есть LAND {land}"))]
    HasLand {
        x: i32,
        y: i32,
        land: openck_plugins::GlobalId,
    },
    #[error("{}", tr!("world {_0} takes the landscape of its parent world (the Use Land Data flag)",
        "мир {_0} берёт ландшафт родительского мира (флаг Use Land Data)"))]
    ParentLand(openck_plugins::GlobalId),
    #[error("{}", tr!("cell ({x}, {y}) is not visible from plugin {plugin}", "ячейку ({x}, {y}) не видно из плагина {plugin}"))]
    HiddenCell { plugin: String, x: i32, y: i32 },
    #[error("{}", tr!("plugin {_0} has no object IDs left", "в плагине {_0} кончились object ID"))]
    NoObjectIds(String),
    #[error("{}", tr!("LAND {_0} has no heights", "у LAND {_0} нет высот"))]
    NoHeights(openck_plugins::GlobalId),
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
