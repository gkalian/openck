//! FaceGen: TRI, NPC head composition, face morphs, checks of finished FaceGeom and FaceTint
//! (docs/formats/facegen.md).

pub mod check;
pub mod geom;
pub mod head;
pub mod morph;
pub mod tint;
pub mod tri;

/// FaceGen build error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Geom(#[from] geom::GeomError),
    #[error(transparent)]
    Tint(#[from] tint::TintError),
}

/// Builds both FaceGen files; models, TRI and masks are cached between NPCs.
pub struct Generator<'a> {
    set: &'a openck_plugins::PluginSet,
    geom: geom::Builder<'a>,
    tint: tint::Baker<'a>,
}

impl<'a> Generator<'a> {
    pub fn new(set: &'a openck_plugins::PluginSet, fs: &'a openck_data::DataFs) -> Self {
        Generator {
            set,
            geom: geom::Builder::new(set, fs),
            tint: tint::Baker::new(set, fs),
        }
    }

    /// FaceGeom and FaceTint of an NPC: path relative to Data and contents. Nothing is written to disk. Whether the
    /// NPC needs FaceGen at all is decided by [`head::NpcHead::needs_facegen`].
    pub fn files(&mut self, id: openck_plugins::GlobalId) -> Result<[(String, Vec<u8>); 2], Error> {
        let path = |file| {
            let none = geom::GeomError::NotNpc(id);
            check::path_of(self.set, id, file).ok_or(Error::Geom(none))
        };
        let (geom_path, tint_path) = (path(check::File::Geom)?, path(check::File::Tint)?);
        let nif = self.geom.build(id)?;
        let image = self.tint.bake(id)?;
        Ok([
            (geom_path, nif.to_bytes()),
            (tint_path, tint::to_dds(&image)),
        ])
    }
}

#[cfg(test)]
mod tests;
