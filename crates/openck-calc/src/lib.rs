//! Values the CK computes itself, docs/formats/calc.md.
//!
//! - [`modt`] — texture hashes of a model (`MODT`, `MO2T`…);
//! - [`npc`] — skills and health/magicka/stamina of NPCs with the Auto-calc stats flag;
//! - [`cost`] — cost of spells, enchantments, potions and ingredients without a manual cost;
//! - [`leveled`] — order of leveled list entries.
//!
//! Nothing is recomputed automatically: the editor calls a computation on command or when a field is edited (ADR-0006).
//! The rules were taken from finished Bethesda records and checked against them (`tests/real_data.rs`).

use openck_lang::tr;

pub mod cost;
pub mod leveled;
pub mod modt;
pub mod npc;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error("{}", tr!("{_0}: subrecord {_1} is shorter than needed", "{_0}: подзапись {_1} короче, чем нужно"))]
    Short(openck_esp::FormId, openck_esp::Sig),
    #[error("{}", tr!("{_0}: no subrecord {_1}", "{_0}: нет подзаписи {_1}"))]
    Missing(openck_esp::FormId, openck_esp::Sig),
    #[error("{}", tr!("{_0}: form {_1} from subrecord {_2} is not in the loaded plugins",
        "{_0}: форма {_1} из подзаписи {_2} не найдена в наборе"))]
    NoForm(openck_esp::FormId, openck_esp::FormId, openck_esp::Sig),
    #[error("{}", tr!("type {_0} is not calculated here", "тип {_0} здесь не считается"))]
    WrongType(openck_esp::Sig),
}

pub type Result<T> = std::result::Result<T, Error>;

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn f32_at(d: &[u8], at: usize) -> Option<f32> {
    u32_at(d, at).map(f32::from_bits)
}

/// The winning version of form `id` of plugin `p` among the plugin and its masters.
fn visible(
    set: &openck_plugins::PluginSet,
    p: usize,
    id: u32,
) -> Option<(usize, &openck_esp::Record)> {
    let g = set.to_global(p, openck_esp::FormId(id));
    let masters = &set.plugins[p].masters;
    let q = set
        .chain(g)
        .into_iter()
        .rev()
        .find(|q| *q == p || masters.contains(q))?;
    Some((q, set.record(q, g)?))
}

#[cfg(test)]
mod tests;
