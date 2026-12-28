#![allow(dead_code)] // Examples and tests need different parts.
//! PEX to text for comparison: ignoring table order and name case.
use openck_papyrus::pex::{Data, Function, OPCODES, Pex};

fn data(p: &Pex, d: &Data) -> String {
    match d {
        Data::None => "none".into(),
        Data::Ident(s) => p.text(*s).to_lowercase(),
        Data::Str(s) => format!("{:?}", p.text(*s).to_lowercase()),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => format!("{f:?}f"),
        Data::Bool(b) => format!("b{b}"),
    }
}

fn function(p: &Pex, f: &Function, lines: Option<&Vec<u16>>, out: &mut String, with: bool) {
    let low = |s| p.text(s).to_lowercase();
    let v = |l: &[(u16, u16)]| l.iter().map(|(n, t)| format!("{} {}", low(*t), low(*n))).collect::<Vec<_>>().join(", ");
    out.push_str(&format!("  {} ({}) {} {} {:?}\n  locals {}\n", low(f.ret), v(&f.params), f.flags, f.user_flags, p.text(f.doc).to_lowercase(), v(&f.locals)));
    for (i, c) in f.code.iter().enumerate() {
        let a: Vec<String> = c.args.iter().map(|d| data(p, d)).collect();
        let l = if with && lines.is_some_and(|l| l.len() == f.code.len()) { lines.and_then(|l| l.get(i)).copied().unwrap_or(0) } else { 0 };
        out.push_str(&format!("    [{l}] {} {}\n", OPCODES[c.op as usize].0, a.join(" | ")));
    }
    // The compiler sometimes attributes a state function's lines to the empty state (we attribute them to its own): not
    // compared.
}

/// Parts of the file: the part name and its form. `lines` includes debug lines.
pub fn parts(p: &Pex, lines: bool) -> Vec<(String, String)> {
    let low = |s| p.text(s).to_lowercase();
    let mut out = Vec::new();
    for o in &p.objects {
        out.push(("объект".into(), format!("{} {} {:?} {} {}", low(o.name), low(o.parent), p.text(o.doc).to_lowercase(), o.user_flags, low(o.auto_state))));
        for v in &o.variables {
            out.push((format!("переменная {}", low(v.name)), format!("{} {} {}", low(v.ty), v.user_flags, data(p, &v.value))));
        }
        let dbg = |st: &str, n: u16, k: u8| p.debug.iter().flat_map(|d| &d.functions).find(|f| low(f.state) == st && low(f.function) == low(n) && f.kind == k).map(|f| &f.lines);
        for x in &o.properties {
            out.push((format!("свойство {}", low(x.name)), format!("{} {:?} {} {} {:?}", low(x.ty), p.text(x.doc).to_lowercase(), x.user_flags, x.flags, x.auto_var.map(low))));
            for (f, k) in [(&x.read, 1), (&x.write, 2)] {
                if let Some(f) = f {
                    let mut s = String::new();
                    function(p, f, dbg("", x.name, k), &mut s, lines);
                    out.push((format!("свойство {} {k}", low(x.name)), s));
                }
            }
        }
        for st in &o.states {
            let name = low(st.name);
            out.push((format!("состояние {name}"), String::new()));
            for (n, f) in &st.functions {
                let mut s = String::new();
                function(p, f, dbg(&name, *n, 0), &mut s, lines);
                out.push((format!("функция {name}.{}", low(*n)), s));
            }
        }
    }
    out.sort();
    out
}

/// The same thing, with debug lines. The compiler sometimes attributes state function lines to the empty state: those
/// are
/// not compared.
pub fn same(ours: &Pex, theirs: &Pex) -> bool {
    let (a, b) = (parts(ours, true), parts(theirs, true));
    let (c, d) = (parts(ours, false), parts(theirs, false));
    c == d && a.iter().zip(&b).all(|(x, y)| x == y || y.1.contains("    [0]"))
}

/// Where an instruction writes (argument index).
fn dest(op: u8) -> Option<usize> {
    match OPCODES[op as usize].0 {
        "callmethod" | "callstatic" | "propget" => Some(2),
        "callparent" | "array_findelement" | "array_rfindelement" => Some(1),
        "nop" | "jmp" | "jmpt" | "jmpf" | "return" | "propset" | "array_setelement" => None,
        _ => Some(0),
    }
}

/// Code without temporary variable names: a read is the index of the instruction that last wrote the value. An
/// overwritten
/// live value gives a different index.
fn flow(p: &Pex, f: &Function) -> String {
    let mut last: std::collections::HashMap<String, usize> = Default::default();
    let mut out = String::new();
    for (i, c) in f.code.iter().enumerate() {
        let d = dest(c.op);
        let mut a = Vec::new();
        for (k, x) in c.args.iter().enumerate() {
            let mut s = data(p, x);
            // Same-named variables of different blocks do not live together: the rename index does not affect the
            // meaning.
            if let Some(m) = s.strip_prefix("::mangled_").and_then(|m| m.rsplit_once('_')) {
                s = m.0.to_string();
            }
            a.push(match (s.starts_with("::temp"), d == Some(k)) {
                (false, _) => s,
                (true, true) => "→".into(),
                (true, false) => format!("#{:?}", last.get(&s)),
            });
        }
        if let Some(d) = d {
            last.insert(data(p, &c.args[d]), i);
        }
        out.push_str(&format!("{} {}\n", OPCODES[c.op as usize].0, a.join(" | ")));
    }
    let v = |l: &[(u16, u16)]| {
        let mut v: Vec<String> = l.iter().map(|(n, t)| format!("{} {}", p.text(*t), p.text(*n)).to_lowercase()).filter(|s| !s.contains(" ::temp") && !s.contains(" ::nonevar")).collect();
        for s in &mut v {
            if let Some((t, m)) = s.split_once(" ::mangled_") {
                *s = format!("{t} {}", m.rsplit_once('_').map_or(m, |x| x.0));
            }
        }
        v.sort();
        v.join(", ")
    };
    out + &v(&f.params) + "
" + &v(&f.locals)
}

/// Lines are equal, except for a PapyrusCompiler bug: when writing an array element it puts the value into a temporary
/// variable, and computing the index overwrites it. In our code the write must take what `assign` put there.
fn like(ours: &str, theirs: &str) -> bool {
    let (a, b): (Vec<&str>, Vec<&str>) = (ours.lines().collect(), theirs.lines().collect());
    a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| {
            let place = |s: &str| s.rsplit_once("#Some(").and_then(|s| s.1.trim_end_matches(')').parse::<usize>().ok());
            let clobbered = || match (place(x), place(y)) {
                (Some(i), Some(j)) => {
                    let cut = |s: &str| s.rsplit_once(" | ").map(|s| s.0.to_string());
                    x.starts_with("array_setelement") && i != j && cut(x) == cut(y) && a.get(i).is_some_and(|l| l.starts_with("assign →")) && b.get(j).is_some_and(|l| !l.starts_with("assign →"))
                }
                _ => false,
            };
            x == y || clobbered()
        })
}

/// The same meaning: the same declarations, instructions and value flow.
pub fn meaning(ours: &Pex, theirs: &Pex) -> Result<(), String> {
    let list = |p: &Pex| -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = parts(p, false).into_iter().filter(|x| !x.0.starts_with("функция") && !x.0.ends_with(" 1") && !x.0.ends_with(" 2")).collect();
        for o in &p.objects {
            for x in &o.properties {
                for (f, k) in [(&x.read, "get"), (&x.write, "set")] {
                    v.extend(f.iter().map(|f| (format!("{}.{k}", p.text(x.name).to_lowercase()), flow(p, f))));
                }
            }
            for s in &o.states {
                v.extend(s.functions.iter().map(|(n, f)| (format!("{}.{}", p.text(s.name), p.text(*n)).to_lowercase(), flow(p, f))));
            }
        }
        v.sort();
        v
    };
    let (a, b) = (list(ours), list(theirs));
    if a.len() != b.len() {
        return Err(format!("частей {} и {}", a.len(), b.len()));
    }
    match a.iter().zip(&b).find(|(x, y)| x.0 != y.0 || !like(&x.1, &y.1)) {
        None => Ok(()),
        Some((x, y)) => Err(format!("{} / {}: {:?}", x.0, y.0, x.1.lines().zip(y.1.lines()).find(|(p, q)| !like(p, q) && p != q && !p.starts_with("array_setelement")).or(x.1.lines().zip(y.1.lines()).find(|(p, q)| p != q)))),
    }
}
