//! `openck` commands end to end on Dwarfsphere: exit codes, what was written, and that the source was not touched.

use std::path::{Path, PathBuf};
use std::process::Command;

use openck_esp::{Plugin, RecordFlags};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(tag: &str) -> Dir {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn run(args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_openck")).args(["--lang", "ru"]).args(args).output().unwrap();
    let s = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    (o.status.code().unwrap_or(-1), s)
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn bad_usage() {
    assert_eq!(run(&[]).0, 2);
    assert_eq!(run(&["--help"]).0, 0);
    assert_eq!(run(&["nonsense"]).0, 2);
    assert_eq!(run(&["info", "--nope"]).0, 2);
}

#[test]
fn commands() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let src = data.join("Dwarfsphere.esp");
    if !src.is_file() {
        return;
    }
    let before = std::fs::read(&src).unwrap();
    let d = dir("all");
    let at = |n: &str| d.0.join(n);
    let m = "Dwarfsphere.esp";

    for c in ["info", "check", "quests", "seq", "esl", "voice", "assets", "clean", "masters", "upgrade"] {
        let (code, out) = run(&[c, m, "--limit", "1"]);
        assert!(code == 0 || code == 1, "{c}: {code}\n{out}");
    }
    assert_eq!(run(&["info", "NoSuch.esp"]).0, 2);
    assert_eq!(run(&["uses", m, "Gold001", "--limit", "1"]).0, 0);
    assert_eq!(run(&["find", m, "Dwemer", "--limit", "1"]).0, 0);
    assert_eq!(run(&["diff", m, m]).0, 0);

    // Replacement: the file is different, the source is intact, an existing file is not overwritten, with --force a
    // copy
    // remains.
    let o = at("r.esp");
    assert_eq!(run(&["replace", m, "--field", "Weight", "*2", "--type", "WEAP", "-o", s(&o)]).0, 0);
    let first = std::fs::read(&o).unwrap();
    assert_ne!(first, before);
    assert_eq!(run(&["diff", m, s(&o)]).0, 1);
    assert_eq!(run(&["replace", m, "--field", "Weight", "*3", "--type", "WEAP", "-o", s(&o)]).0, 2);
    assert_eq!(std::fs::read(&o).unwrap(), first);
    assert_eq!(run(&["replace", m, "--field", "Weight", "*3", "--type", "WEAP", "-o", s(&o), "--force"]).0, 0);
    assert!(at("openck_backup").read_dir().unwrap().count() > 0);
    // Does not write into the source even with --force.
    assert_eq!(run(&["replace", m, "--field", "Weight", "*3", "--type", "WEAP", "-o", s(&src), "--force"]).0, 2);
    assert_eq!(run(&["replace", s(&o), "--field", "Weight", "*3", "--type", "WEAP", "-o", s(&o), "--force"]).0, 2);

    // ONAM: like PluginSet::refresh_header, not "drop all orphans".
    let e = at("e.esp");
    assert_eq!(run(&["clean", m, "-o", s(&e)]).0, 0);
    let c = Plugin::open(&e).unwrap();
    assert_eq!(c.masters(), Plugin::open(&src).unwrap().masters());
    // Nothing more to clean: the file is not written.
    let n = at("again.esp");
    let (code, out) = run(&["clean", s(&e), "-o", s(&n)]);
    assert!(code == 0 && out.contains("менять нечего") && !n.exists(), "{out}");

    assert_eq!(run(&["seq", m, "-o", s(&d.0)]).0, 0);
    let q = std::fs::read(at("Seq").join("Dwarfsphere.seq")).unwrap();
    let want = openck_dialogue::seq::quests(&Plugin::open(&src).unwrap()).unwrap();
    assert_eq!(openck_dialogue::seq::decode(&q).unwrap(), want);

    // Translation there and back in both formats; without a translation there is nothing to change.
    for f in ["t.json", "t.xml"] {
        assert_eq!(run(&["tr-export", m, "-o", s(&at(f))]).0, 0, "{f}");
        let n = at(&format!("{f}.esp"));
        let (code, out) = run(&["tr-import", m, s(&at(f)), "-o", s(&n)]);
        assert!(code == 0 && !n.exists(), "{f}: {code}\n{out}");
    }
    assert_eq!(run(&["dialogue", m, "-o", s(&at("d.txt"))]).0, 0);

    // A BSA from a small mod folder.
    let md = at("mod");
    std::fs::create_dir_all(md.join("scripts")).unwrap();
    std::fs::write(md.join("scripts").join("a.pex"), b"x").unwrap();
    assert_eq!(run(&["pack", s(&md), "X.esp", "-o", s(&at("bsa"))]).0, 0);
    let b = openck_data::bsa::Archive::open(at("bsa").join("X.bsa")).unwrap();
    assert_eq!(b.files.len(), 1);

    // Papyrus: a clean script, an error with its position, something missing.
    std::fs::write(at("ZzOck.psc"), "Scriptname ZzOck extends Quest\nFunction F()\n  Int x = \"a\"\nEndFunction\n").unwrap();
    let (code, out) = run(&["psc", s(&at("ZzOck.psc"))]);
    assert!(code == 1 && out.contains("ZzOck.psc(3,"), "{out}");
    assert_eq!(run(&["psc", "Actor"]).0, 0);
    assert_eq!(run(&["psc", "NoSuchScriptZz"]).0, 1);
    assert_eq!(run(&["psc"]).0, 2);
    // Building PEX: with an error it does not build, without one it builds, over an existing file only with --force.
    let pex = at("pex");
    assert_eq!(run(&["psc", s(&at("ZzOck.psc")), "-o", s(&pex)]).0, 1);
    assert!(!pex.join("ZzOck.pex").exists());
    std::fs::write(at("ZzOck.psc"), "Scriptname ZzOck extends Quest\nInt Function F()\n  return GetStage() + 1\nEndFunction\n").unwrap();
    assert_eq!(run(&["psc", s(&at("ZzOck.psc")), "-o", s(&pex)]).0, 0);
    let p = openck_papyrus::pex::Pex::decode(&std::fs::read(pex.join("ZzOck.pex")).unwrap()).unwrap();
    assert!(p.user.is_empty() && p.machine.is_empty() && p.objects.len() == 1);
    assert_eq!(run(&["psc", s(&at("ZzOck.psc")), "-o", s(&pex)]).0, 2);
    // Navmesh: the list of cells without one; where one exists, a refusal.
    assert_eq!(run(&["navgen", m]).0, 0);
    assert_eq!(run(&["navgen", m, "DwarfSphere", "-o", s(&at("nav.esp"))]).0, 2);
    assert!(!at("nav.esp").exists());
    let (code, out) = run(&["navgen", m, "000076BB", "-o", s(&at("nav.esp"))]);
    assert_eq!(code, 0, "{out}");
    let count = |p: &Path| Plugin::open(p).unwrap().records().iter().filter(|r| r.sig().0 == *b"NAVM").count();
    assert_eq!(count(&at("nav.esp")), count(&src) + 1);

    let rep = at("report.md");
    let (code, out) = run(&["release", m, "-o", s(&rep)]);
    assert!(code == 0 || code == 1, "{out}");
    let t = std::fs::read_to_string(&rep).unwrap();
    assert!(t.contains("## Навмеш") && t.contains("файл "));
    // An empty response does not ask for a file; a real one without a file, an extra file and a needed texture are
    // visible.
    assert!(t.contains("пустым текстом и без файла (не нужен) 169"));
    assert!(!t.contains("0075a097_1.fuz") && t.contains("dwaspshaglakvoice\\dwaspsadri_dwaspsaketimeto_0075a0a9_1.fuz"));
    assert!(t.contains("- лишний dwaspsadri_dwaspsakehello_0075f20c_1.fuz: "));
    let errors = t.split("## Ресурсы").nth(1).unwrap().split("Предупреждения").next().unwrap();
    assert!(errors.contains("telvannilord_body_n.dds") && !errors.contains("nirnmap01.dds"));

    assert!(!Plugin::open(&src).unwrap().flags().has(RecordFlags::LOCALIZED));
    assert!(std::fs::read(&src).unwrap() == before, "исходник изменён");
}

/// The result's ONAM is checked against an independent recomputation over the set: editing one record must not drop
/// orphans.
#[test]
fn onam_keeps_live_orphans() {
    let Some(data) = openck_testdata::data_dir() else { return };
    if !data.join("legacyorsinium.esm").is_file() {
        return;
    }
    let d = dir("onam");
    // The mod itself has no orphans: we make two from real overrides, a live one and a deleted one.
    let src = d.0.join("src").join("legacyorsinium.esm");
    let mut p = Plugin::open(data.join("legacyorsinium.esm")).unwrap();
    let own = p.masters().len() as u8;
    let mut left: Vec<_> = p.onam_candidates().into_iter().filter(|i| i.master_index() < own).take(2).collect();
    assert_eq!(left.len(), 2);
    let (live, dead) = (openck_esp::FormId(0x00FF_FFF0), openck_esp::FormId(0x00FF_FFF1));
    p.for_each_record_mut(|r| {
        if let Some(i) = left.iter().position(|x| *x == r.form_id()) {
            left.remove(i);
            r.header.form_id = if left.len() == 1 { live } else { dead };
            if left.is_empty() {
                r.header.flags = RecordFlags(r.header.flags.0 | RecordFlags::DELETED);
            }
        }
    });
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    std::fs::write(&src, p.to_bytes()).unwrap();
    let o = d.0.join("legacyorsinium.esm");
    let (code, out) = run(&["replace", s(&src), "--field", "Weight", "*2", "--type", "WEAP", "-o", s(&o)]);
    assert_eq!(code, 0, "{out}");
    let r = Plugin::open(&o).unwrap();
    let f = r.header.fields().unwrap();
    let onam = &f.iter().find(|f| f.sig.0 == *b"ONAM").unwrap().data;
    let has = |id: openck_esp::FormId| onam.chunks(4).any(|c| c == id.0.to_le_bytes());
    assert!(has(live) && !has(dead), "живой сирота остаётся в ONAM, удалённый — нет");
    let ccc = std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let list = [("legacyorsinium.esm".to_string(), true)];
    let order = openck_plugins::LoadOrder::build(&data, &list, &openck_plugins::parse_ccc(&ccc)).unwrap();
    let order = order.with_masters_of("legacyorsinium.esm").unwrap();
    let place = |n: &str| if n == "legacyorsinium.esm" { o.clone() } else { data.join(n) };
    let set = openck_plugins::PluginSet::load_files(&order, place).unwrap();
    let p = set.position("legacyorsinium.esm").unwrap();
    assert!(!set.header_changes(p).any(), "{:?}", set.header_changes(p));
}

/// Merge: resources go next to it, over existing ones only with --force, into Data never.
#[test]
fn merge_small() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let d = dir("merge");
    let t = d.0.join("in");
    std::fs::create_dir_all(&t).unwrap();
    // Two small plugins from Dwarfsphere: a new ESP with the Skyrim.esm master and one form.
    for (n, id) in [("A.esp", "AForm"), ("B.esp", "BForm")] {
        std::fs::write(t.join(n), tiny(id)).unwrap();
    }
    let (a, b) = (t.join("A.esp"), t.join("B.esp"));
    let out = d.0.join("out").join("M.esp");
    let (code, log) = run(&["merge", s(&a), s(&b), "-o", s(&out)]);
    assert_eq!(code, 0, "{log}");
    let p = Plugin::open(&out).unwrap();
    assert_eq!(p.records().len(), 2);
    assert_eq!(run(&["merge", s(&a), s(&b), "-o", s(&out)]).0, 2, "существующее не перезаписывается");
    let bad = data.join("OpenckTestMerge.esp");
    assert_eq!(run(&["merge", s(&a), s(&b), "-o", s(&bad)]).0, 2);
    assert!(!bad.exists(), "в Data не пишем");
}

fn tiny(edid: &str) -> Vec<u8> {
    let sub = |s: &[u8; 4], d: &[u8]| [&s[..], &(d.len() as u16).to_le_bytes(), d].concat();
    let rec = |sig: &[u8; 4], id: u32, body: Vec<u8>| {
        let tail = [0, 0, 0, 0, 44, 0, 0, 0];
        [&sig[..], &(body.len() as u32).to_le_bytes(), &[0; 4], &id.to_le_bytes(), &tail, &body].concat()
    };
    let hedr = [&1.71f32.to_le_bytes()[..], &2u32.to_le_bytes(), &0x900u32.to_le_bytes()].concat();
    let head = [sub(b"HEDR", &hedr), sub(b"MAST", b"Skyrim.esm\0"), sub(b"DATA", &[0; 8])].concat();
    let form = rec(b"KYWD", 0x0100_0800, sub(b"EDID", format!("{edid}\0").as_bytes()));
    let size = (24 + form.len() as u32).to_le_bytes();
    let group = [&b"GRUP"[..], &size, b"KYWD", &[0; 12], &form].concat();
    [rec(b"TES4", 0, head), group].concat()
}
