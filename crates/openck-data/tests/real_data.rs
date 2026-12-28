//! Data of a real installation: CK ini + archives of the test set's plugins, loose files.

use openck_data::{DataFs, Source};
use openck_plugins::{LoadOrder, parse_ccc};

#[test]
fn game_data_resolves() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let names: Vec<String> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    // As the game does: implicit masters, Creation Club from Skyrim.ccc, then the plugins of the set.
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let active: Vec<(String, bool)> = names.into_iter().map(|n| (n, true)).collect();
    let order = LoadOrder::build(&data, &active, &parse_ccc(&ccc)).unwrap();
    let t = std::time::Instant::now();
    let (fs, settings) = DataFs::for_game(root, &order).unwrap();
    eprintln!(
        "архивов {}, нет файлов: {:?}, путей {}, язык {}, за {:?}",
        fs.archives.len(),
        fs.missing,
        fs.len(),
        settings.language,
        t.elapsed()
    );
    assert!(!settings.archives.is_empty());

    // Master strings are in the Interface archive.
    let s = fs
        .read(&format!("strings/skyrim_{}.strings", settings.language))
        .unwrap()
        .expect("таблица строк Skyrim.esm");
    assert!(s.len() > 1000);

    // Files that loose files override in archives.
    let mut overridden = 0;
    let mut loose = 0;
    for p in fs.paths() {
        let p = String::from_utf8_lossy(p);
        let src = fs.sources(&p);
        if src.last() == Some(&Source::Loose) {
            loose += 1;
            if src.len() > 1 {
                overridden += 1;
            }
        }
    }
    eprintln!("россыпь: {loose} файлов, из них перекрывают архивы: {overridden}");

    // The plugin archive is attached: a Dwarfsphere mesh can be read.
    if order.position("Dwarfsphere.esp").is_some() {
        let p = fs
            .paths_under("meshes\\dwarfsphere\\")
            .next()
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .expect("меши Dwarfsphere");
        let src = fs.source(&p).unwrap();
        eprintln!("{p}: из {}", fs.describe(src));
        assert!(
            fs.read(&p)
                .unwrap()
                .unwrap()
                .starts_with(b"Gamebryo File Format")
        );
    }
}
