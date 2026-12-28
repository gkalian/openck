//! Dwarfsphere and legacyorsinium assets: what is used, what is missing, what is unused; repacking into BSA.

use std::collections::BTreeMap;

use openck_ops::assets::{Status, Usage, User, duplicates, exists, fix, owned, pack};
use openck_data::DataFs;
use openck_mesh::nif::Nif;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

const MODS: &[&str] = &["Dwarfsphere", "legacyorsinium"];

fn load() -> Option<(PluginSet, DataFs)> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = ["Dwarfsphere.esp", "legacyorsinium.esm"]
        .iter()
        .filter(|n| data.join(n).is_file())
        .map(|n| (n.to_string(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    Some((set, fs))
}

#[test]
fn usage_of_mods() {
    let Some((set, fs)) = load() else { return };
    let mut all = Vec::new();
    for m in MODS {
        all.extend(owned(&fs, &[&format!("{m}.bsa"), &format!("{m} - Textures.bsa")], false));
    }
    let u = Usage::build(&set, &fs, &all).unwrap();
    let total = u.paths().count();
    let found = u.paths().filter(|p| exists(&fs, p)).count();
    eprintln!("названо файлов {total}, есть {found}; не разобралось {:?}", u.broken);
    assert!(found * 100 >= total * 93, "правило путей не то");
    for (p, l) in set.plugins.iter().enumerate() {
        let m = u.missing(&fs, |x| matches!(x, User::Record(q, ..) if *q == p));
        let ext = |m: &openck_ops::assets::Missing| m.path.rsplit('.').next().unwrap().to_string();
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        m.iter().for_each(|x| *by.entry(ext(x)).or_default() += 1);
        let some: Vec<_> = m.iter().take(4).map(|x| x.path.as_str()).collect();
        eprintln!("{}: записи называют, но нет {by:?} {some:?}", l.entry.name);
    }
    for m in MODS {
        let files = owned(&fs, &[&format!("{m}.bsa"), &format!("{m} - Textures.bsa")], false);
        if files.is_empty() {
            continue;
        }
        let mut by: BTreeMap<Status, usize> = BTreeMap::new();
        files.iter().for_each(|f| *by.entry(u.classify(&fs, f)).or_default() += 1);
        let unused = u.unused(&fs, &files);
        let deep = u.unused_deep(&fs, &files);
        assert!(unused.iter().all(|f| deep.contains(f)));
        let dup = duplicates(&fs, &files).unwrap();
        eprintln!("{m}: файлов {}, {by:?}, лишних с зависимыми {}, групп дублей {}", files.len(), deep.len(), dup.len());
        unused.iter().step_by(1 + unused.len() / 14).for_each(|f| eprintln!("   лишний {f}"));
        let set_of: std::collections::HashSet<&String> = files.iter().collect();
        let miss = u.missing(&fs, |x| matches!(x, User::File(f) if set_of.contains(f)));
        eprintln!("   файлы называют, но нет: {}", miss.len());
        miss.iter().take(6).for_each(|x| eprintln!("   нет {} ← {:?}", x.path, x.users[0]));
        // Nothing that mod records name and that lies in the mod may be reported as unused.
        for f in &unused {
            assert!(u.users(f).is_empty());
        }
    }
}

/// Vanilla model paths are already correct: almost nothing to fix, and fixing does not break other files.
#[test]
fn textures_fix_is_conservative() {
    let Some((_, fs)) = load() else { return };
    let (mut files, mut fixed, mut bad) = (0, 0, 0);
    let mut sample = Vec::new();
    for p in fs.paths_under("meshes\\") {
        let p = String::from_utf8_lossy(p);
        if !p.ends_with(".nif") {
            continue;
        }
        let Some(b) = fs.read(&p).unwrap() else { continue };
        let Ok(mut n) = Nif::parse(&b) else { continue };
        files += 1;
        let before: Vec<_> = n.texture_refs();
        let fx = fix::fix_textures(&mut n, |_| None);
        if fx.is_empty() {
            assert_eq!(n.to_bytes(), b, "{p}");
            continue;
        }
        fixed += 1;
        let again = Nif::parse(&n.to_bytes()).unwrap();
        assert_eq!(again.texture_refs().len(), before.len(), "{p}");
        bad += fx.iter().filter(|f| fs.exists(&f.old) && !fs.exists(&f.new.to_lowercase())).count();
        if sample.len() < 6 {
            sample.push(fx[0].clone());
        }
        let mut twice = again;
        assert!(fix::fix_textures(&mut twice, |_| None).is_empty(), "{p}");
    }
    eprintln!("NIF {files}, с исправлениями {fixed}, примеры {sample:?}");
    assert_eq!(bad, 0);
    assert!(fixed * 100 < files, "исправляется слишком много");
}

/// Mod archives → folder → archives: same contents.
#[test]
fn repack_mod() {
    let Some((_, fs)) = load() else { return };
    let files = owned(&fs, &["Dwarfsphere.bsa"], false);
    if files.is_empty() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("openck-repack-{}", std::process::id()));
    let (src, out) = (dir.join("src"), dir.join("out"));
    std::fs::create_dir_all(&out).unwrap();
    let mut n = 0;
    for f in files.iter().step_by(20) {
        let p = src.join(f.replace('\\', "/"));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, fs.read(f).unwrap().unwrap()).unwrap();
        n += 1;
    }
    let plan = pack::plan(&src, "Dwarfsphere.esp").unwrap();
    let w = pack::write(&plan, &out, false);
    let skipped: Vec<_> = plan.skipped.iter().map(|s| s.1).collect();
    std::fs::remove_dir_all(&dir).unwrap();
    let w = w.unwrap();
    eprintln!("файлов {n}, записано {w:?}, пропущено {skipped:?}");
    assert_eq!(w.iter().map(|x| x.files).sum::<usize>() + skipped.len(), n);
}
