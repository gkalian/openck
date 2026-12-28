//! Third-party mods (`OPENCK_MODS_DIR`, the MO2 mods folder) through all libraries. Masters and plugins are put into
//! the
//! build folder as hard links: the source files are only read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use openck_esp::{Plugin, RecordFlags};
use openck_history::History;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&p, out),
            Ok(t) if t.is_file() => out.push(p),
            _ => {}
        }
    }
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn files() -> Option<Vec<PathBuf>> {
    let Some(d) = std::env::var_os("OPENCK_MODS_DIR") else {
        eprintln!("SKIP: нет OPENCK_MODS_DIR");
        return None;
    };
    let mut v = Vec::new();
    walk(Path::new(&d), &mut v);
    v.sort();
    Some(v)
}

/// A temporary Data of hard links; removes itself (this does not touch the source files).
struct Data(PathBuf);

impl Data {
    fn new(game: &Path, plugins: &[&PathBuf]) -> Data {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mods-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let link = |p: &Path| {
            let to = dir.join(p.file_name().unwrap());
            if std::fs::hard_link(p, &to).is_err() {
                std::fs::copy(p, &to).unwrap();
            }
        };
        // Mod plugins first: the game's Data may have a different version.
        for p in plugins {
            if !dir.join(p.file_name().unwrap()).exists() {
                link(p);
            }
        }
        for e in std::fs::read_dir(game).unwrap().flatten() {
            let p = e.path();
            if matches!(&ext(&p)[..], "esm" | "esl" | "esp") && !dir.join(p.file_name().unwrap()).exists() {
                link(&p);
            }
        }
        Data(dir)
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn plugins() {
    let (Some(game), Some(all)) = (openck_testdata::data_dir(), files()) else { return };
    let list: Vec<&PathBuf> = all.iter().filter(|p| matches!(&ext(p)[..], "esp" | "esm" | "esl")).collect();
    let data = Data::new(&game, &list);
    let ccc = std::fs::read_to_string(game.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let (mut ok, mut skipped, mut raw, mut subs) = (0, 0, 0, 0);
    let mut problems: BTreeMap<String, usize> = BTreeMap::new();
    for path in &list {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let at = path.display();
        let bytes = std::fs::read(path).unwrap();
        let p = Plugin::parse(bytes.clone().into()).unwrap_or_else(|e| panic!("{at}: {e}"));
        assert!(p.to_bytes() == bytes, "{at}: запись без правок");
        let localized = p.flags().has(RecordFlags::LOCALIZED);
        // Model and VMAD: byte for byte.
        for r in p.records() {
            let f = r.fields().unwrap_or_else(|e| panic!("{at} {}: {e}", r.form_id()));
            if let Some(v) = openck_model::decode(r, localized).unwrap() {
                assert!(v.fields().unwrap() == f, "{at} {} {}", r.sig(), r.form_id());
                raw += v.raw_count();
                subs += f.len();
            }
            for x in f.iter().filter(|x| x.sig == openck_papyrus::vmad::VMAD) {
                let v = openck_papyrus::vmad::Vmad::decode(&x.data, r.sig()).unwrap_or_else(|e| panic!("{at} {}: {e}", r.form_id()));
                assert!(v.encode() == x.data, "{at} {}: VMAD", r.form_id());
            }
        }
        // JSON round trip.
        let mut j = Vec::new();
        openck_json::export(&p, &openck_json::ExportOptions::new(&name), &mut j).unwrap();
        let back = openck_json::import(&j[..]).unwrap_or_else(|e| panic!("{at}: {e}"));
        assert!(back.to_bytes() == bytes, "{at}: JSON");
        let mut q = p.clone();
        let ch = q.refresh_header(|_| true);
        assert!(!q.refresh_header(|_| true).any(), "{at}: пересчёт заголовка не устойчив");
        if ch.any() {
            *problems.entry(format!("заголовок {ch:?}")).or_default() += 1;
        }

        let order = match LoadOrder::build(&data.0, &list_names(&list), &parse_ccc(&ccc)) {
            Ok(o) => o.with_masters_of(&name),
            // A master of one of the mods is missing: take only this plugin.
            Err(_) => {
                let mut need = vec![name.clone()];
                let mut i = 0;
                while i < need.len() {
                    if let Ok(p) = Plugin::open(data.0.join(&need[i])) {
                        for m in p.masters() {
                            if !need.iter().any(|n| n.eq_ignore_ascii_case(&m)) {
                                need.push(m);
                            }
                        }
                    }
                    i += 1;
                }
                let need: Vec<(String, bool)> = need.into_iter().rev().map(|n| (n, true)).collect();
                LoadOrder::build(&data.0, &need, &parse_ccc(&ccc)).and_then(|o| o.with_masters_of(&name))
            }
        };
        let order = match order {
            Ok(o) => o,
            Err(e) => {
                eprintln!("{name}: пропущен — {e}");
                skipped += 1;
                continue;
            }
        };
        let set = PluginSet::load(&data.0, &order).unwrap();
        let me = set.position(&name).unwrap();
        let rep = openck_ops::check::check(&set, me, &openck_ops::check::Options::default());
        for (s, what, n) in rep.summary() {
            *problems.entry(format!("{s:?} {what}")).or_default() += n;
        }
        // Cleaning: after it there is nothing left to clean.
        let c = openck_ops::clean::analyze(&set, me);
        let (cleaned, done) = openck_ops::clean::clean(&set, &c).unwrap_or_else(|e| panic!("{at}: {e}"));
        let mut list2: Vec<_> = Vec::new();
        for e in &order.entries {
            let pl = if e.name == name { cleaned.clone() } else { Plugin::open(data.0.join(&e.name)).unwrap() };
            list2.push((e.clone(), pl));
        }
        let set2 = PluginSet::from_plugins(list2).unwrap();
        let again = openck_ops::clean::analyze(&set2, me);
        assert!(again.itm.is_empty() && again.udr.is_empty(), "{at}: после чистки осталось {} и {}", again.itm.len(), again.udr.len());
        drop(set2);
        // ESL.
        let e = openck_ops::esl::check(&set, me);
        let esl = openck_ops::esl::convert(&p);
        // Translation there and undo.
        let mut units = openck_translate::extract(&p, None, encoding_rs::WINDOWS_1252).unwrap();
        let mut tr = 0;
        if !localized {
            for u in &mut units {
                u.dest = format!("Ж{}", u.source);
            }
            let (mut q, mut h) = (p.clone(), History::new());
            let r = openck_translate::apply(&mut q, &mut h, &units, encoding_rs::WINDOWS_1252, encoding_rs::UTF_8).unwrap();
            assert_eq!((r.changed, r.stale.len(), r.missing.len()), (units.len(), 0, 0), "{at}");
            h.undo(&mut q);
            assert!(q.to_bytes() == bytes, "{at}: откат перевода");
            tr = r.changed;
        }
        let d = openck_dialogue::quest::Dialogue::build(&set).unwrap();
        let quest = openck_dialogue::quest::check(&set, &d, Some(me)).unwrap();
        let _ = openck_dialogue::seq::quests(&p).unwrap();
        eprintln!(
            "{name}: записей {}, {:?}, ITM {}, UDR {}, своих {} ({}), строк {tr}, квесты {}",
            p.records().len(),
            rep.summary().iter().map(|x| (x.1, x.2)).collect::<Vec<_>>(),
            done.removed_itm,
            done.fixed_udr,
            e.own,
            match esl {
                Ok(c) => format!("ESL, перенумеровано {}", c.renumbered.len()),
                Err(e) => format!("не ESL: {e}"),
            },
            quest.len()
        );
        for i in quest.iter().take(3) {
            eprintln!("    {} {:?}", i.form, i.problem);
        }
        ok += 1;
    }
    eprintln!("плагинов {}, проверено {ok}, без мастеров {skipped}; подзаписей {subs}, байтами {raw}", list.len());
    for (k, n) in problems {
        eprintln!("  {n:6} {k}");
    }
    assert!(ok > 0);
}

fn list_names(list: &[&PathBuf]) -> Vec<(String, bool)> {
    list.iter().map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true)).collect()
}

/// Mod resources: loose files and archives.
#[test]
fn resources() {
    let Some(all) = files() else { return };
    let mut st: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    let mut bad: Vec<String> = Vec::new();
    let mut one = |path: &str, b: &[u8]| {
        let e = path.rsplit('.').next().unwrap_or("").to_lowercase();
        let r: Option<Result<bool, String>> = match &e[..] {
            "nif" | "btr" | "bto" => Some(openck_mesh::nif::Nif::parse(b).map_err(|e| e.to_string()).and_then(|n| {
                let same = n.to_bytes() == b;
                if n.header.bs_version == openck_mesh::nif::BS_VERSION_SSE {
                    openck_mesh::nif::scene(&n).map_err(|e| format!("сцена: {e}"))?;
                }
                let _ = openck_calc::modt::Modt::of_nif(&n);
                Ok(same)
            })),
            "dds" => Some(openck_mesh::dds::Dds::parse(b).map_err(|e| e.to_string()).and_then(|d| {
                d.decode(b, 0, d.mip_count - 1).map_err(|e| e.to_string())?;
                Ok(d.expected_len() == b.len())
            })),
            "pex" => Some(openck_papyrus::pex::Pex::decode(b).map(|p| p.encode() == b).map_err(|e| e.to_string())),
            "fuz" => Some(openck_dialogue::voice::Fuz::decode(b).map(|f| f.encode() == b).map_err(|e| format!("{e:?}"))),
            "seq" => Some(openck_dialogue::seq::decode(b).map(|s| openck_dialogue::seq::encode(&s) == b).map_err(|e| e.to_string())),
            "strings" | "dlstrings" | "ilstrings" => Some(
                openck_data::stringtable::StringTable::parse(openck_data::stringtable::Kind::from_extension(&e).unwrap(), b)
                    .map(|t| t.to_bytes() == b)
                    .map_err(|e| e.to_string()),
            ),
            _ => None,
        };
        let Some(r) = r else { return };
        let s = st.entry(e).or_default();
        s[0] += 1;
        match r {
            Ok(same) => s[1] += same as usize,
            Err(m) => {
                s[2] += 1;
                bad.push(format!("{path}: {m}"));
            }
        }
    };
    let mut archives = 0;
    for p in &all {
        if ext(p) == "bsa" {
            let a = match openck_data::bsa::Archive::open(p) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("{}: {e}", p.display());
                    continue;
                }
            };
            archives += 1;
            for i in 0..a.files.len() {
                let name = String::from_utf8_lossy(&a.path_of(i)).into_owned();
                let b = a.read(i).unwrap_or_else(|e| panic!("{} {name}: {e}", p.display()));
                one(&format!("{}:{name}", p.file_name().unwrap().to_string_lossy()), &b);
            }
        } else if std::fs::metadata(p).is_ok_and(|m| m.len() < 64 << 20)
            && matches!(&ext(p)[..], "nif" | "dds" | "pex" | "fuz" | "seq" | "strings" | "dlstrings" | "ilstrings" | "btr" | "bto")
        {
            one(&p.display().to_string(), &std::fs::read(p).unwrap());
        }
    }
    eprintln!("архивов {archives}");
    for (e, [n, same, err]) in &st {
        eprintln!("  {e}: {n}, без изменений {same}, ошибок {err}");
    }
    bad.iter().take(25).for_each(|b| eprintln!("  {b}"));
    // Mods do have broken files, but only a few.
    let n: usize = st.values().map(|s| s[0]).sum();
    assert!(bad.len() * 100 < n, "{} из {n}", bad.len());
}
