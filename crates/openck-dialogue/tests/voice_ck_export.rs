//! Voice types and file names against the CK export (`CreationKit.exe -ExportDialogue:Dwarfsphere.esp`). The sample is
//! `2026-11-30-cli/dialogueExport_<plugin>.txt` in the `OPENCK_CK_SAMPLES` folder; without it the test is skipped.

use std::collections::{BTreeMap, BTreeSet};

use openck_data::DataFs;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_dialogue::voice::*;

#[test]
fn dwarfsphere() {
    compare("Dwarfsphere.esp", 1400);
}

/// An independent check: the rules were not tuned on these files.
#[test]
fn legacyorsinium() {
    compare("legacyorsinium.esm", 1);
}

fn compare(name: &str, min: usize) {
    let Some(data) = openck_testdata::data_dir() else { return };
    let Some(dir) = openck_testdata::ck_sample("2026-11-30-cli") else { return };
    let Ok(text) = std::fs::read(dir.join(format!("dialogueExport_{name}.txt"))) else {
        eprintln!("SKIP: нет образца");
        return;
    };
    if openck_testdata::data_file(name).is_none() {
        return;
    }
    let text = String::from_utf8_lossy(&text);
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let all = LoadOrder::build(&data, &[(name.into(), true)], &parse_ccc(&ccc)).unwrap();
    let order = all.with_masters_of(name).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let sp = Speakers::build(&set);
    let me = set.position(name).unwrap();
    let r = Report::build(&set, &fs, &sp, Some(&[me]));

    // Response → (voice types, file names) per the CK.
    let mut ck: BTreeMap<u32, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
    for l in text.lines().skip(1) {
        let c: Vec<&str> = l.split('\t').collect();
        let Some(id) = c.get(12).and_then(|s| s.strip_prefix("FormID ")) else { continue };
        let e = ck.entry(u32::from_str_radix(id, 16).unwrap()).or_default();
        e.0.insert(c[5].to_lowercase());
        e.1.insert(c[14].to_lowercase());
    }
    // CK FormIDs follow its load order: the plugin's masters consecutively (light together with regular), then the
    // plugin
    // itself; ours follow the game's slots.
    let ck: BTreeMap<u32, _> = ck
        .into_iter()
        .map(|(k, v)| (set.to_global(me, openck_esp::FormId(k)).0, v))
        .collect();
    let (mut both, mut same, mut tp, mut fp, mut fne) = (0, 0, 0, 0, 0);
    let (mut names, mut names_ok) = (0, 0);
    let mut seen = BTreeSet::new();
    let (mut extra_by, mut lost_by): (BTreeMap<String, usize>, BTreeMap<String, usize>) = Default::default();
    let mut ex = Vec::new();
    let mut lines: Vec<(u32, String, String, u32, BTreeSet<openck_plugins::GlobalId>)> = r
        .lines
        .iter()
        .map(|l| (l.info.0, l.quest.clone(), l.topic.clone(), l.name_id, l.voices.clone()))
        .collect();
    // Overrides of masters' responses: they are not in the mod's report, so speakers are computed directly.
    let mut foreign = 0;
    set.plugins[me].plugin.visit(|groups, rec| {
        let g = set.to_global(me, rec.form_id());
        if rec.sig().0 != *b"INFO" || rec.form_id().master_index() as usize == set.plugins[me].masters.len() {
            return;
        }
        let t = set.to_global(me, groups.last().unwrap().label_form_id());
        let (tp, tr) = set.winner(t).unwrap();
        let get = |r: &openck_esp::Record, s: &[u8; 4]| {
            r.fields().unwrap().into_iter().find(|f| f.sig.0 == *s).map(|f| f.data)
        };
        let id = |d: &[u8]| u32::from_le_bytes(d[..4].try_into().unwrap());
        let q = get(tr, b"QNAM").map(|d| set.to_global(tp, openck_esp::FormId(id(&d))));
        let text = |d: Option<_>| d.map(|d: bytes::Bytes| String::from_utf8_lossy(&d).trim_end_matches('\0').to_string()).unwrap_or_default();
        let v = sp.info(me, &rec.fields().unwrap(), q, t);
        foreign += 1;
        let quest = text(q.and_then(|q| set.winner(q)).and_then(|(_, r)| get(r, b"EDID")));
        lines.push((g.0, quest, text(get(tr, b"EDID")), rec.form_id().object_id(), v.voices));
    });
    for (info, quest, topic, name_id, voices) in &lines {
        let Some((v, f)) = ck.get(info) else { continue };
        seen.insert(*info);
        both += 1;
        let ours: BTreeSet<String> = voices
            .iter()
            .filter_map(|g| sp.voice_types.get(g))
            .map(|t| t.edid.to_lowercase())
            .collect();
        tp += ours.intersection(v).count();
        fp += ours.difference(v).count();
        fne += v.difference(&ours).count();
        same += (ours == *v) as usize;
        ours.difference(v).for_each(|x| *extra_by.entry(x.clone()).or_default() += 1);
        v.difference(&ours).for_each(|x| *lost_by.entry(x.clone()).or_default() += 1);
        if ours != *v && ex.len() < 12 {
            let a: Vec<_> = ours.difference(v).take(4).collect();
            let b: Vec<_> = v.difference(&ours).take(4).collect();
            ex.push(format!("{info:08X} {quest} {topic}: лишние {} {a:?}, нет {} {b:?}, у CK {}", ours.difference(v).count(), v.difference(&ours).count(), v.len()));
        }
        for n in f {
            names += 1;
            let num = n.rsplit('_').next().and_then(|x| x.parse().ok()).unwrap_or(0);
            names_ok += (file_stem(quest, topic, *name_id, num).to_lowercase() == *n) as usize;
        }
    }
    eprintln!("override реплик мастеров в плагине: {foreign}");
    eprintln!("== {name}: реплик у CK {}, у нас строк {}, общих {both}, множества равны {same}", ck.len(), r.lines.len());
    eprintln!("точность {:.2} %, полнота {:.2} % (совпало {tp}, лишних {fp}, нет {fne})", 100.0 * tp as f64 / (tp + fp) as f64, 100.0 * tp as f64 / (tp + fne) as f64);
    eprintln!("имена файлов {names_ok} из {names}");
    let alone: Vec<String> = ck.keys().filter(|k| !seen.contains(k)).map(|k| format!("{k:08X}")).collect();
    eprintln!("только у CK {}: {:?}", alone.len(), &alone[..alone.len().min(6)]);
    let top = |m: &BTreeMap<String, usize>| {
        let mut v: Vec<_> = m.iter().map(|(k, n)| (*n, k.clone())).collect();
        v.sort_by(|a, b| b.cmp(a));
        v.truncate(10);
        v
    };
    eprintln!("лишние {:?}\nнет {:?}", top(&extra_by), top(&lost_by));
    ex.iter().for_each(|e| eprintln!("   {e}"));
    assert!(both >= min && names_ok * 100 >= names * 99);
    // Shares both by whole responses and by "response, voice" pairs.
    assert!(same * 1000 >= both * 995, "{same} из {both}");
    assert!(tp * 100 >= (tp + fp) * 98 && tp * 100 >= (tp + fne) * 98);
}
