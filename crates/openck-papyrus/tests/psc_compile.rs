//! Our own compiler: PEX as from PapyrusCompiler.
#[path = "psc_pex/mod.rs"]
mod pex;
#[path = "psc_random/mod.rs"]
mod random;

use openck_data::DataFs;
use openck_papyrus::{Compiler, Target};
use openck_papyrus::pex::{Pex, pex_path};
use openck_plugins::{LoadOrder, parse_ccc};
use openck_papyrus::psc::{Library, Stamp, compile, compile_with};

fn folders(data: &std::path::Path) -> Vec<std::path::PathBuf> {
    vec![data.join("Scripts").join("Source"), data.join("Source").join("Scripts")]
}

/// All sources of the installation against the finished PEX.
#[test]
fn vanilla() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let lib = Library::new(&folders(&data));
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[], &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let names: Vec<String> = lib.names().into_iter().filter(|n| !n.starts_with("sheson")).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let (mut n, mut bad) = (0, Vec::new());
        while let Some(name) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            let Some(b) = fs.read(&pex_path(name)).unwrap() else { continue };
            let theirs = Pex::decode(&b).unwrap();
            let bytes = compile(&lib, name, &Stamp::default()).unwrap_or_else(|e| panic!("{name}: {e:?}")).encode();
            let ours = Pex::decode(&bytes).unwrap();
            assert_eq!(ours.encode(), bytes, "{name}");
            n += 1;
            if !pex::same(&ours, &theirs) {
                bad.push(name.clone());
            }
        }
        (n, bad)
    };
    let (mut n, mut bad) = (0, Vec::new());
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        for h in hs {
            let x = h.join().unwrap();
            n += x.0;
            bad.extend(x.1);
        }
    });
    bad.sort();
    eprintln!("скриптов {n}, не совпали {}: {bad:?}", bad.len());
    assert!(n > 14_000 && bad.len() <= 10);
}

/// Random scripts: both build them.
#[test]
fn random_scripts() {
    random_run(false);
}

/// The same with `-op`: constant folding and dropped variables.
#[test]
fn random_scripts_optimized() {
    random_run(true);
}

fn random_run(optimize: bool) {
    let Some(data) = openck_testdata::data_dir() else { return };
    let seed: u64 = std::env::var("OPENCK_PSC_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let dir = std::env::temp_dir().join(format!("openck-psc-random-{}-{optimize}", std::process::id()));
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let names: Vec<String> = (0..60).map(|i| format!("ZzRandom{i}")).collect();
    for (i, n) in names.iter().enumerate() {
        std::fs::write(src.join(format!("{n}.psc")), random::script(n, seed * 1000 + i as u64)).unwrap();
    }
    let mut c = Compiler::for_game(data.parent().unwrap(), std::slice::from_ref(&src)).unwrap();
    c.output = dir.join("out");
    c.optimize = optimize;
    let run = c.run(&Target::Folder(src.clone())).unwrap();
    let mut all = vec![src];
    all.extend(folders(&data));
    let lib = Library::new(&all);
    let (mut same, mut built, mut exact) = (0, 0, 0);
    for n in &names {
        let theirs = std::fs::read(c.output.join(format!("{n}.pex"))).ok();
        let ours = compile_with(&lib, n, &Stamp::default(), optimize);
        let Some(b) = theirs else {
            eprintln!("{n}: компилятор: {:?}; мы: {:?}", run.output.for_script(n).iter().map(|d| (d.line, &d.message)).take(2).collect::<Vec<_>>(), ours.err());
            continue;
        };
        built += 1;
        let ours = match ours {
            Ok(p) => Pex::decode(&p.encode()).unwrap(),
            Err(e) => {
                eprintln!("{n}: не собран нами: {e:?}");
                continue;
            }
        };
        let theirs = Pex::decode(&b).unwrap();
        exact += usize::from(pex::same(&ours, &theirs));
        match pex::meaning(&ours, &theirs) {
            Ok(()) => same += 1,
            Err(e) => eprintln!("{n}: {e}"),
        }
    }
    eprintln!("-op {optimize}, зерно {seed}: собрано {built} из {}, смысл тот же {same}, вплоть до имён {exact}", names.len());
    if std::env::var_os("OPENCK_PSC_KEEP").is_some() {
        eprintln!("{}", dir.display());
    } else {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    assert!(built >= 40 && same == built);
}

/// `-op` on edge cases: literal text, Float precision, `False && f()`, unused variables.
#[test]
fn optimize_edges() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let dir = std::env::temp_dir().join(format!("openck-psc-op-{}", std::process::id()));
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let body = r#"ScriptName ZzOpEdges extends Quest
Int Function F()
    Return 1
EndFunction
Function Run()
    Int unused
    Int used
    String s = 1.50 as String
    s = TRUE as String
    s = 0x1F as String
    s = "a" + "b" + 1
    s = (0.1 + 0.2) as String
    s = None as String
    Float f = 1677721 as Float
    f = 1.0 / 3.0
    f = 1 + 2.5
    f = -(2.0 * 3)
    f = 0.0001 * 1.0
    used = 7 / 2 + 7 % 3 - (2 * -3)
    used = "12" as Int
    used = 2.9 as Int
    Bool b = False && F() == 1
    b = True || F() == 1
    b = !"" && 1
    b = 0.0 as Bool
    b = "x" as Bool
    If 1 + 1 == 2
        used = 5 as Int
    EndIf
    While False
        used += 1
    EndWhile
    Debug.Trace(s + f + b + used)
EndFunction
; Имя свойства в propset — не переменная: неиспользованная `damage` выбрасывается.
Function G(TrapHitBase h)
    Int damage
    h.damage = 5
EndFunction
"#;
    std::fs::write(src.join("ZzOpEdges.psc"), body).unwrap();
    let mut c = Compiler::for_game(data.parent().unwrap(), std::slice::from_ref(&src)).unwrap();
    c.output = dir.join("out");
    c.optimize = true;
    let run = c.run(&Target::File(src.join("ZzOpEdges.psc"))).unwrap();
    let theirs = std::fs::read(c.output.join("ZzOpEdges.pex")).unwrap_or_else(|_| panic!("{}
{}", run.stdout, run.stderr));
    let mut all = vec![src];
    all.extend(folders(&data));
    let lib = Library::new(&all);
    let ours = Pex::decode(&compile_with(&lib, "ZzOpEdges", &Stamp::default(), true).unwrap().encode()).unwrap();
    let theirs = Pex::decode(&theirs).unwrap();
    let ok = pex::same(&ours, &theirs);
    if !ok {
        for (x, y) in pex::parts(&ours, false).iter().zip(pex::parts(&theirs, false)) {
            if *x != y {
                eprintln!("{}
  наш {}
  их  {}", x.0, x.1, y.1);
            }
        }
    }
    // A float with an exponent after folding: the compiler's assembler cannot read it, so neither builds.
    let bad = "ScriptName ZzOpBad
Function Run()
    Float f = 16777217 as Float
EndFunction
";
    std::fs::write(dir.join("src").join("ZzOpBad.psc"), bad).unwrap();
    let run = c.run(&Target::File(dir.join("src").join("ZzOpBad.psc"))).unwrap();
    let lib = Library::new(&[dir.join("src")]);
    let ours = compile_with(&lib, "ZzOpBad", &Stamp::default(), true);
    let theirs = c.output.join("ZzOpBad.pex").exists();
    eprintln!("ZzOpBad: компилятор {:?}, мы {:?}", run.output.diagnostics.first().map(|d| &d.message), ours.as_ref().err());
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(ok);
    assert!(!theirs && ours.is_err());
}
