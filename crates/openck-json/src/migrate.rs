//! Reading documents of older versions: "what was renamed" rules are applied to a record in version order.
//!
//! To bump the version: increase [`crate::FORMAT`], add the migration rules from the old one to [`STEPS`]. Always write
//! with the current version.

use serde_json::{Map, Value as Json};

/// A migration rule from version `from` to `from + 1`.
pub(crate) struct Step {
    pub from: u32,
    /// Record type; `*` means any.
    pub record: &'static str,
    /// Subrecord; `*` means any.
    pub sub: &'static str,
    /// The old field name.
    pub old: &'static str,
    pub new: &'static str,
}

/// Migrations. While there is only one version, there are none.
pub(crate) const STEPS: &[Step] = &[];

/// Rename a field at any depth; key order is kept (it matters when writing).
fn rename(j: &mut Json, old: &str, new: &str) {
    match j {
        Json::Object(m) => {
            let taken = std::mem::take(m);
            let mut out = Map::new();
            for (k, mut v) in taken {
                rename(&mut v, old, new);
                // `$in` is a path by schema member names.
                if k == "$in" {
                    path(&mut v, old, new);
                }
                out.insert(if k == old { new.to_string() } else { k }, v);
            }
            *m = out;
        }
        Json::Array(a) => a.iter_mut().for_each(|x| rename(x, old, new)),
        _ => {}
    }
}

fn path(v: &mut Json, old: &str, new: &str) {
    match v {
        Json::String(s) if s == old => *s = new.to_string(),
        Json::Array(a) => a.iter_mut().for_each(|x| path(x, old, new)),
        _ => {}
    }
}

/// Bring a record of version `from` to version `to`.
pub(crate) fn migrate(j: &mut Json, from: u32, to: u32, steps: &[Step]) {
    for v in from..to {
        let kind = j.get("type").and_then(Json::as_str).unwrap_or_default().to_string();
        for s in steps.iter().filter(|s| s.from == v && (s.record == "*" || s.record == kind)) {
            let Some(Json::Array(fields)) = j.get_mut("fields") else { continue };
            for f in fields {
                let Json::Object(m) = f else { continue };
                for (k, x) in m.iter_mut() {
                    if k == "$in" {
                        path(x, s.old, s.new);
                    } else if s.sub == "*" || k == s.sub {
                        rename(x, s.old, s.new);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn steps_chain_and_keep_order() {
        let step = |from, record, sub, old, new| Step { from, record, sub, old, new };
        let steps = [
            step(1, "WEAP", "DATA", "Value", "Price"),
            step(2, "*", "*", "Price", "Cost"),
            step(2, "ARMO", "*", "Weight", "Mass"),
        ];
        let mut j = json!({ "type": "WEAP", "fields": [
            { "DATA": { "Value": 1, "Weight": 2.0, "L": [{ "Value": 3 }] }, "$in": ["Value"] },
            { "DNAM": { "Value": 5 } }
        ] });
        migrate(&mut j, 1, 3, &steps);
        let want = json!({ "type": "WEAP", "fields": [
            { "DATA": { "Cost": 1, "Weight": 2.0, "L": [{ "Cost": 3 }] }, "$in": ["Value"] },
            { "DNAM": { "Value": 5 } }
        ] });
        // `$in` next to a subrecord is a path by record members; it changes by the same rules.
        let mut want = want;
        want["fields"][0]["$in"] = json!(["Cost"]);
        assert_eq!(j, want);
        let keys: Vec<&String> = j["fields"][0]["DATA"].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["Cost", "Weight", "L"]);
        let before = j.clone();
        migrate(&mut j, 3, 3, &steps);
        assert_eq!(j, before);
    }
}
