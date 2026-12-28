use std::fs;
use std::path::PathBuf;

use openck_data::DataFs;

use crate::assets::{duplicates, fix::canonical, pack, resolve};

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("openck-assets-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn put(&self, rel: &str, data: &[u8]) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn resolve_paths() {
    let r = |s| resolve(s);
    assert_eq!(r("Clutter\\A.nif").as_deref(), Some("meshes\\clutter\\a.nif"));
    assert_eq!(r("Data/Textures//x.DDS\0").as_deref(), Some("textures\\x.dds"));
    assert_eq!(r("Data\\Music\\a.xwm").as_deref(), Some("music\\a.xwm"));
    assert_eq!(r("Sound\\fx\\a.wav").as_deref(), Some("sound\\fx\\a.wav"));
    assert_eq!(r("конец фразы."), None);
    assert_eq!(r(".nif"), None);
    assert_eq!(r("a.txt"), None);
    assert_eq!(r("Interface\\Book.nif").as_deref(), Some("meshes\\interface\\book.nif"));
    assert_eq!(r("Meshes\\a.nif").as_deref(), Some("meshes\\a.nif"));
}

#[test]
fn canonical_paths() {
    assert_eq!(canonical("C:\\Games\\Data\\Textures\\A\\b.dds"), "Textures\\A\\b.dds");
    assert_eq!(canonical("textures/a//b.dds"), "textures\\a\\b.dds");
    assert_eq!(canonical("a\\b.dds"), "textures\\a\\b.dds");
    assert_eq!(canonical("data\\a\\b.dds"), "textures\\a\\b.dds");
    assert_eq!(canonical("мояпапка\\b.dds"), "textures\\мояпапка\\b.dds");
    assert_eq!(canonical("textures\\ok.dds"), "textures\\ok.dds");
}

#[test]
fn find_duplicates() {
    let t = Tmp::new("dup");
    t.put("textures/a.dds", b"one");
    t.put("textures/b.dds", b"one");
    t.put("textures/c.dds", b"two");
    t.put("textures/e1.dds", b"");
    t.put("textures/e2.dds", b"");
    let fs = DataFs::open(&t.0, &[]).unwrap();
    let files = crate::assets::owned(&fs, &[], true);
    assert_eq!(files.len(), 5);
    let d = duplicates(&fs, &files).unwrap();
    assert_eq!(d, [["textures\\a.dds".to_string(), "textures\\b.dds".into()]]);
}

#[test]
fn pack_mod() {
    let t = Tmp::new("pack");
    t.put("My.esp", b"x");
    t.put("meshes/A.nif", &[7; 5000]);
    t.put("sound/fx/a.wav", &[1; 300]);
    t.put("scripts/a.pex", b"pex");
    t.put("scripts/source/a.psc", b"src");
    t.put("textures/T.dds", &[3; 9000]);
    t.put("skse/plugins/x.dll", b"dll");
    t.put("textures/имя.dds", b"n");
    let p = pack::plan(&t.0, "My.esp").unwrap();
    let names: Vec<_> = p.archives.keys().cloned().collect();
    assert_eq!(names, ["My - Textures.bsa", "My.bsa"]);
    let kinds: Vec<_> = p.skipped.iter().map(|s| s.1).collect();
    use pack::Skip::*;
    assert_eq!(kinds.len(), 4);
    assert!([Root, Source, LooseOnly, NonAscii].iter().all(|k| kinds.contains(k)));
    let out = Tmp::new("pack-out");
    let w = pack::write(&p, &out.0, false).unwrap();
    assert_eq!(w.iter().map(|x| x.files).collect::<Vec<_>>(), [1, 3]);
    assert!(matches!(pack::write(&p, &out.0, false), Err(crate::assets::Error::Exists(_))));
    pack::write(&p, &out.0, true).unwrap();
    let fs = DataFs::open(&out.0, &["My.bsa".into(), "My - Textures.bsa".into()]).unwrap();
    assert_eq!(fs.read("meshes\\a.nif").unwrap().unwrap(), [7; 5000]);
    assert_eq!(fs.read("textures\\t.dds").unwrap().unwrap(), [3; 9000]);
    assert_eq!(fs::read_dir(&out.0).unwrap().count(), 2);
}

#[test]
fn file_list_round_trip() {
    let t = Tmp::new("achlist");
    let p = t.0.join("a.achlist");
    pack::write_list(&p, ["meshes\\a.nif", "scripts\\b.pex"]).unwrap();
    assert_eq!(pack::read_list(&p).unwrap(), (vec!["meshes\\a.nif".into(), "scripts\\b.pex".into()], 0));
    // A full path, a foreign path and a number.
    fs::write(&p, r#"["C:\\Game\\Data\\Textures\\T.dds", "D:\\other\\x.nif", 5]"#).unwrap();
    assert_eq!(pack::read_list(&p).unwrap(), (vec!["textures\\t.dds".into()], 2));
    fs::write(&p, "{}").unwrap();
    assert!(pack::read_list(&p).is_err());
}
