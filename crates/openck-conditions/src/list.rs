//! Condition lists in the subrecords of a record: consecutive CTDAs, each with its own CIS1/CIS2.

use std::ops::Range;

use openck_esp::Field;

use crate::{CIS1, CIS2, CTDA, Condition, Error, Result};

/// A condition list of a record.
#[derive(Clone, Debug, PartialEq)]
pub struct ConditionList {
    /// Indices of the list's subrecords in the record.
    pub fields: Range<usize>,
    pub conditions: Vec<Condition>,
}

/// All condition lists. A list is a run of CTDA/CIS1/CIS2; any other subrecord
/// closes it. PERK, QUST and PACK have several lists in a record, separated by their own subrecords
/// (PRKC, NEXT, …).
pub fn lists(fields: &[Field]) -> Result<Vec<ConditionList>> {
    let mut out: Vec<ConditionList> = Vec::new();
    let mut open = false;
    for (i, f) in fields.iter().enumerate() {
        if f.sig == CTDA {
            let c = Condition::decode(&f.data)?;
            if !open {
                out.push(ConditionList {
                    fields: i..i,
                    conditions: Vec::new(),
                });
                open = true;
            }
            let l = out.last_mut().unwrap();
            l.conditions.push(c);
            l.fields.end = i + 1;
        } else if f.sig == CIS1 || f.sig == CIS2 {
            if !open {
                return Err(Error::Orphan(f.sig));
            }
            let l = out.last_mut().unwrap();
            let k = (f.sig == CIS2) as usize;
            let c = l.conditions.last_mut().unwrap();
            if c.strings[k].is_some() {
                return Err(Error::Repeated(f.sig));
            }
            c.strings[k] = Some(f.data.to_vec());
            l.fields.end = i + 1;
        } else {
            open = false;
        }
    }
    Ok(out)
}

/// List subrecords: for each condition, CTDA, then CIS1 and CIS2.
pub fn encode_list(conds: &[Condition]) -> Vec<Field> {
    conds.iter().flat_map(|c| c.encode()).collect()
}
