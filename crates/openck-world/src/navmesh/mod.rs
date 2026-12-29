//! Navmesh: NAVM geometry ([`nvnm`]), the NAVI navmesh map ([`navi`]), checks ([`check`]) and
//! rebuilding the plugin's NVMI ([`rebuild`]), manual editing ([`mesh`], [`edit`]) and the search grid
//! ([`grid`]). The rules are in docs/formats/navmesh.md.

pub mod bounds;
pub mod check;
pub mod edit;
pub mod grid;
pub mod io;
pub mod mesh;
pub mod navi;
pub mod nvnm;
pub mod rebuild;

pub use navi::NavmeshInfo;
pub use nvnm::Geometry;

use openck_esp::{Record, Sig};
use openck_lang::tr;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Eof(#[from] io::Eof),
    #[error(transparent)]
    History(#[from] openck_history::Error),
    #[error(transparent)]
    World(#[from] crate::Error),
    #[error(transparent)]
    Mesh(#[from] mesh::MeshError),
    #[error("{}", tr!("navmesh {_0} does not exist, is deleted or is not visible from the plugin",
        "навмеша {_0} нет, он удалён или не виден из плагина"))]
    NoNavmesh(openck_plugins::GlobalId),
    #[error(
        "{}", tr!("a navmesh cannot be created in cell {_0}: it does not exist, is not visible from the plugin or is the persistent cell of a world",
            "в ячейке {_0} навмеш не создать: её нет, она не видна из плагина или это постоянная ячейка мира")
    )]
    NoCell(openck_plugins::GlobalId),
    #[error("{}", tr!("navmesh {_0} has no triangles", "в навмеше {_0} нет треугольников"))]
    Empty(openck_plugins::GlobalId),
    #[error("{}", tr!("{_0} is not a REFR and cannot be a navmesh door", "{_0} не REFR: дверью навмеша быть не может"))]
    NotDoor(openck_plugins::GlobalId),
    #[error("{}", tr!("plugin {plugin} cannot link to {form}: its file is not among the masters",
        "плагин {plugin} не может сослаться на {form}: её файла нет среди его мастеров"))]
    Unreachable {
        plugin: String,
        form: openck_plugins::GlobalId,
    },
    #[error("{}", tr!("plugin {_0} has no object IDs left", "в плагине {_0} кончились object ID"))]
    NoObjectIds(String),
    #[error("{}", tr!("the plugin has no NAVI record", "в плагине нет записи NAVI"))]
    NoNavi,
}

pub type Result<T> = std::result::Result<T, Error>;

pub const NVNM: Sig = Sig(*b"NVNM");
pub const NVMI: Sig = Sig(*b"NVMI");

/// NAVM geometry; `None` if there is no NVNM.
pub fn geometry_of(rec: &Record) -> Result<Option<Geometry>> {
    let fields = rec.fields()?;
    match fields.iter().find(|f| f.sig == NVNM) {
        Some(f) => Ok(Some(Geometry::decode(&f.data)?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
