//! Fragments of the test set: all PSC with a CK region round trip byte-exact; script names
//! in VMAD follow the rule; sources against the records' VMAD.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use openck_esp::Sig;
use openck_papyrus::fragments::*;
use openck_papyrus::vmad::Vmad;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

type Stats = BTreeMap<String, usize>;

fn add(m: &mut Stats, k: impl Into<String>, n: usize) {
    *m.entry(k.into()).or_default() += n;
}

/// Source folders: vanilla (`Source\Scripts`) and mods/SKSE (`Scripts\Source`).
fn source_dirs(data: &std::path::Path) -> Vec<PathBuf> {
    ["Source/Scripts", "Scripts/Source"]
        .iter()
        .map(|d| data.join(d))
        .filter(|d| d.is_dir())
        .collect()
}

/// All PSC with a CK region: script name (lowercase) → (path, bytes).
fn sources(data: &std::path::Path) -> HashMap<String, (PathBuf, Vec<u8>)> {
    let mut out = HashMap::new();
    for d in source_dirs(data) {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if !p
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("psc"))
            {
                continue;
            }
            let b = std::fs::read(&p).unwrap();
            if !b.starts_with(BEGIN.as_bytes()) {
                continue;
            }
            let stem = p.file_stem().unwrap().to_string_lossy().to_lowercase();
            out.entry(stem).or_insert((p, b));
        }
    }
    out
}

fn edid(r: &openck_esp::Record) -> String {
    let Ok(f) = r.fields() else { return String::new() };
    f.iter()
        .find(|f| f.sig == Sig(*b"EDID"))
        .map(|e| String::from_utf8_lossy(e.data.strip_suffix(b"\0").unwrap_or(&e.data)).into_owned())
        .unwrap_or_default()
}

#[test]
fn round_trip_sources() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let src = sources(&data);
    let mut st = Stats::new();
    let mut bad = Vec::new();
    let mut other = Vec::new();
    for (path, b) in src.values() {
        add(&mut st, "PSC с областью CK", 1);
        let s = match Source::parse_bytes(b) {
            Ok(s) => s,
            Err(e) => {
                bad.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        if s.to_bytes() != *b {
            bad.push(format!("{}: байты", path.display()));
        }
        add(&mut st, "фрагментов", s.fragments().count());
        add(&mut st, "свойств алиасов", s.aliases().count());
        add(&mut st, "autocast", s.fragments().filter(|f| f.autocast.is_some()).count());
        let n = s.other_lines();
        if n > 0 {
            add(&mut st, "файлов с чужими строками в области CK", 1);
            add(&mut st, "чужих строк", n);
            if other.len() < 10 {
                let first = s.items.iter().find_map(|i| match i {
                    Item::Other(l) => Some(l.clone()),
                    _ => None,
                });
                other.push(format!("{}: {n}, первая {first:?}", path.display()));
            }
        }
        // Whether the CK writes what we consider canonical: preamble and parameters by type.
        for f in s.fragments() {
            let kind = [Kind::Info, Kind::Quest, Kind::Scene, Kind::Package, Kind::Perk]
                .into_iter()
                .find(|k| k.extends().eq_ignore_ascii_case(&s.extends));
            if let Some(k) = kind {
                let pre: Vec<&str> = f.prelude.iter().map(String::as_str).collect();
                add(&mut st, format!("{k:?}: преамбула как у CK {}", pre == k.prelude()), 1);
                add(&mut st, format!("{k:?}: параметры как у CK {}", f.params == k.params()), 1);
                if let Some(a) = &f.autocast {
                    add(
                        &mut st,
                        format!("autocast как у CK {}", *a == Autocast::quest(&a.type_name)),
                        1,
                    );
                }
            }
        }
    }
    for (k, v) in &st {
        eprintln!("{k}: {v}");
    }
    for o in &other {
        eprintln!("чужие: {o}");
    }
    for b in bad.iter().take(20) {
        eprintln!("ОШИБКА {b}");
    }
    assert!(bad.is_empty(), "{} файлов не туда-обратно", bad.len());
}

/// VMAD fragment slots in their order, to rebuild via [`bind`].
/// VMAD with stage and phase fragments sorted by number.
fn unordered(v: &openck_papyrus::vmad::Vmad) -> openck_papyrus::vmad::Vmad {
    let mut v = v.clone();
    match &mut v.fragments {
        Some(openck_papyrus::vmad::Fragments::Quest(q)) => q.fragments.sort_by_key(|f| (f.stage, f.log_entry)),
        Some(openck_papyrus::vmad::Fragments::Scene(s)) => s.phases.sort_by_key(|p| (p.phase, p.flags)),
        _ => {}
    }
    v
}

fn slots(fr: &openck_papyrus::vmad::Fragments) -> Vec<(Slot, String)> {
    use openck_papyrus::vmad::Fragments as F;
    let name = |f: &[u8]| String::from_utf8_lossy(f).into_owned();
    let mut out = Vec::new();
    let ev = |flags: u8, base: [Slot; 3], e: &openck_papyrus::vmad::EventFragments, out: &mut Vec<(Slot, String)>| {
        let mut k = 0;
        for (bit, s) in [1u8, 2, 4].into_iter().zip(base) {
            if flags & bit != 0 {
                out.push((s, name(&e.fragments[k].function)));
                k += 1;
            }
        }
    };
    match fr {
        F::Info(e) => ev(e.flags, [Slot::InfoBegin, Slot::InfoEnd, Slot::InfoEnd], e, &mut out),
        F::Pack(e) => ev(e.flags, [Slot::PackageBegin, Slot::PackageEnd, Slot::PackageChange], e, &mut out),
        F::Scene(sc) => {
            ev(sc.events.flags, [Slot::SceneBegin, Slot::SceneEnd, Slot::SceneEnd], &sc.events, &mut out);
            for p in &sc.phases {
                let slot = if p.flags == 0 { Slot::Timer { action: p.phase } } else { Slot::Phase { phase: p.phase, on_completion: p.flags == 2 } };
                out.push((slot, name(&p.function)));
            }
        }
        F::Quest(q) => {
            for f in &q.fragments {
                out.push((Slot::Stage { stage: f.stage, log_entry: f.log_entry }, name(&f.function)));
            }
        }
        F::Perk(p) => {
            for f in &p.fragments {
                out.push((Slot::PerkEntry { index: f.index }, name(&f.function)));
            }
        }
    }
    out
}

#[test]
fn names_and_vmad() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let src = sources(&data);
    let mut st = Stats::new();
    let mut samples: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut total, mut rebuilt, mut exact) = (0usize, 0usize, 0usize);
    for l in &set.plugins {
        let pl = l.entry.name.clone();
        let own = l.entry.masters.len() as u8;
        l.plugin.visit(|_, r| {
            let Ok(f) = r.fields() else { return };
            let Some(v) = f.iter().find(|f| f.sig == Sig(*b"VMAD")) else { return };
            let v = openck_papyrus::vmad::Vmad::decode(&v.data, r.sig()).unwrap();
            let Some(fr) = &v.fragments else { return };
            let file = String::from_utf8_lossy(fr.file()).into_owned();
            if file.is_empty() {
                add(&mut st, "без скрипта фрагментов (только алиасы)", 1);
                return;
            }
            let kind = Kind::of(r.sig()).unwrap();
            // The name by the rule, for own records; the namespace is taken from the name itself.
            if r.form_id().master_index() == own {
                // The setting value without the `_` separator, which the CK adds itself.
                let ns = file.find(kind.prefix()).map_or("", |p| &file[..p]);
                let ns = ns.strip_suffix('_').unwrap_or(ns);
                let ok = script_name(kind, ns, &edid(r), r.form_id()).eq_ignore_ascii_case(&file);
                // The top byte of the number is the plugin index on the author's machine at creation time (Dawnguard
                // was made
                // as 01, in game it is 02), so it is also checked without it.
                let want = script_name(kind, ns, &edid(r), r.form_id());
                let cut = |s: &str| {
                    let n = s.len();
                    if n >= 8 { format!("{}{}", &s[..n - 8], &s[n - 6..]).to_lowercase() } else { s.to_lowercase() }
                };
                let ok24 = cut(&want) == cut(&file);
                add(&mut st, format!("имя по правилу {ok}, без старшего байта номера {ok24} [{pl}]"), 1);
                if !ok24 && pl == "Dwarfsphere.esp" {
                    samples.entry("Dwarfsphere: имя не по правилу".into()).or_default().push(format!("{file} ← {}", edid(r)));
                }
            }
            // Rebuild VMAD fragments via bind in their original order.
            total += 1;
            let mut w = v.clone();
            w.fragments = match fr {
                openck_papyrus::vmad::Fragments::Quest(q) => Some(openck_papyrus::vmad::Fragments::Quest(openck_papyrus::vmad::QuestFragments {
                    version: 2,
                    file: Vec::new(),
                    fragments: Vec::new(),
                    aliases: q.aliases.clone(),
                })),
                _ => None,
            };
            // Stages and phases in ascending order, as the CK fills its table.
            let mut sl = slots(fr);
            sl.sort_by_key(|(s, _)| match *s {
                Slot::Stage { stage, log_entry } => (stage, log_entry),
                Slot::Phase { phase, on_completion } => (phase, u32::from(on_completion)),
                _ => (0, 0),
            });
            let ok = sl.iter().all(|(s, f)| bind(&mut w, *s, &file, f).is_ok());
            if ok && w == v {
                rebuilt += 1;
                exact += 1;
            } else if ok && unordered(&w) == unordered(&v) {
                // The same fragments, a different order of numbers that collided in the CK table: edit history.
                rebuilt += 1;
            } else {
                let e = samples.entry("bind не воспроизвёл VMAD".into()).or_default();
                if e.len() < 10 {
                    e.push(format!("{file} [{pl}]"));
                }
            }
            let Some((_, b)) = src.get(&file.to_lowercase()) else {
                add(&mut st, format!("{kind:?}: исходника нет"), 1);
                return;
            };
            add(&mut st, format!("{kind:?}: сверено с исходником"), 1);
            for p in check(fr, &Source::parse_bytes(b).unwrap()) {
                let k = format!("{kind:?}: {}", format!("{p:?}").split([' ', '(']).next().unwrap());
                add(&mut st, k.clone(), 1);
                let e = samples.entry(k).or_default();
                if e.len() < 3 {
                    e.push(format!("{file}: {p:?} [{pl}]"));
                }
            }
        });
    }
    eprintln!("bind воспроизвёл VMAD: {rebuilt} из {total}, из них в том же порядке {exact}");
    for (k, v) in &st {
        eprintln!("{k}: {v}");
    }
    for (k, v) in &samples {
        eprintln!("
{k}:");
        for s in v {
            eprintln!("  {s}");
        }
    }
    // 4 exceptions in the set: the fragment script is not in the script list (3), perk points out of order (1).
    assert!(total - rebuilt <= 4, "bind не воспроизвёл {}", total - rebuilt);
}

/// Fragments made in the CK 1.7.99 in a quest and an info of our plugin: the same steps here give the same bytes.
#[test]
fn made_in_the_ck() {
    let Some(dir) = openck_testdata::ck_sample("2026-12-31-fragments") else { return };
    let file = |n: &str| std::fs::read(dir.join(n)).unwrap();
    let mut s = Source::new(Kind::Info, "TIF__02000809");
    s.add_fragment(Kind::Info, &["; begin"], None);
    assert_eq!(s.to_bytes(), file("1-info-begin.psc"));
    s.add_fragment(Kind::Info, &["; end"], None);
    assert_eq!(s.to_bytes(), file("TIF__02000809.psc"));

    let mut s = Source::new(Kind::Quest, "QF_OpenCKQuest_02000800");
    s.add_fragment(Kind::Quest, &["; test"], None);
    // The CK had counted the button Compile as one more fragment.
    s.next_index = 2;
    assert_eq!(s.to_bytes(), file("1-stage0.psc"));
    s.next_index = 3;
    // The CK keeps one copy of a text whatever its case: `Place` became `place`.
    s.set_aliases(&["Boss", "place"].map(|a| AliasProperty { alias: a.into(), type_name: "ReferenceAlias".into() }));
    assert_eq!(s.to_bytes(), file("QF_OpenCKQuest_02000800.psc"));

    let mut made = 0;
    openck_esp::Plugin::open(dir.join("2-all.esp")).unwrap().visit(|_, r| {
        let Some(ck) = r.fields().unwrap().into_iter().find(|f| f.sig.0 == *b"VMAD") else { return };
        let sig = r.sig().0;
        let was = Vmad::decode(&ck.data, r.sig()).unwrap();
        if sig == *b"INFO" {
            let mut v = Vmad { version: 5, object_format: 2, ..Default::default() };
            bind(&mut v, Slot::InfoBegin, "TIF__02000809", "Fragment_0").unwrap();
            bind(&mut v, Slot::InfoEnd, "TIF__02000809", "Fragment_1").unwrap();
            assert_eq!(v, was);
        }
        made += 1;
    });
    assert_eq!(made, 2);
}
