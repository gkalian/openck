//! Building FUZ with the game's tools: Dwarfsphere response sound → WAV → (LipGenerator + xWMAEncode) → FUZ.
//! Everything is in a temporary folder; Data is not touched.

use openck_data::DataFs;
use openck_esp::FormId;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_dialogue::voice::*;

#[test]
fn build_fuz_with_game_tools() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let tools = match VoiceTools::for_game(root) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("SKIP: {e}");
            return;
        }
    };
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let Some(p) = set.position("Dwarfsphere.esp") else { return };
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let fuzes: Vec<String> = fs
        .paths_under("sound\\voice\\dwarfsphere.esp\\")
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .filter(|s| s.ends_with(".fuz"))
        .take(6)
        .collect();
    assert!(!fuzes.is_empty());

    // A mod in a temporary folder: WAVs from the sound of the original FUZ.
    let tmp = std::env::temp_dir().join(format!("openck-voice-tools-{}", std::process::id()));
    let mut originals = Vec::new();
    for f in &fuzes {
        let fuz = Fuz::decode(&fs.read(f).unwrap().unwrap()).unwrap();
        let rel = f.replace('\\', "/");
        let wav = tmp.join(&rel).with_extension("wav");
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        let xwm = wav.with_extension("src.xwm");
        std::fs::write(&xwm, &fuz.audio).unwrap();
        // xWMAEncode works the other way too: XWM → PCM WAV.
        tools.xwm(&xwm, &wav, None).unwrap();
        std::fs::remove_file(&xwm).unwrap();
        originals.push((wav, fuz));
    }
    let l = &set.plugins[p];
    let own = (l.entry.masters.len() as u32) << 24;
    let text = |plugin: &str, info: u32, resp: u8| -> Option<String> {
        if !plugin.eq_ignore_ascii_case("dwarfsphere.esp") {
            return None;
        }
        let path = l.index.by_id.get(&FormId(own | info))?;
        let rec = l.plugin.record_at(path)?;
        let r = responses(rec).ok()?;
        r.into_iter()
            .find(|(n, _)| *n == resp)
            .map(|(_, t)| String::from_utf8_lossy(&t).into_owned())
    };
    let (jobs, skipped) = jobs_from_wavs(&tmp, &text).unwrap();
    eprintln!("задач {}, без текста {}", jobs.len(), skipped.len());
    assert_eq!(jobs.len() + skipped.len(), originals.len());
    assert!(!jobs.is_empty());

    let t = std::time::Instant::now();
    let res = run_jobs(&tools, &jobs, &LipOptions::default(), None, 4);
    eprintln!("собрано за {:?}", t.elapsed());
    for (j, r) in jobs.iter().zip(&res) {
        r.as_ref().unwrap_or_else(|e| panic!("{}: {e}", j.wav.display()));
        let ours = Fuz::decode(&std::fs::read(&j.fuz).unwrap()).unwrap();
        let norm = |p: &std::path::Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
        let (_, orig) = originals.iter().find(|(w, _)| norm(w) == norm(&j.wav)).unwrap();
        let a = Audio::parse(&ours.audio).unwrap();
        let b = Audio::parse(&orig.audio).unwrap();
        eprintln!(
            "{}: «{}» lip {} (было {}), звук {:.2} с (было {:.2})",
            j.fuz.file_name().unwrap().to_string_lossy(),
            j.text,
            ours.lip.len(),
            orig.lip.len(),
            a.seconds(),
            b.seconds()
        );
        assert_eq!(ours.version, 1);
        assert!(!ours.lip.is_empty());
        assert!((a.seconds() - b.seconds()).abs() < 0.2);
    }
    // Our FUZ against Bethesda's LIPFuzer on the same lip and xwm.
    let fuzer = root.join("Tools/LipGen/LipFuzer/LIPFuzer.exe");
    if fuzer.is_file() {
        let j = &jobs[0];
        let dir = tmp.join("fuzer");
        std::fs::create_dir_all(dir.join("out")).unwrap();
        tools.lip(&j.wav, &j.text, &LipOptions::default(), &dir.join("a.lip")).unwrap();
        tools.xwm(&j.wav, &dir.join("a.xwm"), None).unwrap();
        let st = std::process::Command::new(&fuzer)
            .arg("-s")
            .arg(&dir)
            .arg("-d")
            .arg(dir.join("out"))
            .arg("--norec")
            .output()
            .unwrap();
        assert!(st.status.success());
        let theirs = std::fs::read(dir.join("out/a.fuz")).unwrap();
        let ours = Fuz::new(std::fs::read(dir.join("a.lip")).unwrap(), std::fs::read(dir.join("a.xwm")).unwrap());
        assert!(theirs == ours.encode(), "FUZ не как у LIPFuzer");
        eprintln!("FUZ = LIPFuzer байт в байт ({} байт)", theirs.len());
    }
    std::fs::remove_dir_all(&tmp).unwrap();
}
