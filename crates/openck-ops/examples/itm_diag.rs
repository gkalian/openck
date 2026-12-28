//! Debugging: how overrides not recognized as ITM differ from the master —
//! `cargo run --release -p openck-ops --example itm_diag -- <plugin>` with OPENCK_SKYRIM_DIR.

use std::collections::BTreeMap;

use openck_esp::{FormId, RecordFlags};
use openck_model::{Item, Options, decode_opts};
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn main() {
    let name = std::env::args().nth(1).expect("плагин");
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[(name.clone(), true)], &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let p = set.position(&name).unwrap();
    let masters = &set.plugins[p].masters;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut examples: BTreeMap<String, String> = BTreeMap::new();
    let mut overrides = 0;
    let (mut eq_last, mut eq_first, mut eq_first_only, mut eq_last_only) = (0, 0, 0, 0);
    for rec in set.plugins[p].plugin.records() {
        let g = set.to_global(p, rec.form_id());
        let Some(q) = set.chain(g).into_iter().rfind(|q| masters.contains(q)) else {
            continue;
        };
        if rec.header.flags.has(RecordFlags::DELETED) {
            continue;
        }
        overrides += 1;
        let theirs = set.record(q, g).unwrap();
        let first = set.chain(g)[0];
        let l = openck_ops::clean::same_record(&set, p, rec, q, theirs);
        let f = first != p
            && openck_ops::clean::same_record(&set, p, rec, first, set.record(first, g).unwrap());
        eq_last += l as usize;
        eq_first += f as usize;
        eq_first_only += (f && !l) as usize;
        eq_last_only += (l && !f) as usize;
        if l {
            continue;
        }
        let mut what = Vec::new();
        let mask = !RecordFlags::COMPRESSED;
        if rec.header.flags.0 & mask != theirs.header.flags.0 & mask {
            what.push(format!(
                "флаги {:#x}",
                (rec.header.flags.0 ^ theirs.header.flags.0) & mask
            ));
        }
        let dec = |pl: usize, r: &openck_esp::Record| {
            let localized = set.plugins[pl].plugin.flags().has(RecordFlags::LOCALIZED);
            let mut v = decode_opts(
                r,
                &Options {
                    localized,
                    lookup: None,
                },
            )
            .unwrap()
            .unwrap();
            v.map_form_ids(|id| set.to_global(pl, FormId(id)).0);
            v.canonical()
        };
        let (a, b) = (dec(p, rec), dec(q, theirs));
        let sigs = |v: &openck_model::RecordValue| -> Vec<String> {
            v.items
                .iter()
                .map(|it| match it {
                    Item::Sub { path, .. } | Item::Raw { path, .. } => {
                        String::from_utf8_lossy(&openck_model::sub_def(v.def, path).unwrap().sig)
                            .into_owned()
                    }
                    Item::Unknown(f) => f.sig.to_string(),
                })
                .collect()
        };
        let (sa, sb) = (sigs(&a), sigs(&b));
        if std::env::var("ITM_SHOW").ok().as_deref() == Some(&format!("{g}")) {
            println!(
                "{g}: {sa:?}
   vs {sb:?}"
            );
            for (x, y) in a.items.iter().zip(&b.items) {
                if x != y {
                    println!(
                        "  A {x:?}
  B {y:?}"
                    );
                }
            }
        }
        if sa != sb {
            what.push(format!(
                "набор подзаписей: {:?} vs {:?}",
                sa.len(),
                sb.len()
            ));
        } else {
            for (i, (x, y)) in a.items.iter().zip(&b.items).enumerate() {
                if x != y {
                    what.push(format!("[{}]", sa[i]));
                }
            }
        }
        let key = format!("{} {}", rec.sig(), what.join(" "));
        *kinds.entry(key.clone()).or_default() += 1;
        examples.entry(key).or_insert(format!("{g}"));
    }
    let mut v: Vec<_> = kinds.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    println!(
        "{name}: override (не удалённых) {overrides}; равны последнему мастеру {eq_last}, исходной версии {eq_first} (только исходной {eq_first_only}, только последнему {eq_last_only})"
    );
    for (k, n) in v.iter().take(40) {
        println!("{n:>6}  {k}  (пример {})", examples[k]);
    }
}
