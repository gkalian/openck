//! The installation's PapyrusCompiler: errors of test scripts, the resulting PEX, recompiling vanilla.
//! Everything is written into a temporary folder, Data is not touched.

use std::path::{Path, PathBuf};

use openck_data::DataFs;
use openck_papyrus::*;
use openck_papyrus::pex::Pex;
use openck_plugins::{LoadOrder, parse_ccc};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("openck-papyrus-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn compiler(root: &Path, imports: &[PathBuf], out: &Path) -> Compiler {
    let mut c = Compiler::for_game(root, imports).unwrap();
    c.output = out.to_path_buf();
    c
}

const GOOD: &str = "Scriptname OckGood extends ObjectReference

Int Property Count = 3 Auto

Event OnActivate(ObjectReference akActionRef)
\tCount += 1
\tDebug.Trace(\"activated \" + Count)
EndEvent
";

const TYPES: &str = "Scriptname OckTypes extends ObjectReference

Event OnActivate(ObjectReference akActionRef)
\tInt x = \"text\"
\tActor a = akActionRef
\tNoSuchType b
\takActionRef.NoSuchFunction()
\tundefinedVar = 5
EndEvent
";

#[test]
fn compile_cases() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let base = temp("cases");
    // Cyrillic in the path: the compiler writes in the console code page.
    let src = base.join("исходники мода");
    let out = base.join("out");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("OckGood.psc"), GOOD).unwrap();
    std::fs::write(src.join("OckTypes.psc"), TYPES).unwrap();
    std::fs::write(
        src.join("OckParent.psc"),
        "Scriptname OckParent extends NoSuchParentScript\n",
    )
    .unwrap();
    let c = compiler(root, std::slice::from_ref(&src), &out);

    let r = c.run(&Target::File(src.join("OckGood.psc"))).unwrap();
    eprintln!("OckGood: {:?}, {:?}", r.exit_code, r.elapsed);
    assert!(r.ok(), "{}\n{}", r.stdout, r.stderr);
    assert_eq!(r.output.succeeded, ["OckGood"]);
    let pex = Pex::decode(&std::fs::read(out.join("OckGood.pex")).unwrap()).unwrap();
    let info = openck_papyrus::pex::ScriptInfo::from_pex(&pex).unwrap();
    assert_eq!(info.parent.as_deref(), Some("ObjectReference"));
    let p = info.property("Count").unwrap();
    assert!(p.auto && p.ty.eq_ignore_ascii_case("int"));
    eprintln!(
        "  PEX: исходник {:?}, пользователь {:?}, компьютер {:?}",
        String::from_utf8_lossy(&pex.source),
        String::from_utf8_lossy(&pex.user).len(),
        String::from_utf8_lossy(&pex.machine).len()
    );

    let r = c.run(&Target::Name("OckTypes".into())).unwrap();
    assert_eq!(r.exit_code, Some(-1));
    assert!(!r.ok());
    let d = r.output.for_script("OckTypes");
    for x in &d {
        eprintln!(
            "  {}({},{}) {:?}: {}",
            x.script().unwrap(),
            x.line,
            x.column,
            x.kind,
            x.message
        );
    }
    let kinds: Vec<(u32, Kind)> = d.iter().map(|x| (x.line, x.kind)).collect();
    assert_eq!(
        kinds,
        [
            (4, Kind::TypeMismatch),
            (5, Kind::TypeMismatch),
            (6, Kind::UnknownType),
            (7, Kind::UnknownMember),
            (8, Kind::UndefinedVariable),
            (8, Kind::TypeMismatch),
        ]
    );
    assert!(
        d[0].file.as_deref().unwrap().contains("исходники мода"),
        "путь с кириллицей: {:?}",
        d[0].file
    );
    assert_eq!(r.output.failed, ["OckTypes"]);

    let r = c.run(&Target::Folder(src.clone())).unwrap();
    assert_eq!(r.output.totals, Some((3, 1, 2)));
    let parent = r.output.for_script("OckParent");
    assert_eq!(parent.len(), 1);
    assert!(parent[0].whole_file() && parent[0].kind == Kind::MissingScript);
    assert!(r.output.other.is_empty(), "{:?}", r.output.other);
    let _ = std::fs::remove_dir_all(&base);
}

/// A sample of vanilla scripts: compile with `-all` and compare with the PEX from the archives, ignoring
/// time, user, computer and source path.
#[test]
fn recompile_vanilla() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(&["Skyrim.esm"])
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();

    let vanilla = data.join("Source").join("Scripts");
    let mut all: Vec<PathBuf> = std::fs::read_dir(&vanilla)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("psc")))
        .collect();
    all.sort();
    let step = (all.len() / 300).max(1);
    let sample: Vec<&PathBuf> = all.iter().step_by(step).collect();

    let base = temp("vanilla");
    let src = base.join("src");
    let out = base.join("out");
    std::fs::create_dir_all(&src).unwrap();
    // The SKSE source (Data\Scripts\Source) overrides the vanilla one, as in import.
    let skse = data.join("Scripts").join("Source");
    let mut from_skse = 0;
    for p in &sample {
        let name = p.file_name().unwrap();
        let s = if skse.join(name).is_file() {
            from_skse += 1;
            skse.join(name)
        } else {
            p.to_path_buf()
        };
        std::fs::copy(s, src.join(name)).unwrap();
    }
    eprintln!("из них исходников SKSE: {from_skse}");
    let c = compiler(root, &[], &out);
    let r = c.run(&Target::Folder(src.clone())).unwrap();
    eprintln!(
        "ванильных .psc {}, взято {}; {:?} за {:?}",
        all.len(),
        sample.len(),
        r.output.totals,
        r.elapsed
    );
    for d in r.output.diagnostics.iter().take(10) {
        eprintln!("  {:?}: {}", d.script(), d.message);
    }

    let norm = |mut p: Pex| {
        p.compiled = 0;
        p.user.clear();
        p.machine.clear();
        p.source.clear();
        if let Some(d) = &mut p.debug {
            d.modified = 0;
        }
        p.canonicalize();
        p
    };
    // Papyrus names are case-insensitive: SKSE PEX files are built from files with lowercase names.
    let lower = |mut p: Pex| {
        for s in &mut p.strings {
            s.make_ascii_lowercase();
        }
        p.canonicalize();
        p
    };
    let (mut same, mut same_case, mut differ, mut no_vanilla) = (0, 0, 0, 0);
    let mut examples = Vec::new();
    for p in &sample {
        let stem = p.file_stem().unwrap().to_string_lossy().to_string();
        let Ok(ours) = std::fs::read(out.join(format!("{stem}.pex"))) else {
            continue;
        };
        let Some(theirs) = fs.read(&openck_papyrus::pex::pex_path(&stem)).unwrap() else {
            no_vanilla += 1;
            continue;
        };
        let a = norm(Pex::decode(&ours).unwrap());
        let b = norm(Pex::decode(&theirs).unwrap());
        if a == b {
            same += 1;
        } else if lower(a.clone()) == lower(b.clone()) {
            same_case += 1;
        } else {
            differ += 1;
            if examples.len() < 20 {
                let mut sa = a.strings.clone();
                let mut sb = b.strings.clone();
                sa.sort();
                sb.sort();
                let what = if a.strings != b.strings && sa == sb {
                    "таблица строк: тот же набор, другой порядок".to_string()
                } else if a.strings != b.strings {
                    let only = |x: &[Vec<u8>], y: &[Vec<u8>]| -> Vec<String> {
                        x.iter()
                            .filter(|s| !y.contains(s))
                            .take(3)
                            .map(|s| String::from_utf8_lossy(s).into_owned())
                            .collect()
                    };
                    format!(
                        "таблица строк: у нас +{:?}, в архиве +{:?}",
                        only(&sa, &sb),
                        only(&sb, &sa)
                    )
                } else if a.debug != b.debug {
                    "отладка (строки исходника)".to_string()
                } else {
                    explain(&a, &b)
                };
                let from = fs
                    .source(&openck_papyrus::pex::pex_path(&stem))
                    .map(|s| fs.describe(s).to_string())
                    .unwrap_or_default();
                examples.push(format!("{stem} ({from}): {what}"));
            }
        }
    }
    eprintln!(
        "совпали {same}, без учёта регистра {same_case}, отличаются {differ}, PEX в архивах нет {no_vanilla}"
    );
    for e in &examples {
        eprintln!("  {e}");
    }
    let (n, ok, _) = r.output.totals.unwrap();
    assert_eq!((n as usize, ok as usize), (sample.len(), sample.len()));
    assert_eq!(differ, 0);
    let _ = std::fs::remove_dir_all(&base);
}

/// Where two PEX files with the same string table diverge.
fn explain(a: &Pex, b: &Pex) -> String {
    let (x, y) = (&a.objects[0], &b.objects[0]);
    let t = |id| a.text(id);
    if (x.name, x.parent, x.doc, x.user_flags, x.auto_state)
        != (y.name, y.parent, y.doc, y.user_flags, y.auto_state)
    {
        return "шапка объекта".into();
    }
    if x.variables != y.variables {
        let mut sa: Vec<_> = x.variables.iter().map(|v| format!("{v:?}")).collect();
        let mut sb: Vec<_> = y.variables.iter().map(|v| format!("{v:?}")).collect();
        sa.sort();
        sb.sort();
        return format!(
            "переменные{}",
            if sa == sb {
                ": только порядок"
            } else {
                ""
            }
        );
    }
    if x.properties != y.properties {
        for (p, q) in x.properties.iter().zip(&y.properties) {
            if p != q {
                return format!("свойство {}: {p:?} / {q:?}", t(p.name))
                    .chars()
                    .take(400)
                    .collect();
            }
        }
        return "свойства: число".into();
    }
    for (s, r) in x.states.iter().zip(&y.states) {
        if s.functions.len() != r.functions.len() {
            return format!(
                "состояние {}: функций {} / {}",
                t(s.name),
                s.functions.len(),
                r.functions.len()
            );
        }
        for ((n, f), (m, g)) in s.functions.iter().zip(&r.functions) {
            if n != m {
                return format!(
                    "состояние {}: порядок функций ({} / {})",
                    t(s.name),
                    t(*n),
                    t(*m)
                );
            }
            if f != g {
                if f.locals != g.locals {
                    return format!(
                        "{}: локальные {:?} / {:?}",
                        t(*n),
                        f.locals.iter().map(|l| t(l.0)).collect::<Vec<_>>(),
                        g.locals.iter().map(|l| t(l.0)).collect::<Vec<_>>()
                    );
                }
                if f.code.len() != g.code.len() {
                    return format!("{}: инструкций {} / {}", t(*n), f.code.len(), g.code.len());
                }
                for (k, (i, j)) in f.code.iter().zip(&g.code).enumerate() {
                    if i != j {
                        return format!("{}: инструкция {k}: {i:?} / {j:?}", t(*n));
                    }
                }
                return format!("{}: прочее", t(*n));
            }
        }
    }
    if x.states.len() != y.states.len() {
        return "число состояний".into();
    }
    if a.user_flags != b.user_flags {
        return format!(
            "пользовательские флаги {:?} / {:?}",
            a.user_flags, b.user_flags
        );
    }
    if x.size != y.size {
        return format!("размер объекта {} / {}", x.size, y.size);
    }
    format!(
        "шапка: {} {} {} / {} {} {}",
        a.major, a.minor, a.has_debug, b.major, b.minor, b.has_debug
    )
}
