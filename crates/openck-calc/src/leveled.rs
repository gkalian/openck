//! Order of LVLI/LVLN/LVSP entries: by level. `COED` (owner) follows its `LVLO` and moves with it.

use openck_esp::{Field, Record, Sig};

use crate::{Error, Result, u16_at};

const LVLO: Sig = Sig(*b"LVLO");
const COED: Sig = Sig(*b"COED");

fn level(f: &Field) -> u16 {
    u16_at(&f.data, 0).unwrap_or(0)
}

/// Entries are ordered by level.
pub fn is_sorted(rec: &Record) -> Result<bool> {
    let fields = rec.fields()?;
    Ok(fields.iter().filter(|f| f.sig == LVLO).is_sorted_by_key(level))
}

/// Sort entries by level; entries of the same level keep their order. `true` means the record changed.
pub fn sort(rec: &mut Record) -> Result<bool> {
    if !matches!(&rec.sig().0, b"LVLI" | b"LVLN" | b"LVSP") {
        return Err(Error::WrongType(rec.sig()));
    }
    if is_sorted(rec)? {
        return Ok(false);
    }
    let mut fields = rec.fields()?;
    let start = fields.iter().position(|f| f.sig == LVLO).unwrap_or(0);
    let end = fields
        .iter()
        .rposition(|f| f.sig == LVLO || f.sig == COED)
        .map_or(start, |p| p + 1);
    let mut groups: Vec<Vec<Field>> = Vec::new();
    for f in fields.drain(start..end).collect::<Vec<_>>() {
        match groups.last_mut() {
            Some(g) if f.sig != LVLO => g.push(f),
            _ => groups.push(vec![f]),
        }
    }
    groups.sort_by_key(|g| level(&g[0]));
    fields.splice(start..start, groups.into_iter().flatten());
    rec.set_fields(fields);
    Ok(true)
}
