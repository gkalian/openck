//! JSON on real plugins: export → import gives the same bytes, per record (through text), as a whole document
//! and as a folder; exporting again into the same folder changes nothing.

use std::path::PathBuf;
use std::time::Instant;

use openck_esp::Plugin;
use openck_json::{ExportOptions, Records, Stats, export, export_dir, import, import_dir};

fn name(p: &std::path::Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

/// Each record (and TES4): JSON → text → JSON → record gives the same bytes.
#[test]
fn records_roundtrip_through_text() {
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let t = Instant::now();
        let plugin = Plugin::open(&path).unwrap();
        let n = name(&path);
        let recs = Records::new(&plugin, &ExportOptions::new(&n));
        let mut total = Stats::default();
        let mut bytes = 0usize;
        for rec in std::iter::once(&plugin.header).chain(plugin.records()) {
            let (j, s) = recs.to_json(rec);
            total.add(s);
            let text = serde_json::to_string(&j).unwrap();
            bytes += text.len();
            let back = recs
                .from_json(&serde_json::from_str(&text).unwrap())
                .unwrap_or_else(|e| panic!("{n}: {e}\n{text}"));
            let (mut a, mut b) = (Vec::new(), Vec::new());
            rec.write(&mut a);
            back.write(&mut b);
            assert!(a == b, "{n}: запись {:?} не сошлась", rec.header);
        }
        eprintln!(
            "{n}: записей {}, кодировка {}, байтами: записей {}, подзаписей {}; JSON {} МБ, {:.1} с",
            total.records - 1,
            recs.encoding().name(),
            total.raw_bodies,
            total.raw_fields,
            bytes / 1_000_000,
            t.elapsed().as_secs_f32()
        );
        assert_eq!(total.raw_bodies, 0, "{n}: записи байтами");
    }
}

fn tmp(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("openck-json-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    p
}

/// A whole document: export → import = the original file. Large masters go through a file in a temporary folder.
#[test]
fn document_roundtrip() {
    for path in openck_testdata::existing(openck_testdata::PLUGINS) {
        let t = Instant::now();
        let original = std::fs::read(&path).unwrap();
        let plugin = Plugin::parse(original.clone().into()).unwrap();
        let n = name(&path);
        let dir = tmp("doc");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plugin.json");
        let rep = export(
            &plugin,
            &ExportOptions::new(&n),
            &mut std::fs::File::create(&file).unwrap(),
        )
        .unwrap();
        let size = std::fs::metadata(&file).unwrap().len();
        let back = import(std::fs::File::open(&file).unwrap()).unwrap();
        assert!(back.to_bytes() == original, "{n}: документ не сошёлся");
        eprintln!(
            "{n}: документ {} МБ, записей {}, {:.1} с",
            size / 1_000_000,
            rep.stats.records,
            t.elapsed().as_secs_f32()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// A folder: export → import = the original file; exporting again writes and removes nothing.
#[test]
fn dir_roundtrip() {
    let small = [
        "Dwarfsphere.esp",
        "ccQDRSSE001-SurvivalMode.esl",
        "HearthFires.esm",
    ];
    for path in openck_testdata::existing(&small) {
        let t = Instant::now();
        let original = std::fs::read(&path).unwrap();
        let plugin = Plugin::parse(original.clone().into()).unwrap();
        let n = name(&path);
        let dir = tmp("dir");
        let opts = ExportOptions::new(&n);
        let first = export_dir(&plugin, &opts, &dir).unwrap();
        let back = import_dir(&dir).unwrap();
        assert!(back.added.is_empty());
        assert!(back.plugin.to_bytes() == original, "{n}: папка не сошлась");
        let again = export_dir(&plugin, &opts, &dir).unwrap();
        assert_eq!(
            (again.written, again.removed),
            (0, 0),
            "{n}: повторный экспорт что-то поменял"
        );
        eprintln!(
            "{n}: файлов {}, {:.1} с",
            first.written,
            t.elapsed().as_secs_f32()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
