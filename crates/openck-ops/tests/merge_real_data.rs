//! Merging Dwarfsphere.esp and legacyorsinium.esm: every form is the same in substance, references are intact,
//! save checks, the file move plan. Only a sample of files is written to disk, into a temporary
//! folder.

use std::collections::{BTreeMap, HashMap};

use openck_data::DataFs;
use openck_esp::{FormId, Plugin};
use openck_ops::merge::*;
use openck_plugins::{GlobalId, LoadEntry, LoadOrder, PluginSet, Slot, parse_ccc};

fn add(m: &mut BTreeMap<String, usize>, k: impl Into<String>, n: usize) {
    *m.entry(k.into()).or_default() += n;
}

#[test]
fn merge_two_mods() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let (Some(a), Some(b)) = (set.position("Dwarfsphere.esp"), set.position("legacyorsinium.esm")) else {
        eprintln!("SKIP: нет двух модов для слияния");
        return;
    };

    let t = std::time::Instant::now();
    let opts = Options {
        name: "OpenCKMerge.esp".into(),
        esm: false,
        description: None,
    };
    let m = merge(&set, &[a, b], &opts).unwrap();
    let took = t.elapsed();
    let bytes = m.plugin.to_bytes();
    let back = Plugin::parse(bytes.clone().into()).unwrap();
    assert_eq!(
        back.to_bytes(),
        bytes,
        "результат читается обратно байт в байт"
    );
    eprintln!(
        "слияние {:?}: {} МБ, участники {:?}, мастера {:?}",
        took,
        bytes.len() >> 20,
        m.members
            .iter()
            .map(|&p| &set.plugins[p].entry.name)
            .collect::<Vec<_>>(),
        m.masters
            .iter()
            .map(|&p| &set.plugins[p].entry.name)
            .collect::<Vec<_>>()
    );
    let mut st = BTreeMap::new();
    for r in &m.renumbered {
        add(
            &mut st,
            format!("перенумеровано у {}", set.plugins[r.member].entry.name),
            1,
        );
        if r.sig == openck_esp::Sig(*b"NPC_") || r.sig == openck_esp::Sig(*b"INFO") {
            add(&mut st, format!("перенумеровано {}", r.sig), 1);
        }
    }
    for (k, v) in conflict_summary(&m) {
        add(&mut st, format!("конфликт: {k}"), v);
    }
    for c in m.conflicts.iter().filter(|c| c.master_form && !c.identical) {
        add(&mut st, format!("конфликт формы мастера {}", c.sig), 1);
    }
    eprintln!("зависимые плагины: {:?}", m.dependents);

    // A new set: the members are replaced with the result.
    let mpos = set.plugins.len() - 2; // the place after all of the result's masters
    let mut list: Vec<(LoadEntry, Plugin)> = Vec::new();
    for (p, l) in set.plugins.iter().enumerate() {
        if m.members.contains(&p) {
            continue;
        }
        list.push((l.entry.clone(), l.plugin.clone()));
    }
    let used: Vec<Slot> = list.iter().map(|(e, _)| e.slot).collect();
    let slot = (0..=0xFDu8)
        .map(Slot::Full)
        .find(|s| !used.contains(s))
        .unwrap();
    let entry = LoadEntry {
        name: m.name.clone(),
        master: false,
        light: false,
        slot,
        masters: m
            .masters
            .iter()
            .map(|&p| set.plugins[p].entry.name.clone())
            .collect(),
    };
    let at = list.len().min(mpos);
    list.insert(at, (entry, back));
    let new = PluginSet::from_plugins(list).unwrap();
    let np = new.position(&m.name).unwrap();

    // Every member form: the record of the latest version, translated into the result's numbers, matches the
    // result's record by schema.
    let mut forms: HashMap<GlobalId, usize> = HashMap::new();
    for &p in &m.members {
        for id in set.plugins[p].index.by_id.keys() {
            forms.insert(set.to_global(p, *id), p);
        }
    }
    let mut bad = Vec::new();
    for (&g, &w) in &forms {
        let old_local = set.to_local(w, g).unwrap();
        let new_local = m.map_local(w, old_local.0);
        let ng = new.to_global(np, FormId(new_local));
        let Some(nr) = new.record(np, ng) else {
            bad.push(format!("{g}: нет в результате ({new_local:08X})"));
            continue;
        };
        let or = set.record(w, g).unwrap();
        if or.sig() != nr.sig() || or.header.flags != nr.header.flags {
            bad.push(format!("{g}: тип или флаги"));
            continue;
        }
        if or.sig() == openck_esp::Sig(*b"NAVI") {
            // NAVI is merged: the result's navmeshes are all the members' navmeshes.
            let keys = |r: &openck_esp::Record| -> Vec<u32> {
                r.fields()
                    .unwrap()
                    .iter()
                    .filter(|f| f.sig == openck_esp::Sig(*b"NVMI"))
                    .map(|f| u32::from_le_bytes(f.data[..4].try_into().unwrap()))
                    .collect()
            };
            let mut want = std::collections::BTreeSet::new();
            for &p in &m.members {
                if let Some(r) = set.record(p, g) {
                    let n = keys(r).len();
                    add(
                        &mut st,
                        format!("NAVI: NVMI у {}", set.plugins[p].entry.name),
                        n,
                    );
                    want.extend(keys(r).into_iter().map(|k| m.map_local(p, k)));
                }
            }
            let got = keys(nr);
            add(&mut st, "NAVI: NVMI в результате", got.len());
            let got_set: std::collections::BTreeSet<u32> = got.iter().copied().collect();
            if got_set != want || got_set.len() != got.len() {
                bad.push(format!("{g}: NAVI — навмеши не те"));
            }
            continue;
        }
        let ov = openck_model::decode(or, false).unwrap();
        let nv = openck_model::decode(nr, false).unwrap();
        match (ov, nv) {
            (Some(mut ov), Some(nv)) => {
                ov.map_form_ids(|id| m.map_local(w, id));
                if ov.items != nv.items {
                    bad.push(format!("{g} {}: подзаписи", or.sig()));
                }
            }
            (None, None) => {
                if or.decompressed().unwrap() != nr.decompressed().unwrap() {
                    bad.push(format!("{g}: байты"));
                }
            }
            _ => bad.push(format!("{g}: разбор")),
        }
    }
    let total = new.plugins[np].index.by_id.len();
    add(&mut st, "форм у участников (без повторов)", forms.len());
    add(&mut st, "записей в результате", total);

    // Broken references: the result has no more than the members had.
    let old_refs = openck_ops::refs::RefIndex::build(&set, openck_ops::refs::Scope::AllVersions);
    let new_refs = openck_ops::refs::RefIndex::build(&new, openck_ops::refs::Scope::AllVersions);
    let old_broken = old_refs
        .broken
        .iter()
        .filter(|x| m.members.contains(&(x.from.plugin as usize)))
        .count();
    let new_broken = new_refs
        .broken
        .iter()
        .filter(|x| x.from.plugin as usize == np)
        .count();
    add(&mut st, "битых ссылок у участников", old_broken);
    add(&mut st, "битых ссылок у результата", new_broken);

    // Save checks.
    let rep = openck_ops::check::check(&new, np, &openck_ops::check::Options::default());
    for (sev, kind, n) in rep.summary() {
        add(&mut st, format!("проверка {sev:?} {kind}"), n);
    }
    for (&p, name) in m.members.iter().zip(["участник 1", "участник 2"]) {
        let r = openck_ops::check::check(&set, p, &openck_ops::check::Options::default());
        for (sev, kind, n) in r.summary() {
            add(&mut st, format!("{name}: проверка {sev:?} {kind}"), n);
        }
    }

    // Files.
    let t = std::time::Instant::now();
    let plan = assets::plan(&set, &fs, &m);
    for mv in plan.moves.values() {
        add(&mut st, format!("файлы: {:?}", mv.kind), 1);
        if mv.renamed {
            add(&mut st, format!("файлы: {:?} с новым FormID", mv.kind), 1);
        }
    }
    add(
        &mut st,
        "файлы: без формы (имя прежнее)",
        plan.orphans.len(),
    );
    let mut notes = BTreeMap::new();
    for n in &plan.notes {
        add(&mut notes, n.text.clone(), 1);
    }
    eprintln!("план файлов {:?}", t.elapsed());
    for (k, v) in &st {
        eprintln!("  {v:>7}  {k}");
    }
    eprintln!("проверить руками:");
    for (k, v) in &notes {
        eprintln!("  {v:>7}  {k}");
    }
    for n in plan.notes.iter().take(8) {
        eprintln!("          {}: {}", n.path, n.text);
    }

    // A sample of files on disk: renamed voice files read as FUZ.
    let out = std::env::temp_dir().join(format!("openck-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let mut sample = assets::Plan::default();
    for mv in plan
        .moves
        .values()
        .filter(|m| m.renamed && m.kind == assets::Kind::Voice)
        .take(5)
    {
        sample.moves.insert(mv.to.clone(), mv.clone());
    }
    let (n, _) = assets::write(&fs, &sample, &out).unwrap();
    for mv in sample.moves.values() {
        let p = out.join(mv.to.replace('\\', "/"));
        let f = openck_dialogue::voice::Fuz::decode(&std::fs::read(&p).unwrap()).unwrap();
        assert!(!f.audio.is_empty());
    }
    eprintln!("записано для проверки {n} файлов в {}", out.display());
    let _ = std::fs::remove_dir_all(&out);

    for b in bad.iter().take(20) {
        eprintln!("ОШИБКА {b}");
    }
    assert!(bad.is_empty(), "расхождений: {}", bad.len());
    assert_eq!(total, forms.len());
    assert!(new_broken <= old_broken);
    assert_eq!(rep.count(openck_ops::check::Severity::Error), 0);
    eprintln!("предупреждения: {:?}", m.warnings);
}

/// Texts of a record's lstring fields in order: a localized one from the `look` tables, otherwise as is.
fn texts(
    r: &openck_esp::Record,
    look: &dyn Fn([u8; 4], [u8; 4], u32) -> Option<Vec<u8>>,
    loc: bool,
) -> Vec<Vec<u8>> {
    let fields = r.fields().unwrap();
    openck_ops::merge::strings::lstring_positions(r.sig(), &fields)
        .into_iter()
        .map(|i| &fields[i])
        .map(|f| {
            if loc && f.data.len() == 4 {
                let id = u32::from_le_bytes(f.data[..4].try_into().unwrap());
                look(r.sig().0, f.sig.0, id)
                    .unwrap_or_else(|| b"<\xd0\xbd\xd0\xb5\xd1\x82>".to_vec())
            } else {
                f.data.strip_suffix(b"\0").unwrap_or(&f.data).to_vec()
            }
        })
        .collect()
}

/// A localized CC master + a non-localized mod: the texts of each result record are the same as those of the
/// winning member version; and the same when embedding the text (`Mode::Delocalize`).
#[test]
fn merge_localized_members() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, settings) = DataFs::for_game(root, &order).unwrap();
    let lang = settings.language.to_lowercase();
    let pick = [
        "ccBGSSSE001-Fish.esm",
        "ccBGSSSE025-AdvDSGS.esm",
        "Dwarfsphere.esp",
    ];
    let members: Vec<usize> = pick.iter().filter_map(|n| set.position(n)).collect();
    if members.len() < pick.len() {
        return;
    }
    let loc_of = |p: usize| {
        set.plugins[p]
            .plugin
            .flags()
            .has(openck_esp::RecordFlags::LOCALIZED)
    };
    eprintln!(
        "локализованы: {:?}",
        members
            .iter()
            .map(|&p| (&set.plugins[p].entry.name, loc_of(p)))
            .collect::<Vec<_>>()
    );
    let tables_for = |l: &str| -> HashMap<usize, openck_data::PluginStrings> {
        members
            .iter()
            .filter(|&&p| loc_of(p))
            .map(|&p| {
                (
                    p,
                    openck_data::PluginStrings::load(&fs, &set.plugins[p].entry.name, l).unwrap(),
                )
            })
            .collect()
    };
    let opts = Options {
        name: "OpenCKMergeLoc.esp".into(),
        esm: false,
        description: None,
    };
    for mode in [Mode::Auto, Mode::Delocalize(lang.clone())] {
        let t = std::time::Instant::now();
        let m = merge_localized(&set, &fs, &members, &opts, &mode).unwrap();
        let loc = m.plugin.flags().has(openck_esp::RecordFlags::LOCALIZED);
        assert_eq!(loc, mode == Mode::Auto);
        // The winning version of each form of the result: (member, record).
        let mut want: HashMap<u32, (usize, &openck_esp::Record)> = HashMap::new();
        for &p in &m.members {
            set.plugins[p].plugin.visit(|_, r| {
                want.insert(m.map_local(p, r.form_id().0), (p, r));
            });
        }
        let (mut checked, mut fields, mut bad) = (0usize, 0usize, Vec::new());
        let strings = m.strings.as_ref();
        let check_langs: Vec<String> = match strings {
            Some(s) => s.tables.keys().cloned().collect(),
            None => vec![lang.clone()],
        };
        for lang in &check_langs {
            let tables = tables_for(lang);
            m.plugin.visit(|_, r| {
                let Some(&(p, orig)) = want.get(&r.form_id().0) else {
                    return;
                };
                let a = texts(
                    orig,
                    &|rec, sub, id| tables.get(&p)?.lookup(rec, sub, id).map(<[u8]>::to_vec),
                    loc_of(p),
                );
                let b = texts(
                    r,
                    &|rec, sub, id| strings?.lookup(lang, rec, sub, id).map(<[u8]>::to_vec),
                    loc,
                );
                if a.is_empty() {
                    return;
                }
                checked += 1;
                fields += a.len();
                if a != b && bad.len() < 10 {
                    bad.push(format!("{lang}: {} {:08X}", r.sig(), r.form_id().0));
                }
            });
        }
        let sizes: Vec<(String, usize)> = strings
            .map(|s| {
                s.tables
                    .iter()
                    .map(|(l, t)| (l.clone(), t.iter().map(|x| x.len()).sum()))
                    .collect()
            })
            .unwrap_or_default();
        eprintln!(
            "{mode:?}: {:?}, записей с текстом {checked}, полей {fields}, строк по языкам {sizes:?}, предупреждения {:?}",
            t.elapsed(),
            m.warnings
        );
        assert!(bad.is_empty(), "тексты не совпали: {bad:?}");
        assert!(checked > 1000);
        if let Some(s) = strings {
            let out = std::env::temp_dir().join(format!("openck-merge-loc-{}", std::process::id()));
            let paths = s.write(&out, &opts.name).unwrap();
            assert_eq!(paths.len(), 3 * s.tables.len());
            // The written tables read back.
            for p in &paths {
                let k =
                    openck_data::stringtable::Kind::from_extension(&p.extension().unwrap().to_string_lossy())
                        .unwrap();
                openck_data::stringtable::StringTable::parse(k, &std::fs::read(p).unwrap()).unwrap();
            }
            std::fs::remove_dir_all(&out).unwrap();
        }
    }
}
