//! JSON text for humans and git: an object or array that fits on a line is written on one line
//! (`{ "EDID": "Sword" }`, `{ "X": 0, "Y": 0, "Z": 0 }`), the rest one element per line.

use serde_json::Value as Json;

/// Line width up to which a value is written on one line.
const WIDTH: usize = 100;

/// A value with indent `indent` (the first line without indent; the caller puts it).
pub(crate) fn pretty(v: &Json, indent: &str) -> String {
    let mut out = String::new();
    write(v, indent, indent.len(), &mut out);
    out
}

/// One line: `{ "a": 1, "b": [1, 2] }`.
fn inline(v: &Json, out: &mut String) {
    match v {
        Json::Array(a) if !a.is_empty() => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                inline(x, out);
            }
            out.push(']');
        }
        Json::Object(m) if !m.is_empty() => {
            out.push_str("{ ");
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&Json::String(k.clone()).to_string());
                out.push_str(": ");
                inline(x, out);
            }
            out.push_str(" }");
        }
        Json::Array(_) => out.push_str("[]"),
        Json::Object(_) => out.push_str("{}"),
        x => out.push_str(&x.to_string()),
    }
}

/// `used` is how many characters of the line are already taken (indent, key).
fn write(v: &Json, indent: &str, used: usize, out: &mut String) {
    let mut one = String::new();
    inline(v, &mut one);
    let fits = used + one.len() <= WIDTH;
    match v {
        Json::Array(a) if !fits && !a.is_empty() => {
            let inner = format!("{indent}  ");
            out.push_str("[\n");
            for (i, x) in a.iter().enumerate() {
                out.push_str(&inner);
                write(x, &inner, inner.len(), out);
                out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
            }
            out.push_str(indent);
            out.push(']');
        }
        Json::Object(m) if !fits && !m.is_empty() => {
            let inner = format!("{indent}  ");
            out.push_str("{\n");
            for (i, (k, x)) in m.iter().enumerate() {
                let key = Json::String(k.clone()).to_string();
                out.push_str(&inner);
                out.push_str(&key);
                out.push_str(": ");
                write(x, &inner, inner.len() + key.len() + 2, out);
                out.push_str(if i + 1 < m.len() { ",\n" } else { "\n" });
            }
            out.push_str(indent);
            out.push('}');
        }
        _ => out.push_str(&one),
    }
}
