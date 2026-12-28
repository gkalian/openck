//! Report: which records of a plugin go to `"$body"` and why (by type, with examples).
//! `cargo run --release -p openck-json --example raw_bodies -- <plugin>`

use std::collections::BTreeMap;

use openck_esp::Plugin;
use openck_json::{ExportOptions, Records};

fn main() {
    let path = std::env::args().nth(1).expect("путь к плагину");
    let plugin = Plugin::open(&path).unwrap();
    let name = std::path::Path::new(&path)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let recs = Records::new(&plugin, &ExportOptions::new(&name));
    let mut by: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    for rec in std::iter::once(&plugin.header).chain(plugin.records()) {
        if let Some(w) = recs.why_raw_body(rec) {
            let short: String = w.chars().take(60).collect();
            let key = format!(
                "{} | {}",
                String::from_utf8_lossy(&rec.sig().0),
                short.split(':').next().unwrap_or("")
            );
            let e = by.entry(key).or_default();
            e.0 += 1;
            if e.1.len() < 3 {
                let w: String = w.chars().take(400).collect();
                e.1.push(format!("{:08X}: {w}", rec.form_id().0));
            }
        }
    }
    for (k, (n, ex)) in by {
        println!("{n:7}  {k}");
        for e in ex {
            println!("           {e}");
        }
    }
}
