//! The light of a placed lamp: what is added to that of its base (docs/ck/render-window.md#лампа).

use openck_lang::pick;
use openck_plugins::GlobalId;

use crate::folders::{find, u32_at};
use crate::scene::put;
use crate::{Result, Session, other};

/// What the keys of the Render Window change of a lamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LampPart {
    Radius,
    Fov,
    Fade,
    ShadowBias,
}

/// The CK does not let the bias be more.
const MOST_BIAS: f32 = 50.0;

/// A new addition to `base` that makes the whole `k` times as large; `None`: there is nothing to add.
fn addition(base: f32, old: f32, k: f32) -> Option<f32> {
    let new = (base + old) * k - base;
    (new.is_finite() && new.abs() > 1e-4).then_some(new)
}

impl Session {
    /// Make a part of the light of placed lamps `k` times as large, in one undo step. The record keeps the difference from the base,
    /// except the bias. Those that are not lamps stay as they are.
    pub fn scale_lamps(&mut self, refs: &[GlobalId], part: LampPart, k: f32) -> Result<bool> {
        if !k.is_finite() || k <= 0.0 {
            return other(pick("the light multiplier must be above zero", "множитель света должен быть больше нуля"));
        }
        self.build_world()?;
        let mut lamps = Vec::new();
        for g in refs {
            let base = self.world.as_ref().and_then(|w| w.refs.get(g)).filter(|r| !r.deleted).and_then(|r| r.base);
            let Some((_, r)) = base.and_then(|b| self.shown(b)).filter(|(_, r)| &r.sig().0 == b"LIGH") else { continue };
            let f = r.fields()?;
            let data = find(&f, b"DATA").map_or(&[][..], |f| &f.data[..]);
            let own = match part {
                LampPart::Radius => u32_at(data, 4).unwrap_or(0) as f32,
                LampPart::Fov => u32_at(data, 20).map_or(0.0, f32::from_bits),
                LampPart::Fade => find(&f, b"FNAM").and_then(|f| u32_at(&f.data, 0)).map_or(1.0, f32::from_bits),
                LampPart::ShadowBias => 0.0,
            };
            lamps.push((*g, own));
        }
        if lamps.is_empty() {
            return Ok(false);
        }
        let ids: Vec<GlobalId> = lamps.iter().map(|l| l.0).collect();
        self.placing(pick("Lamp Light", "Свет лампы"), |s| {
            s.edit_fields(&ids, |_, g, fields| {
                let own = lamps.iter().find(|l| l.0 == g).map_or(0.0, |l| l.1);
                if part == LampPart::Radius {
                    let old = find(fields, b"XRDS").and_then(|f| u32_at(&f.data, 0)).map_or(0.0, f32::from_bits);
                    match addition(own, old, k) {
                        Some(x) => put(fields, b"XRDS", x.to_le_bytes().to_vec()),
                        None => fields.retain(|f| &f.sig.0 != b"XRDS"),
                    }
                    return Ok(());
                }
                let mut d = find(fields, b"XLIG").map_or(Vec::new(), |f| f.data.to_vec());
                for x in &[0.0, 0.0, 0.0, 1.0_f32][(d.len() / 4).min(4)..] {
                    d.extend(x.to_le_bytes());
                }
                let (at, most) = match part {
                    LampPart::Fov => (0, f32::MAX),
                    LampPart::Fade => (4, f32::MAX),
                    _ => (12, MOST_BIAS),
                };
                let old = u32_at(&d, at).map_or(0.0, f32::from_bits);
                let new = addition(own, old, k).unwrap_or(0.0).min(most);
                d[at..at + 4].copy_from_slice(&new.to_le_bytes());
                put(fields, b"XLIG", d);
                Ok(())
            })
        })?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences() {
        assert_eq!(addition(100.0, 0.0, 2.0), Some(100.0));
        assert_eq!(addition(100.0, 100.0, 0.5), None, "as the base has it");
        assert_eq!(addition(100.0, 50.0, 2.0), Some(200.0));
        assert_eq!(addition(100.0, 0.0, f32::INFINITY), None);
    }
}
