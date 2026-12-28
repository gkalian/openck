//! Model coverage accounting on real files → `crates/openck-model/COVERAGE.md`.
//!
//! Run: `cargo run --release -p openck-model --example coverage` with `OPENCK_SKYRIM_DIR`. For each
//! record type: how many subrecords were parsed into values, how many stayed as bytes (and why), how many
//! are outside the schema; types missing from the schema. It also checks the byte-exact invariant (fails if broken).
//! Plugins are read as one set in load order, so callbacks can look up the record type by FormID.

use std::collections::BTreeMap;
use std::fmt::Write;

use openck_esp::{FormId, Plugin, RecordFlags, encode_fields};
use openck_model::{FormLookup, Item, Options, RawReason, decode_opts, sub_def};
use openck_plugins::{LoadOrder, PluginSet};

/// MVP types (docs/ROADMAP.md, stage 1).
const MVP: &[&str] = &[
    "WEAP", "ARMO", "ARMA", "AMMO", "MISC", "BOOK", "KEYM", "ALCH", "INGR", "SLGM", "SCRL", "CONT",
    "LVLI", "LVLN", "LVSP", "FLST", "KYWD", "GLOB", "GMST", "NPC_", "SPEL", "ENCH", "MGEF", "OTFT",
    "COBJ", "STAT", "MSTT", "FURN", "DOOR", "ACTI", "LIGH", "TREE", "FLOR",
];

#[derive(Default)]
struct Counts {
    records: usize,
    subs: usize,
    values: usize,
    raw: usize,
    unknown: usize,
}

fn main() {
    let paths = openck_testdata::existing(openck_testdata::PLUGINS);
    if paths.is_empty() {
        eprintln!("нет данных игры — задайте OPENCK_SKYRIM_DIR");
        std::process::exit(2);
    }
    let mut by_type: BTreeMap<String, Counts> = BTreeMap::new();
    let mut not_in_schema: BTreeMap<String, usize> = BTreeMap::new();
    let mut raw: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    let mut unknown: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut files = Vec::new();
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let data_dir = paths[0].parent().unwrap();
    // The set: plugins whose masters are all among the test ones; the rest are parsed without FormID lookup.
    let mut kept = names.clone();
    let mut alone = Vec::new();
    let order = loop {
        match LoadOrder::from_names(data_dir, &kept) {
            Ok(o) => break o,
            Err(openck_plugins::Error::MissingMaster { plugin, .. }) => {
                kept.retain(|n| *n != plugin);
                alone.push(plugin);
            }
            Err(e) => panic!("{e}"),
        }
    };
    let set = PluginSet::load(data_dir, &order).unwrap();
    let alone: Vec<(String, Plugin)> = alone
        .into_iter()
        .map(|n| {
            let p = Plugin::open(data_dir.join(&n)).unwrap();
            (n, p)
        })
        .collect();
    let lookups: Vec<_> = (0..set.plugins.len())
        .map(|p| {
            let set = &set;
            move |id: u32| {
                set.winner(set.to_global(p, FormId(id)))
                    .map(|(_, r)| r.sig().0)
            }
        })
        .collect();
    let mut jobs: Vec<(&str, &Plugin, Option<FormLookup>)> = Vec::new();
    for (l, f) in set.plugins.iter().zip(&lookups) {
        jobs.push((&l.entry.name, &l.plugin, Some(f as FormLookup)));
    }
    for (n, p) in &alone {
        jobs.push((n, p, None));
    }
    for (name, plugin, lookup) in jobs {
        let opts = Options {
            localized: plugin.flags().has(RecordFlags::LOCALIZED),
            lookup,
        };
        files.push(if lookup.is_some() {
            name.to_string()
        } else {
            format!("{name} (без поиска FormID: нет мастеров)")
        });
        for rec in plugin.records() {
            let sig = rec.sig().to_string();
            let Some(v) = decode_opts(rec, &opts).unwrap() else {
                *not_in_schema.entry(sig).or_default() += 1;
                continue;
            };
            let mut again = Vec::new();
            encode_fields(&v.fields().unwrap(), &mut again);
            assert_eq!(
                again,
                rec.decompressed().unwrap().as_ref(),
                "{name}: {sig} {} кодируется не байт в байт",
                rec.form_id()
            );
            let c = by_type.entry(sig.clone()).or_default();
            c.records += 1;
            for it in &v.items {
                c.subs += 1;
                match it {
                    Item::Sub { .. } => c.values += 1,
                    Item::Raw {
                        path,
                        field,
                        reason,
                    } => {
                        c.raw += 1;
                        let sd = sub_def(v.def, path);
                        let what = format!("{} {}", field.sig, sd.map(|s| s.name).unwrap_or("?"));
                        let why = match reason {
                            RawReason::Short => "данных меньше схемы".to_string(),
                            RawReason::Trailing => "лишние байты после разбора".to_string(),
                            RawReason::Mismatch => "кодируется в другие байты".to_string(),
                            RawReason::Callback(c) => format!("коллбэк `{c}`"),
                            RawReason::NoFormLookup => "нужен поиск FormID".to_string(),
                            RawReason::CountPath(p) => format!("счётчик по пути `{p}`"),
                        };
                        *raw.entry((sig.clone(), what, why)).or_default() += 1;
                    }
                    Item::Unknown(f) => {
                        c.unknown += 1;
                        *unknown.entry((sig.clone(), f.sig.to_string())).or_default() += 1;
                    }
                }
            }
        }
    }

    let star = |s: &str| if MVP.contains(&s) { " ★" } else { "" };
    let pct = |a: usize, b: usize| {
        if b == 0 {
            100.0
        } else {
            a as f64 * 100.0 / b as f64
        }
    };
    let total = by_type.values().fold(Counts::default(), |mut t, c| {
        t.records += c.records;
        t.subs += c.subs;
        t.values += c.values;
        t.raw += c.raw;
        t.unknown += c.unknown;
        t
    });

    let mut s = String::new();
    let _ = writeln!(s, "# Покрытие модели на реальных файлах\n");
    let _ = writeln!(
        s,
        "Сгенерировано `cargo run --release -p openck-model --example coverage` — не править руками. Что \
         понимает схема — `crates/openck-defs/COVERAGE.md`.\n"
    );
    let _ = writeln!(s, "Файлы: {}.\n", files.join(", "));
    let _ = writeln!(
        s,
        "**Итог:** записей по схеме — {}; подзаписей — {}: значениями {} ({:.2} %), байтами {}, вне схемы {}. \
         Записей типов вне схемы — {}. Все записи по схеме кодируются обратно байт в байт.\n",
        total.records,
        total.subs,
        total.values,
        pct(total.values, total.subs),
        total.raw,
        total.unknown,
        not_in_schema.values().sum::<usize>()
    );

    let _ = writeln!(s, "## По типам записей\n");
    let _ = writeln!(
        s,
        "★ — MVP. «Полностью» — все подзаписи этого типа во всех файлах разобраны в значения.\n"
    );
    let _ = writeln!(
        s,
        "| Тип | Записей | Подзаписей | Значениями | Байтами | Вне схемы | Полностью |\n|---|---|---|---|---|---|---|"
    );
    for (sig, c) in &by_type {
        let full = if c.raw == 0 && c.unknown == 0 {
            "✅"
        } else {
            ""
        };
        let _ = writeln!(
            s,
            "| {sig}{} | {} | {} | {} ({:.1} %) | {} | {} | {full} |",
            star(sig),
            c.records,
            c.subs,
            c.values,
            pct(c.values, c.subs),
            c.raw,
            c.unknown
        );
    }

    let _ = writeln!(s, "\n## Почему байтами\n");
    if raw.is_empty() {
        let _ = writeln!(s, "Нет.");
    } else {
        let mut rows: Vec<_> = raw.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let _ = writeln!(
            s,
            "| Тип | Подзапись | Причина | Сколько |\n|---|---|---|---|"
        );
        for ((sig, what, why), n) in rows {
            let _ = writeln!(s, "| {sig}{} | {what} | {why} | {n} |", star(sig));
        }
    }

    let _ = writeln!(s, "\n## Подзаписи вне схемы\n");
    if unknown.is_empty() {
        let _ = writeln!(s, "Нет.");
    } else {
        let _ = writeln!(s, "| Тип | Подзапись | Сколько |\n|---|---|---|");
        let mut rows: Vec<_> = unknown.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        for ((sig, sub), n) in rows {
            let _ = writeln!(s, "| {sig}{} | {sub} | {n} |", star(sig));
        }
    }

    let _ = writeln!(s, "\n## Типы вне схемы\n");
    let _ = writeln!(
        s,
        "Записи хранятся байтами целиком. Почему тип не в схеме — `crates/openck-defs/COVERAGE.md`.\n"
    );
    if not_in_schema.is_empty() {
        let _ = writeln!(s, "Нет.");
    } else {
        let _ = writeln!(s, "| Тип | Записей |\n|---|---|");
        for (sig, n) in &not_in_schema {
            let _ = writeln!(s, "| {sig}{} | {n} |", star(sig));
        }
    }

    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("COVERAGE.md");
    std::fs::write(&out, s).unwrap();
    println!(
        "подзаписей значениями {:.2} % ({} из {}), байтами {}, вне схемы {}; {}",
        pct(total.values, total.subs),
        total.values,
        total.subs,
        total.raw,
        total.unknown,
        out.display()
    );
}
