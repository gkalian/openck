//! SEQ, `Seq\<plugin>.seq`: the plugin's quests with the **Start Game Enabled** flag that the game starts
//! when it first sees the plugin in a save (otherwise such a quest does not start in a game already in progress ⚠).
//!
//! The format is a flat array of u32 LE FormIDs without a header. The rule is from the CK code
//! (docs/formats/misc.md#seq):
//! own (not override) QUST records with bit 0x0010 in the DNAM flags, in record order in the file, FormIDs as in the
//! file, with the top byte equal to the number of masters. For Dawnguard, Dragonborn and Dwarfsphere.esp this
//! gives exactly the bytes of their `.seq`; Skyrim.seq has an extra quest without bit 0x0010: the file is outdated.

use std::path::{Path, PathBuf};

use openck_esp::{FormId, Plugin, RecordFlags, Sig};
use openck_lang::tr;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error("{}", tr!("SEQ: length {_0} is not a multiple of 4", "SEQ: длина {_0} не кратна 4"))]
    Length(usize),
    #[error("{}", tr!("SEQ: QUST {_0} has no DNAM or its DNAM is shorter than 2 bytes",
        "SEQ: QUST {_0} без DNAM или DNAM короче 2 байт"))]
    BadDnam(FormId),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The quest DNAM flag "Start Game Enabled" per the CK code: the CK builds SEQ by it. xEdit calls this bit
/// "Starts Enabled", and its "Start Game Enabled" is bit 0x0001. In the data both are set together, except for
/// one Skyrim.esm quest (`000770C0`, only 0x0001).
pub const START_GAME_ENABLED: u16 = 0x0010;

const QUST: Sig = Sig(*b"QUST");
const DNAM: Sig = Sig(*b"DNAM");

/// The plugin's SEQ path relative to Data: `Seq\<name up to the first dot>.seq`. The game cuts the plugin name
/// at the first dot (per the SEQ reading code the CK shares with the game): for `A.B.esp` it looks for `Seq\A.seq`.
pub fn path(plugin_name: &str) -> String {
    let stem = plugin_name
        .split_once('.')
        .map_or(plugin_name, |(s, _)| s);
    format!("Seq\\{stem}.seq")
}

/// Parse a SEQ.
pub fn decode(bytes: &[u8]) -> Result<Vec<FormId>> {
    let (chunks, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(Error::Length(bytes.len()));
    }
    Ok(chunks.iter().map(|c| FormId(u32::from_le_bytes(*c))).collect())
}

/// Write a SEQ into bytes.
pub fn encode(ids: &[FormId]) -> Vec<u8> {
    ids.iter().flat_map(|f| f.0.to_le_bytes()).collect()
}

/// Quests that must be in the plugin's SEQ: own QUST with Start Game Enabled, in file order.
/// Deleted records (Deleted flag) are not included, although the CK does not check this flag: the game will not start a
/// deleted quest (the set has none).
pub fn quests(plugin: &Plugin) -> Result<Vec<FormId>> {
    let own = plugin.masters().len() as u8;
    let mut out = Vec::new();
    let mut err = None;
    plugin.visit(|_, r| {
        if err.is_some()
            || r.sig() != QUST
            || r.form_id().master_index() != own
            || r.header.flags.has(RecordFlags::DELETED)
        {
            return;
        }
        match flags(r) {
            Ok(f) if f & START_GAME_ENABLED != 0 => out.push(r.form_id()),
            Ok(_) => {}
            Err(e) => err = Some(e),
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

fn flags(r: &openck_esp::Record) -> Result<u16> {
    let f = r.fields()?;
    let d = f
        .iter()
        .find(|f| f.sig == DNAM)
        .filter(|f| f.data.len() >= 2)
        .ok_or(Error::BadDnam(r.form_id()))?;
    Ok(u16::from_le_bytes([d.data[0], d.data[1]]))
}

/// How far an existing SEQ diverges from what is needed.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Diff {
    /// SGE quests missing from SEQ: they do not start in a game already in progress ⚠.
    pub missing: Vec<FormId>,
    /// Extra FormIDs: not the plugin's own SGE quests (flag cleared, record deleted, old master index).
    pub extra: Vec<FormId>,
    /// The contents match but the order differs (apparently it does not affect the game ⚠).
    pub reordered: bool,
}

impl Diff {
    /// The SEQ is exactly what we would generate.
    pub fn is_current(&self) -> bool {
        self.missing.is_empty() && self.extra.is_empty() && !self.reordered
    }
}

/// Compare the needed list (`want`, from [`quests`]) with the SEQ read (`have`).
pub fn diff(want: &[FormId], have: &[FormId]) -> Diff {
    let missing: Vec<FormId> = want.iter().filter(|x| !have.contains(x)).copied().collect();
    let extra: Vec<FormId> = have.iter().filter(|x| !want.contains(x)).copied().collect();
    let reordered = missing.is_empty() && extra.is_empty() && want != have;
    Diff {
        missing,
        extra,
        reordered,
    }
}

/// Write the plugin's SEQ into `data_dir` (`<data_dir>\Seq\<plugin>.seq`) atomically. An empty list is not
/// written: a plugin without SGE quests has no SEQ in the set (legacyorsinium), so `None` is returned.
pub fn write(data_dir: &Path, plugin_name: &str, ids: &[FormId]) -> Result<Option<PathBuf>> {
    if ids.is_empty() {
        return Ok(None);
    }
    let p = data_dir.join(path(plugin_name));
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = p.with_extension("seq.tmp");
    std::fs::write(&tmp, encode(ids))?;
    std::fs::rename(&tmp, &p)?;
    Ok(Some(p))
}

#[cfg(test)]
mod tests;
