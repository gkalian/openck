use std::path::{Path, PathBuf};

use crate::bsa::{ArchiveBuilder, presets};

use super::*;

/// A temporary Data folder, removed at the end of the test.
struct TempData(PathBuf);

impl TempData {
    fn new(tag: &str) -> TempData {
        let p = std::env::temp_dir().join(format!("openck-data-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempData(p)
    }
    fn archive(&self, name: &str, files: &[(&str, &[u8])]) {
        let mut b = ArchiveBuilder::new(presets::MESHES, 1);
        for (path, data) in files {
            b.add(path.as_bytes(), data.to_vec()).unwrap();
        }
        let mut out = Vec::new();
        b.write(&mut out).unwrap();
        std::fs::write(self.0.join(name), out).unwrap();
    }
    fn loose(&self, rel: &str, data: &[u8]) {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempData {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn later_archive_and_loose_files_win() {
    let d = TempData::new("order");
    d.archive(
        "A.bsa",
        &[("meshes/x/one.nif", b"A1"), ("meshes/x/two.nif", b"A2")],
    );
    d.archive(
        "B.bsa",
        &[("meshes/x/two.nif", b"B2"), ("textures/t.dds", b"Bt")],
    );
    d.loose("Meshes/X/Two.nif", b"loose");
    d.loose("Plugin.esp", b"not a resource"); // the Data root is not loose files
    let names = ["A.bsa", "Missing.bsa", "B.bsa", "a.BSA"].map(String::from);
    let fs = DataFs::open(d.path(), &names).unwrap();

    assert_eq!(
        fs.archives.len(),
        2,
        "повтор имени не грузит архив второй раз"
    );
    assert_eq!(fs.missing, ["Missing.bsa"]);
    assert_eq!(fs.read("MESHES/x/one.nif").unwrap().unwrap(), b"A1");
    assert_eq!(fs.read(r"meshes\x\two.nif").unwrap().unwrap(), b"loose");
    assert_eq!(fs.read("textures/t.dds").unwrap().unwrap(), b"Bt");
    assert_eq!(fs.read("plugin.esp").unwrap(), None);
    let chain: Vec<&str> = fs
        .sources("meshes/x/two.nif")
        .iter()
        .map(|s| fs.describe(*s))
        .collect();
    assert_eq!(chain, ["A.bsa", "B.bsa", "Data"]);
    assert_eq!(fs.paths_under("meshes/").count(), 2);

    std::fs::remove_file(d.path().join("Meshes/X/Two.nif")).unwrap();
    let mut fs = fs;
    fs.rescan_loose().unwrap();
    assert_eq!(fs.read("meshes/x/two.nif").unwrap().unwrap(), b"B2");
}

#[test]
fn settings_from_ini_with_fallback() {
    let ck =
        Ini::parse("[Archive]\nSResourceArchiveList2=Skyrim - Voices_en0.bsa, _ResourcePack.bsa\n");
    let game = Ini::parse(
        "[Archive]\nsResourceArchiveList=Skyrim - Misc.bsa\nsResourceArchiveList2=Other.bsa\n[General]\nsLanguage=RUSSIAN\n",
    );
    let s = Settings::from_ini(&ck, &game);
    assert_eq!(
        s.archives,
        [
            "Skyrim - Misc.bsa",
            "Skyrim - Voices_en0.bsa",
            "_ResourcePack.bsa"
        ]
    );
    assert_eq!(s.language, "russian");
}

/// MO2 layers: the upper mod overrides the lower one and Data, a disabled one is invisible, originals stay in place.
#[test]
fn mo2_layers() {
    let t = TempData::new("mo2");
    let w = |rel: &str, d: &[u8]| t.loose(rel, d);
    w("game/Data/textures/a.dds", b"game");
    w("game/Data/textures/b.dds", b"game");
    w("mods/Low/Textures/A.dds", b"low");
    w("mods/High/textures/a.dds", b"high");
    w("mods/Off/textures/a.dds", b"off");
    w("overwrite/textures/c.dds", b"over");
    w("profiles/P/modlist.txt", b"-Off\n+High\n+Low\n+Gone\n");
    w("profiles/P/plugins.txt", b"*A.esp\n");
    w("profiles/P/settings.ini", b"[General]\nLocalSettings=true\n");
    w("profiles/P/skyrim.ini", b"[General]\nsLanguage=RUSSIAN\n[Archive]\nsResourceArchiveList=X.bsa\n");
    let game = t.path().join("game");
    let p = mo2::Profile::load(t.path(), "P", &game.join("Data")).unwrap();
    assert_eq!(p.missing, ["Gone"]);
    assert_eq!(p.layers.len(), 4);
    let (fs, s) = DataFs::for_profile(&game, &p, &LoadOrder::default()).unwrap();
    assert_eq!(s.language, "russian");
    assert_eq!(fs.missing, ["X.bsa"]);
    let read = |x: &str| fs.read(x).unwrap().unwrap();
    assert_eq!((read("textures\\a.dds"), read("textures\\b.dds"), read("textures\\c.dds")), (b"high".to_vec(), b"game".to_vec(), b"over".to_vec()));
    assert_eq!(fs.sources("textures\\a.dds").len(), 1);
}
