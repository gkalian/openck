//! Builds a plugin with edited forms of every type for checking in the CK (docs/ck/form-gaps.md): of each type a few forms of
//! Skyrim.esm that together have as many different subrecords as possible, every fractional number moved by a quarter.
//! `cargo run --release -p openck-session --example windows_probe -- <game folder> <out.esp> [forms of a type]`: the plugin is
//! saved into the Data of that folder and copied to the file.

use std::collections::BTreeSet;

use openck_esp::Sig;
use openck_model::{Item, Value};
use openck_session::*;

const NAME: &str = "OpenCK_Windows.esp";
/// What lies in a cell or a world is checked by the other probes.
const PLACED: [&[u8; 4]; 17] = [
    b"TES4", b"CELL", b"WRLD", b"REFR", b"ACHR", b"LAND", b"NAVM", b"NAVI", b"PMIS", b"PARW", b"PBAR", b"PBEA", b"PCON", b"PFLA", b"PHZD", b"PGRE", b"REGN",
];

fn nudge(v: &mut Value) -> usize {
    match v {
        Value::Float(x) if x.is_finite() && x.abs() < 1e6 => {
            *x += 0.25;
            1
        }
        Value::Struct(v) | Value::Array(v) => v.iter_mut().map(nudge).sum(),
        Value::Union(_, v) => nudge(v),
        _ => 0,
    }
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (game, out) = match &args[..] {
        [g, o, ..] => (g, o),
        _ => return Err("windows_probe <game folder> <out.esp> [forms of a type]".into()),
    };
    let most: usize = args.get(2).map_or(Ok(4), |n| n.parse())?;
    let _ = std::fs::remove_file(std::path::Path::new(game).join("Data").join(NAME));
    let mut s = Session::open(&OpenOptions { game: game.into(), plugins: vec!["Skyrim.esm".into()], active: Active::New(NAME.into()) })?;
    for d in openck_defs::RECORDS {
        if PLACED.contains(&&d.sig) {
            continue;
        }
        let sig = Sig(d.sig);
        let mut all: Vec<_> = s
            .forms_of(sig)
            .into_iter()
            .filter_map(|g| {
                let r = s.set.winner(g)?.1;
                let f = r.fields().ok()?;
                (!r.header.flags.has(openck_esp::RecordFlags::DELETED) && !f.is_empty()).then(|| (g, f.iter().map(|f| f.sig).collect::<BTreeSet<_>>()))
            })
            .collect();
        let mut seen = BTreeSet::new();
        let mut line = Vec::new();
        for _ in 0..most {
            let Some(i) = (0..all.len()).max_by_key(|i| (all[*i].1.difference(&seen).count(), usize::MAX - i)) else { break };
            let (g, has) = all.swap_remove(i);
            if !line.is_empty() && has.is_subset(&seen) {
                break;
            }
            seen.extend(has);
            let mut form = s.open_form(g)?;
            let mut n: usize = form.value.items.iter_mut().map(|i| if let Item::Sub { value, .. } = i { nudge(value) } else { 0 }).sum();
            if n == 0
                && let Some(mut name) = form.bytes(b"EDID")
            {
                name.insert(name.len() - 1, b'X');
                form.set_bytes(b"EDID", Some(&name))?;
                n = 1;
            }
            match s.apply(&form) {
                Ok(true) => line.push(format!("{g}:{n}")),
                Ok(false) => line.push(format!("{g}: same")),
                Err(e) => line.push(format!("{g}: {e}")),
            }
        }
        println!("{sig} {}", line.join(" "));
    }
    let saved = s.save(false)?;
    println!("{:#?}", saved.report);
    if !saved.written {
        return Err("not written".into());
    }
    std::fs::copy(&saved.path, out)?;
    Ok(())
}
