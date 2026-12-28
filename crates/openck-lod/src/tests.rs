use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::files::*;
use crate::state::{Part, State};
use crate::tools::*;

#[test]
fn settings() {
    // lodsettings\tamriel.lod.
    let b = [0xA0, 0xFF, 0xA0, 0xFF, 0, 1, 0, 0, 4, 0, 0, 0, 32, 0, 0, 0];
    let s = LodSettings::decode(&b).unwrap();
    assert_eq!((s.x, s.y, s.stride), (-96, -96, 256));
    assert_eq!(s.encode(), b);
    assert_eq!(s.levels().collect::<Vec<_>>(), [4, 8, 16, 32]);
    assert!(s.on_grid(4, 0, -12) && s.on_grid(32, -96, 128));
    assert!(!s.on_grid(4, 1, 0), "не на сетке");
    assert!(!s.on_grid(64, -96, -96), "нет уровня");
    assert!(!s.on_grid(4, 160, 0), "за краем");
    assert_eq!(s.block_of(4, 5, -3), Some((4, -4)));
    assert_eq!(s.block_of(32, -1, -96), Some((-32, -96)));
    assert_eq!(s.block_of(4, 1000, 0), None);
    assert!(LodSettings::decode(&b[..15]).is_err());
    // Garbage levels do not cause a loop.
    let bad = LodSettings {
        min_level: 0,
        max_level: i32::MAX,
        ..s
    };
    assert!(bad.levels().count() <= 31);
}

#[test]
fn trees() {
    let t = Tree {
        pos: [1.0, 2.0, 3.0],
        rotation: 0.5,
        scale: 0.9,
        form: 0x0200_1234,
        unknown: [1, 0xC500_0000],
    };
    let v = Btt {
        groups: vec![(2, vec![t, t]), (7, vec![])],
        tail: vec![],
    };
    let b = encode_btt(&v);
    assert_eq!(decode_btt(&b).unwrap(), v);
    assert!(decode_btt(&b[..b.len() - 1]).is_err());
    let long = [&b[..], &[1, 2, 3]].concat();
    let d = decode_btt(&long).unwrap();
    assert_eq!((d.tail.len(), encode_btt(&d)), (3, long));
    // A counter larger than the data is an error, not a panic and not an allocation.
    let mut huge = b.clone();
    huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode_btt(&huge).is_err());
    let l = vec![TreeType {
        index: 0,
        width: 1.0,
        height: 2.0,
        uv: [0.0, 0.1, 0.2, 0.3],
        unknown: 0,
    }];
    let b = encode_lst(&l);
    assert_eq!(decode_lst(&b).unwrap(), l);
    assert!(decode_lst(&b[..20]).is_err() && decode_lst(&[]).is_err());
}

#[test]
fn block_names() {
    let b = BlockName::parse("tamriel.4.-16.8").unwrap();
    assert_eq!(
        (b.world.as_str(), b.level, b.x, b.y, b.season),
        ("tamriel", 4, -16, 8, None)
    );
    let b = BlockName::parse("tamriel.32.0.-96.win").unwrap();
    assert_eq!((b.level, b.y, b.season.as_deref()), (32, -96, Some("win")));
    assert_eq!(
        BlockName::parse("my.world.4.0.0").unwrap().world,
        "my.world"
    );
    assert!(BlockName::parse("tamriel.4.0").is_none());
    assert!(BlockName::parse("tamriel").is_none());
}

#[test]
fn state_text() {
    let mut a = State::default();
    let k = |p, x| ("my world".to_owned(), p, x, -4);
    a.blocks.insert(k(Part::Terrain, 0), 1);
    a.blocks.insert(k(Part::Objects, 0), u64::MAX);
    a.blocks.insert(k(Part::Objects, 4), 3);
    assert_eq!(State::from_text(&a.to_text()).unwrap(), a);
    let mut b = a.clone();
    assert!(a.changed(&b).is_empty());
    b.blocks.insert(k(Part::Objects, 0), 5);
    b.blocks.remove(&k(Part::Objects, 4));
    b.blocks.insert(k(Part::Terrain, 8), 6);
    assert_eq!(
        a.changed(&b),
        [
            k(Part::Terrain, 8),
            k(Part::Objects, 0),
            k(Part::Objects, 4)
        ]
    );
    assert!(State::from_text("что-то другое").is_err());
    let bad = format!("{}o x\n", a.to_text());
    assert!(State::from_text(&bad).is_err());
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("openck-lod-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn output_folder() {
    let t = temp("out");
    let game = t.join("Skyrim Special Edition");
    std::fs::create_dir_all(game.join("Data")).unwrap();
    let ok = |p: &Path| check_output(&game, p);
    assert!(ok(&t.join("LOD Output")).is_ok());
    // A similar name prefix is a different folder.
    assert!(ok(&t.join("Skyrim Special Edition LOD")).is_ok());
    for inside in ["", "Data", "data\\meshes", "Data\\..\\Data", "новая\\папка"] {
        let r = ok(&game.join(inside));
        assert!(matches!(r, Err(ToolError::InsideGame(_))), "{inside}");
    }
    let upper = PathBuf::from(game.to_str().unwrap().to_uppercase());
    assert!(matches!(ok(&upper), Err(ToolError::InsideGame(_))));
    assert!(matches!(
        ok(&t
            .join("LOD")
            .join("..")
            .join("Skyrim Special Edition")
            .join("x")),
        Err(ToolError::InsideGame(_))
    ));
    assert!(matches!(ok(&t), Err(ToolError::AroundGame(_))));
    let mo2 = t.join("MO2");
    for d in ["mods", "profiles", "overwrite", "mods\\LOD Output"] {
        std::fs::create_dir_all(mo2.join(d)).unwrap();
    }
    for d in ["", "mods", "overwrite", "profiles"] {
        assert!(matches!(ok(&mo2.join(d)), Err(ToolError::Unsafe(_))), "{d}");
    }
    assert!(ok(&mo2.join("mods").join("LOD Output")).is_ok());
    let other = t.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("ModOrganizer.ini"), "").unwrap();
    assert!(matches!(ok(&other), Err(ToolError::Unsafe(_))));
    std::fs::remove_dir_all(t).unwrap();
}

#[test]
fn arguments() {
    let mut job = Job {
        game: "C:\\Games\\Skyrim SE".into(),
        output: "D:\\LOD Output".into(),
        plugins: "C:\\tmp\\plugins.txt".into(),
        worlds: vec!["Tamriel".into(), "DLC2SolstheimWorld".into()],
        extra: vec!["--seasons".into()],
    };
    let exe = Path::new("D:\\x\\xLODGenx64.exe");
    let line = |t, j: &Job| command_line(exe, &args(t, j).unwrap());
    assert_eq!(
        line(Tool::XLodGen, &job),
        r#""D:\x\xLODGenx64.exe" -sse -d:"C:\Games\Skyrim SE\Data\" -p:"C:\tmp\plugins.txt" -o:"D:\LOD Output\""#
    );
    assert_eq!(
        line(Tool::AnvilLod, &job),
        r#""D:\x\xLODGenx64.exe" generate --data "C:\Games\Skyrim SE\Data" --plugins C:\tmp\plugins.txt --output "D:\LOD Output" --worldspace Tamriel --worldspace DLC2SolstheimWorld --seasons"#
    );
    job.worlds = vec!["--output".into()];
    assert!(matches!(
        args(Tool::AnvilLod, &job),
        Err(ToolError::BadWorld(_))
    ));
    job.output = "D:\\a\"b".into();
    assert!(matches!(
        args(Tool::DynDolod, &job),
        Err(ToolError::BadPath(_))
    ));
    assert_eq!(outcome(Tool::AnvilLod, Some(0)), Outcome::Done);
    assert_eq!(outcome(Tool::AnvilLod, Some(1)), Outcome::Incomplete);
    assert_eq!(outcome(Tool::AnvilLod, Some(2)), Outcome::NotRun);
    assert_eq!(outcome(Tool::XLodGen, Some(1)), Outcome::Failed(Some(1)));
    assert_eq!(outcome(Tool::AnvilLod, None), Outcome::Failed(None));
}

#[test]
fn logs() {
    let old = "X starting session 1\n[00:01] <Error: старая>\n[00:02] LOD generation complete\n";
    let r = log_result(Tool::XLodGen, old);
    assert!(r.complete && r.errors == ["[00:01] <Error: старая>"]);
    // A new run has not finished: the old result does not count.
    let new =
        format!("{old}X starting session 2\n[00:01] <Note: < Error: Could not be resolved > >\n");
    assert_eq!(log_result(Tool::XLodGen, &new), LogResult::default());
    let t = "X starting session\n[01:25] TexGen completed successfully\n";
    assert!(log_result(Tool::TexGen, t).complete);
}

/// A real process with Cyrillic and spaces in the path: lines, exit code, cancellation.
#[cfg(windows)]
#[test]
fn processes() {
    let dir = temp("процесс 1");
    let cmd = PathBuf::from(std::env::var("ComSpec").unwrap());
    let script = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p
    };
    let go = |bat: &Path, cancel: &AtomicBool| {
        let mut lines = Vec::new();
        // cmd.exe instead of a generator: the script file as an argument.
        let a = [
            Arg::Plain("/d".into()),
            Arg::Plain("/c".into()),
            Arg::Plain(bat.to_str().unwrap().into()),
        ];
        let r = spawn(&cmd, &a, true, cancel, &mut |s| lines.push(s.to_owned()));
        (r.unwrap(), lines)
    };
    let no = AtomicBool::new(false);
    let (code, lines) = go(
        &script("a.cmd", "@echo one\r\n@echo two 1>&2\r\n@exit /b 2\r\n"),
        &no,
    );
    assert_eq!(code, Some(Some(2)));
    let mut lines = lines;
    lines.sort();
    assert_eq!(lines, ["one", "two"]);
    let (code, _) = go(&script("b.cmd", "@exit /b 0\r\n"), &no);
    assert_eq!(code, Some(Some(0)));
    // Large output does not get stuck in the pipe.
    let many = "@for /L %%i in (1,1,20000) do @echo line %%i\r\n";
    let (code, lines) = go(&script("c.cmd", many), &no);
    assert_eq!((code, lines.len()), (Some(Some(0)), 20000));
    let yes = AtomicBool::new(false);
    yes.store(true, Ordering::Relaxed);
    let (code, _) = go(&script("d.cmd", ":a\r\n@goto a\r\n"), &yes);
    assert_eq!(code, None);
    // Argument quotes arrive as written.
    let a = [
        Arg::Plain("/d".into()),
        Arg::Plain("/c".into()),
        Arg::Plain("echo".into()),
        Arg::Raw("-o:\"D:\\LOD Output\\\"".into()),
    ];
    let mut got = Vec::new();
    spawn(&cmd, &a, true, &no, &mut |s| got.push(s.to_owned())).unwrap();
    assert_eq!(got, ["-o:\"D:\\LOD Output\\\""]);
    let miss = spawn(&dir.join("нет.exe"), &[], true, &no, &mut |_| {});
    assert!(matches!(miss, Err(ToolError::Missing(_))));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn find_tools() {
    let d = temp("find");
    assert_eq!(Tool::XLodGen.find(&d), None);
    std::fs::write(d.join("xLODGen.exe"), "").unwrap();
    assert_eq!(Tool::XLodGen.find(&d), Some(d.join("xLODGen.exe")));
    std::fs::write(d.join("xLODGenx64.exe"), "").unwrap();
    let x = Tool::XLodGen.find(&d).unwrap();
    assert_eq!(x, d.join("xLODGenx64.exe"));
    assert_eq!(Tool::XLodGen.find(&x), Some(x.clone()));
    assert_eq!(Tool::DynDolod.find(&x), None, "чужой exe");
    assert_eq!(Tool::XLodGen.log(&x), Some(d.join("SSELODGen_log.txt")));
    std::fs::remove_dir_all(d).unwrap();
}
