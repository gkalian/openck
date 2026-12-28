//! Magic cost: the sum over effects, each with its fractional part dropped.
//!
//! ```text
//! effect = [ MGEF base cost × (max(magnitude, 1) × duration / 10) ^ 1.1 ]
//! ```
//! Duration is left out if it is 0, if the MGEF has the No Duration flag, or if the spell is concentration. Magnitude
//! is
//! left out with the No Magnitude flag. Area has no effect (`fMagicAreaBaseCostMult` = 0).

use openck_esp::{FormId, Record, Sig};
use openck_plugins::PluginSet;

use crate::{Error, Result, f32_at, u32_at, visible};

const NO_DURATION: u32 = 0x200;
const NO_MAGNITUDE: u32 = 0x400;
const CONCENTRATION: u32 = 2;
const DATA: Sig = Sig(*b"DATA");
const EFID: Sig = Sig(*b"EFID");
const EFIT: Sig = Sig(*b"EFIT");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    /// MGEF flags and base cost.
    pub flags: u32,
    pub base_cost: f32,
    pub magnitude: f32,
    pub duration: u32,
}

/// Cost of one effect (integer).
pub fn effect_cost(e: &Effect, concentration: bool) -> u32 {
    let m = if e.flags & NO_MAGNITUDE != 0 {
        1.0
    } else {
        f64::from(e.magnitude).max(1.0)
    };
    let d = if e.duration == 0 || concentration || e.flags & NO_DURATION != 0 {
        1.0
    } else {
        f64::from(e.duration) / 10.0
    };
    (f64::from(e.base_cost) * (m * d).powf(1.1)) as u32
}

pub fn total(effects: &[Effect], concentration: bool) -> u32 {
    effects
        .iter()
        .fold(0, |s, e| s.saturating_add(effect_cost(e, concentration)))
}

/// The cost stored in the record and the computed one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub stored: u32,
    pub computed: u32,
}

/// The subrecord holding the cost: `SPIT` (SPEL, SCRL) or `ENIT` (ENCH, ALCH, INGR). Both start with cost and flags.
fn data_sig(rec: &Record) -> Result<Sig> {
    match &rec.sig().0 {
        b"SPEL" | b"SCRL" => Ok(Sig(*b"SPIT")),
        b"ENCH" | b"ALCH" | b"INGR" => Ok(Sig(*b"ENIT")),
        _ => Err(Error::WrongType(rec.sig())),
    }
}

/// Compute the cost of a record of plugin `p`. `None` means the cost is set manually (No auto-calc flag).
pub fn record_cost(set: &PluginSet, p: usize, rec: &Record) -> Result<Option<Cost>> {
    let sig = data_sig(rec)?;
    let id = rec.form_id();
    let fields = rec.fields()?;
    let d = fields
        .iter()
        .find(|f| f.sig == sig)
        .ok_or(Error::Missing(id, sig))?;
    let short = || Error::Short(id, sig);
    let stored = u32_at(&d.data, 0).ok_or_else(short)?;
    if u32_at(&d.data, 4).ok_or_else(short)? & 1 != 0 {
        return Ok(None);
    }
    let cast = match &rec.sig().0 {
        b"SPEL" | b"SCRL" => u32_at(&d.data, 16).ok_or_else(short)?,
        b"ENCH" => u32_at(&d.data, 8).ok_or_else(short)?,
        _ => 1,
    };
    let mut effects = Vec::new();
    let mut mgef: Option<&Record> = None;
    for f in &fields {
        match f.sig {
            EFID => {
                let x = u32_at(&f.data, 0).ok_or(Error::Short(id, EFID))?;
                mgef = match x {
                    0 => None,
                    _ => Some(visible(set, p, x).ok_or(Error::NoForm(id, FormId(x), EFID))?.1),
                };
            }
            EFIT => {
                let Some(m) = mgef.take() else { continue };
                let md = m.fields()?;
                let md = md
                    .iter()
                    .find(|f| f.sig == DATA)
                    .ok_or(Error::Missing(m.form_id(), DATA))?;
                let read = || {
                    Some(Effect {
                        flags: u32_at(&md.data, 0)?,
                        base_cost: f32_at(&md.data, 4)?,
                        magnitude: f32_at(&f.data, 0)?,
                        duration: u32_at(&f.data, 8)?,
                    })
                };
                effects.push(read().ok_or(Error::Short(id, EFIT))?);
            }
            _ => {}
        }
    }
    let computed = total(&effects, cast == CONCENTRATION);
    Ok(Some(Cost { stored, computed }))
}

/// Write the computed cost. `true` means the record changed. The CK keeps the enchantment charge amount (`ENIT`, offset
/// 12)
/// together with the cost: it changes if it was equal to the cost.
pub fn set_cost(rec: &mut Record, cost: u32) -> Result<bool> {
    let sig = data_sig(rec)?;
    let mut fields = rec.fields()?;
    let f = fields
        .iter_mut()
        .find(|f| f.sig == sig)
        .ok_or(Error::Missing(rec.form_id(), sig))?;
    let old = u32_at(&f.data, 0).ok_or(Error::Short(rec.form_id(), sig))?;
    if old == cost {
        return Ok(false);
    }
    let mut d = f.data.to_vec();
    d[..4].copy_from_slice(&cost.to_le_bytes());
    if rec.sig().0 == *b"ENCH" && u32_at(&d, 12) == Some(old) {
        d[12..16].copy_from_slice(&cost.to_le_bytes());
    }
    f.data = d.into();
    rec.set_fields(fields);
    Ok(true)
}
