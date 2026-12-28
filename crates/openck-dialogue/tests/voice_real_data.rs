//! Voice of the test set: all FUZ byte for byte, the naming rule over all files, the file report.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use openck_data::DataFs;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_dialogue::voice::*;

type Stats = BTreeMap<String, usize>;

fn add(m: &mut Stats, k: impl Into<String>, n: usize) {
    *m.entry(k.into()).or_default() += n;
}

fn setup() -> Option<(PluginSet, DataFs)> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    Some((set, fs))
}

#[test]
fn all_fuz() {
    let Some((_, fs)) = setup() else { return };
    let t = std::time::Instant::now();
    let paths: Vec<String> = fs
        .paths_under(VOICE_DIR)
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .filter(|p| p.ends_with(".fuz") || p.ends_with(".xwm") || p.ends_with(".wav"))
        .collect();
    let mut st = Stats::new();
    let mut bad = Vec::new();
    let mut seconds = 0.0;
    let mut bytes = 0usize;
    for p in &paths {
        let b = fs.read(p).unwrap().unwrap();
        bytes += b.len();
        let audio = if p.ends_with(".fuz") {
            let f = match Fuz::decode(&b) {
                Ok(f) => f,
                Err(e) => {
                    bad.push(format!("{p}: {e}"));
                    continue;
                }
            };
            if f.encode() != b {
                bad.push(format!("{p}: байты"));
            }
            add(&mut st, format!("FUZ версия {}", f.version), 1);
            if f.lip.is_empty() {
                add(&mut st, "FUZ без lip", 1);
            } else {
                let v = u32::from_le_bytes(f.lip[..4].try_into().unwrap());
                add(&mut st, format!("LIP первое u32 = {v}"), 1);
            }
            f.audio
        } else {
            add(&mut st, format!("россыпью .{}", &p[p.len() - 3..]), 1);
            b
        };
        match Audio::parse(&audio) {
            Ok(a) => {
                add(
                    &mut st,
                    format!(
                        "звук {:?} формат 0x{:X} {} кан. {} Гц {} бит",
                        a.kind, a.format, a.channels, a.sample_rate, a.bits
                    ),
                    1,
                );
                if a.kind == RiffKind::Xwma && a.decoded_len.is_none() {
                    add(&mut st, "xWMA без dpds", 1);
                }
                seconds += a.seconds();
            }
            Err(e) => bad.push(format!("{p}: звук: {e}")),
        }
    }
    eprintln!(
        "файлов {} ({} МБ) за {:?}; звука {:.1} ч",
        paths.len(),
        bytes >> 20,
        t.elapsed(),
        seconds / 3600.0
    );
    for (k, v) in &st {
        eprintln!("  {v:>7}  {k}");
    }
    for b in bad.iter().take(20) {
        eprintln!("ОШИБКА {b}");
    }
    assert!(bad.is_empty(), "ошибок: {}", bad.len());
    assert!(paths.len() > 50_000);
}

#[test]
fn names_and_report() {
    let Some((set, fs)) = setup() else { return };
    let t = std::time::Instant::now();
    let sp = Speakers::build(&set);
    let built = t.elapsed();
    let r = Report::build(&set, &fs, &sp, None);
    eprintln!(
        "говорящих {} (из них говорящих активаторов {}), типов голоса {}; Speakers {:?}, Report {:?}",
        sp.candidates.len(),
        sp.candidates.iter().filter(|c| c.race.is_none()).count(),
        sp.voice_types.len(),
        built,
        t.elapsed() - built
    );
    let pn: Vec<String> = set
        .plugins
        .iter()
        .map(|l| l.entry.name.to_ascii_lowercase())
        .collect();
    let by_id: HashMap<(&str, u32), &Line> = r
        .lines
        .iter()
        .map(|l| ((pn[l.owner].as_str(), l.name_id), l))
        .collect();

    // The naming rule: the start of the file name against its INFO's quest and topic.
    let mut st = Stats::new();
    let mut odd = Vec::new();
    let mut actual: HashMap<(String, String), BTreeSet<String>> = HashMap::new();
    for p in fs.paths_under(VOICE_DIR) {
        let s = String::from_utf8_lossy(p);
        let Some(v) = path::parse(&s) else {
            add(&mut st, "путь не реплики", 1);
            continue;
        };
        if v.ext == "lip" {
            continue;
        }
        actual
            .entry((v.plugin.clone(), v.stem.clone()))
            .or_default()
            .insert(v.voice_type.clone());
        let (Some(prefix), Some(id)) = (&v.prefix, v.info) else {
            add(&mut st, "имя не по шаблону", 1);
            if odd.len() < 10 {
                odd.push(s.to_string());
            }
            continue;
        };
        match by_id.get(&(v.plugin.as_str(), id)) {
            None => add(&mut st, "INFO нет в плагине папки", 1),
            Some(l) if l.prefix == *prefix => add(&mut st, "имя по правилу", 1),
            Some(l) => {
                add(&mut st, "имя не по правилу", 1);
                if odd.len() < 20 {
                    odd.push(format!("{s}: ждали {}", l.prefix));
                }
            }
        }
    }
    for (k, v) in &st {
        eprintln!("  {v:>7}  {k}");
    }
    for o in &odd {
        eprintln!("    {o}");
    }
    let ok = st["имя по правилу"];
    let not = st.get("имя не по правилу").copied().unwrap_or(0);
    assert!(ok > 80_000 && not * 500 < ok, "по правилу {ok}, нет {not}");

    // The report against what is in the archives.
    let vt = |g: &openck_plugins::GlobalId| {
        sp.voice_types
            .get(g)
            .map(|v| v.edid.to_ascii_lowercase())
            .unwrap_or_default()
    };
    let mut cmp = Stats::new();
    for l in &r.lines {
        add(
            &mut cmp,
            format!("реплик: ограничено {}", l.restricted),
            l.responses.len().min(1),
        );
        for &resp in &l.responses {
            let stem = format!("{}_{:08x}_{resp}", l.prefix, l.name_id);
            let Some(a) = actual.get(&(pn[l.owner].clone(), stem)) else {
                continue;
            };
            if !l.restricted {
                add(&mut cmp, "ответов с файлами: говорящий любой", 1);
                continue;
            }
            let p: BTreeSet<String> = l.voices.iter().map(vt).collect();
            let k = if p == *a {
                "точно"
            } else if p.is_superset(a) {
                "предсказано больше"
            } else if p.is_subset(a) {
                "предсказано меньше"
            } else {
                "вперемешку"
            };
            add(&mut cmp, format!("ответов с файлами: {k}"), 1);
            add(&mut cmp, "Σ тип голоса совпал", p.intersection(a).count());
            add(&mut cmp, "Σ предсказан, файла нет", p.difference(a).count());
            add(
                &mut cmp,
                "Σ файл есть, не предсказан",
                a.difference(&p).count(),
            );
        }
    }
    let mut by_plugin = Stats::new();
    for m in &r.missing {
        add(
            &mut by_plugin,
            format!("нет файла: {}", pn[r.lines[m.line].owner]),
            1,
        );
    }
    for e in &r.extra {
        if let Some(v) = path::parse(e) {
            add(&mut by_plugin, format!("лишний файл: {}", v.plugin), 1);
        }
    }
    for (k, v) in cmp.iter().chain(&by_plugin) {
        eprintln!("  {v:>7}  {k}");
    }
    for m in r
        .missing
        .iter()
        .filter(|m| r.lines[m.line].owner == pn.len() - 2)
        .take(10)
    {
        eprintln!("    нет {}", m.path);
    }
    eprintln!("  .xwm/.wav без .lip: {}", r.no_lip.len());

    let hit = cmp["Σ тип голоса совпал"];
    let over = cmp["Σ предсказан, файла нет"];
    let under = cmp["Σ файл есть, не предсказан"];
    // Precision and recall of voice types on vanilla and the set's mods (docs/formats/audio-lip.md).
    assert!(over * 30 < hit, "предсказано лишнего {over} при {hit}");
    assert!(under * 10 < hit, "не предсказано {under} при {hit}");
}
