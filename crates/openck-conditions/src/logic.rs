//! How the CK combines the conditions of a list: the OR flag joins a condition with the next one, and OR is evaluated
//! before AND. `A OR, B AND, C OR, D` means `(A OR B) AND (C OR D)`
//! (CK wiki, "Conditions"; docs/formats/conditions.md).

use std::ops::Range;

use crate::{Condition, Names};

/// Groups of consecutive conditions joined by OR. The list is true when every group is true.
/// The OR flag of the last condition joins it with nothing.
pub fn groups(conds: &[Condition]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in conds.iter().enumerate() {
        if !c.is_or() || i + 1 == conds.len() {
            out.push(start..i + 1);
            start = i + 1;
        }
    }
    out
}

/// The whole list as one string with parentheses: `(A OR B) AND C`. A condition without the AND/OR link.
pub fn expression(conds: &[Condition], names: &dyn Names) -> String {
    let gs = groups(conds);
    let many = gs.len() > 1;
    gs.iter()
        .map(|g| {
            let parts: Vec<String> = conds[g.clone()]
                .iter()
                .map(|c| crate::text::render_with(c, names, false))
                .collect();
            if parts.len() > 1 && many {
                format!("({})", parts.join(" OR "))
            } else {
                parts.join(" OR ")
            }
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}
