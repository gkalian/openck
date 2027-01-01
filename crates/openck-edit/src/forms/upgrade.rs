//! Form version → 44. The rules were taken from Skyrim.esm records of versions 14–43
//! (docs/formats/forms.md#form-version):
//! in newer versions structures are longer by a tail, MODT is different, WEAP CRDT has a different layout (the CK
//! corrupts
//! it, see ck-bugs.md).
//!
//! A record is changed only if this is verified: the result parses fully by schema and the references are the same.

use openck_esp::{Field, Record, Sig};
use openck_lang::{pick, tr};
use openck_model::{Item, RawReason};

use crate::forms::{Error, Result};

pub const CURRENT: u16 = 44;

const ONE: [u8; 4] = 1f32.to_le_bytes();

/// The tail a subrecord lacks to reach version 44. The values are not arbitrary zeros but what Bethesda appended: pairs
/// "Skyrim.esm record → its version 44 override" (docs/formats/forms.md#form-version).
fn tail(rec: &[u8; 4], sub: &[u8; 4], len: usize) -> Option<(usize, Vec<u8>)> {
    // Ambient colors: specular (4 bytes), Fresnel power 1.0.
    let ambient = [[0; 4], ONE].concat();
    // Far fog: color, max 1.0, light fade begin and end, inheritance flags.
    let fog = [&[0; 4][..], &ONE, &[0; 12]].concat();
    let (full, start, t): (usize, usize, Vec<u8>) = match (rec, sub) {
        (b"CELL", b"DATA") => (2, 1, vec![0]),
        // Bit 0 means "is snow": old records do not have it.
        (b"STAT", b"DNAM") => (12, 8, vec![0; 4]),
        (b"MATO", b"DATA") => (52, 28, [&ONE[..], &[0; 20]].concat()),
        (b"WATR", b"DNAM") => (232, 228, ONE.to_vec()),
        // These two are from a CK resave (sample 2027-01-01).
        (b"FACT", b"CRVA") => (20, 16, vec![0; 4]),
        (b"IMGS", b"DNAM") => (16, 12, vec![0, 0, 0, 0x40]),
        (b"WTHR" | b"LGTM", b"DALC") => (32, 24, ambient),
        (b"CELL", b"XCLL") | (b"LGTM", b"DATA") => (92, 64, [ambient, fog].concat()),
        _ => return None,
    };
    (len >= start && len < full).then(|| (full, t[len - start..].to_vec()))
}

/// Subrecords shorter than this are left alone together with the record: there is no sample of what the CK fills them
/// with (EXPL is laid out differently, not just longer).
const UNKNOWN_TAILS: &[(&[u8; 4], &[u8; 4], usize)] =
    &[(b"EXPL", b"DATA", 52), (b"FACT", b"CRVA", 16), (b"IMGS", b"DNAM", 12)];

/// Old-style cloud textures (in version 44, `00TX`…`L0TX`).
const OLD_CLOUDS: [&[u8; 4]; 4] = [b"DNAM", b"CNAM", b"ANAM", b"BNAM"];

/// What was done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Upgraded {
    pub from: u16,
    /// Subrecords that changed.
    pub changed: Vec<Sig>,
    /// Removed ones (old-style MODT: texture hashes; the current CK writes it empty).
    pub removed: Vec<Sig>,
}

/// LE → SSE: u16 damage, u16, f32 multiplier, u8 flags + 3, formid effect → the same with 4 bytes before the effect and
/// after it.
fn crdt(d: &[u8]) -> Option<Vec<u8>> {
    if d.len() != 16 {
        return None;
    }
    let mut o = d[..2].to_vec();
    o.extend([0; 2]);
    o.extend(&d[4..9]);
    o.extend([0; 7]);
    o.extend(&d[12..16]);
    o.extend([0; 4]);
    Some(o)
}

fn is_modt(s: &Sig) -> bool {
    matches!(&s.0, b"MODT" | b"MO2T" | b"MO3T" | b"MO4T" | b"MO5T" | b"DMDT")
}

/// Raise a record's form version to 44. `None` means it is already 44 or higher.
pub fn upgrade(rec: &mut Record, localized: bool) -> Result<Option<Upgraded>> {
    let from = rec.header.form_version;
    if from >= CURRENT {
        return Ok(None);
    }
    let mut out = Upgraded {
        from,
        ..Upgraded::default()
    };
    let before = openck_model::decode(rec, localized)?;
    let mut f: Vec<Field> = rec.fields()?;
    let sig = rec.sig();
    let fail = |m: String| Err(Error::Upgrade(sig, rec.form_id(), m));
    if let Some(x) = f.iter().find(|x| {
        UNKNOWN_TAILS.iter().any(|(r, s, n)| **r == sig.0 && **s == x.sig.0 && x.data.len() < *n)
    }) {
        return fail(tr!("{}: it is not known what to add for version 44",
            "{}: чем дополнить до 44-й версии, неизвестно", x.sig));
    }
    if sig.0 == *b"WTHR" && f.iter().any(|x| OLD_CLOUDS.contains(&&x.sig.0)) {
        return fail(pick("weather of the old kind (clouds in DNAM/CNAM/ANAM/BNAM)",
            "погода старого вида (облака DNAM/CNAM/ANAM/BNAM)").into());
    }
    for x in &mut f {
        if let Some((n, t)) = tail(&sig.0, &x.sig.0, x.data.len()) {
            let d = [&x.data[..], &t].concat();
            debug_assert_eq!(d.len(), n);
            x.data = d.into();
            out.changed.push(x.sig);
        }
        if sig.0 == *b"ECZN" && x.sig.0 == *b"DATA" && x.data.len() == 8 && x.data.iter().all(|b| *b == 0) {
            // The old zone layout is different, but all zeros is the same either way.
            x.data = vec![0; 12].into();
            out.changed.push(x.sig);
        }
        if sig.0 == *b"WEAP"
            && x.sig.0 == *b"CRDT"
            && let Some(d) = crdt(&x.data)
        {
            x.data = d.into();
            out.changed.push(x.sig);
        }
    }
    if from < 40 {
        f.retain(|x| {
            let keep = !is_modt(&x.sig);
            if !keep {
                out.removed.push(x.sig);
            }
            keep
        });
    }
    let mut new = rec.clone();
    new.header.form_version = CURRENT;
    new.set_fields(f);
    if let Some(after) = openck_model::decode(&new, localized)? {
        for i in &after.items {
            match i {
                Item::Raw { field, reason, .. } if *reason != RawReason::NoFormLookup => {
                    return fail(tr!("subrecord {} is not decoded by the schema of version 44 ({reason:?})",
                        "подзапись {} по схеме 44-й версии не разбирается ({reason:?})", field.sig));
                }
                Item::Unknown(x) => return fail(tr!("subrecord {} is not in the schema of version 44",
                    "подзаписи {} в схеме 44-й версии нет", x.sig)),
                _ => {}
            }
        }
        // References must stay the same. The exception is something the old schema mistook for a reference: that
        // would show up here, and the record is left alone.
        let ids = |v: &openck_model::RecordValue| v.form_refs().into_iter().map(|r| (r.sig, r.id)).collect::<Vec<_>>();
        if let Some(b) = &before
            && b.raw_count() == 0
            && ids(b) != ids(&after)
        {
            return fail(pick("the links of the record are different after the conversion",
                "после перевода ссылки записи другие").into());
        }
    }
    *rec = new;
    Ok(Some(out))
}
