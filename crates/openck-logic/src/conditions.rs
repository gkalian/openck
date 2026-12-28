//! Editing condition lists right in the record's subrecords. The `CITC` counter, if it precedes a list, is kept
//! correct.

use openck_conditions::{Condition, encode_list, lists};
use openck_esp::{Field, Sig};

use crate::{Error, Result, field, u32_at};

pub const CITC: Sig = Sig(*b"CITC");

/// Replace condition list number `n` (in record order). An empty one removes the conditions.
pub fn set_list(fields: &mut Vec<Field>, n: usize, conds: &[Condition]) -> Result<()> {
    let l = lists(fields)?.into_iter().nth(n).ok_or(Error::NoList(n))?;
    put(fields, l.fields, conds);
    Ok(())
}

/// Put a new condition list before subrecord `at` (the record has no conditions at this place yet).
pub fn insert_list(fields: &mut Vec<Field>, at: usize, conds: &[Condition]) {
    let at = at.min(fields.len());
    put(fields, at..at, conds);
}

fn put(fields: &mut Vec<Field>, r: std::ops::Range<usize>, conds: &[Condition]) {
    let start = r.start;
    fields.splice(r, encode_list(conds));
    if start > 0 && fields[start - 1].sig == CITC {
        fields[start - 1] = field(b"CITC", (conds.len() as u32).to_le_bytes());
    }
}

/// Edit condition list number `n`.
pub fn edit(fields: &mut Vec<Field>, n: usize, f: impl FnOnce(&mut Vec<Condition>)) -> Result<()> {
    let mut v = lists(fields)?.into_iter().nth(n).ok_or(Error::NoList(n))?.conditions;
    f(&mut v);
    set_list(fields, n, &v)
}

/// `CITC` counters that disagree with the number of conditions after them: subrecord index, written, actual.
pub fn bad_counts(fields: &[Field]) -> Result<Vec<(usize, u32, u32)>> {
    let l = lists(fields)?;
    let mut out = Vec::new();
    for (i, f) in fields.iter().enumerate().filter(|f| f.1.sig == CITC) {
        let have = l.iter().find(|x| x.fields.start == i + 1).map_or(0, |x| x.conditions.len() as u32);
        let says = u32_at(&f.data, 0).unwrap_or(0);
        if says != have {
            out.push((i, says, have));
        }
    }
    Ok(out)
}
