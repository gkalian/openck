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
    #[error("навмеша {0} нет, он удалён или не виден из плагина")]
    NoNavmesh(openck_plugins::GlobalId),
    #[error(
        "в ячейке {0} навмеш не создать: её нет, она не видна из плагина или это постоянная ячейка мира"
    )]
    NoCell(openck_plugins::GlobalId),
    #[error("в навмеше {0} нет треугольников")]
    Empty(openck_plugins::GlobalId),
    #[error("{0} не REFR: дверью навмеша быть не может")]
    NotDoor(openck_plugins::GlobalId),
    #[error("плагин {plugin} не может сослаться на {form}: её файла нет среди его мастеров")]
    Unreachable {
        plugin: String,
        form: openck_plugins::GlobalId,
    },
    #[error("в плагине {0} кончились object ID")]
    NoObjectIds(String),
    #[error("в плагине нет записи NAVI")]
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
