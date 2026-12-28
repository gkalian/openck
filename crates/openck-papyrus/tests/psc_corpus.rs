//! All sources of the installation: no false errors, the declarations are the same as in the PEX.
use std::path::Path;

use openck_data::DataFs;
use openck_papyrus::pex::{Pex, pex_path};
use openck_plugins::{LoadOrder, parse_ccc};
use openck_papyrus::psc::ast::{Auto, Function, TypeName};
use openck_papyrus::psc::{DefKind, Library, check, references};

fn library(data: &Path) -> Library {
    Library::new(&[data.join("Scripts").join("Source"), data.join("Source").join("Scripts")])
}

fn each<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        let work = || {
            let mut v = Vec::new();
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n {
                    return v;
                }
                v.push(f(i));
            }
        };
        let hs: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

#[test]
fn no_false_errors() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let lib = library(&data);
    // DynDOLOD scripts refer to PapyrusUtil and SkyUI, which the set does not have: they really will not build.
    let names: Vec<String> = lib.names().into_iter().filter(|n| !n.starts_with("sheson")).collect();
    let bad: Vec<String> = each(names.len(), |i| {
        let a = check(&lib, &names[i]);
        a.errors.into_iter().filter(|e| !e.warning).map(|e| format!("{}: {e}", names[i])).collect::<Vec<_>>()
    })
    .concat();
    eprintln!("скриптов {}, ошибок {}", names.len(), bad.len());
    assert!(names.len() > 14_000 && bad.is_empty(), "{bad:#?}");
}

fn ty(t: Option<&TypeName>) -> String {
    t.map_or("none".into(), |t| t.name.key() + if t.array { "[]" } else { "" })
}

fn sign(f: &Function) -> String {
    let p: Vec<String> = f.params.iter().map(|p| format!("{} {}", ty(Some(&p.ty)), p.name.key())).collect();
    format!("{} {}({}) {} {}", ty(f.ret.as_ref()), f.name.key(), p.join(", "), f.global, f.native)
}

/// Parent, properties, variables, states and function signatures as in the PEX built from the source.
#[test]
fn same_as_pex() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let lib = library(&data);
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[], &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let names = lib.names();
    let diff: Vec<Option<String>> = each(names.len(), |i| {
        let b = fs.read(&pex_path(&names[i])).unwrap()?;
        let p = Pex::decode(&b).unwrap();
        let o = &p.objects[0];
        let low = |id| p.text(id).to_lowercase();
        let mut pex: Vec<String> = vec![format!("extends {}", low(o.parent))];
        pex.extend(o.variables.iter().filter(|v| !p.text(v.name).starts_with("::")).map(|v| format!("var {} {}", low(v.ty), low(v.name))));
        pex.extend(o.properties.iter().map(|x| format!("prop {} {} {}", low(x.ty), low(x.name), x.flags)));
        for s in &o.states {
            // The compiler adds built-ins itself: GotoState and GetState to all, state events to scripts without a
            // parent.
            let root = low(o.parent).is_empty();
            let built = |n: &str| ["gotostate", "getstate"].contains(&n) || (root && ["onbeginstate", "onendstate"].contains(&n));
            let f = s.functions.iter().filter(|f| !(low(s.name).is_empty() && built(&low(f.0))));
            pex.extend(f.map(|(n, f)| {
                let a: Vec<String> = f.params.iter().map(|(n, t)| format!("{} {}", low(*t), low(*n))).collect();
                format!("{}: {} {}({}) {} {}", low(s.name), low(f.ret), low(*n), a.join(", "), f.flags & 1 != 0, f.flags & 2 != 0)
            }));
        }
        let src = lib.get(&names[i])?;
        let s = &src.script;
        let mut own = vec![format!("extends {}", s.parent.as_ref().map_or(String::new(), |p| p.key()))];
        own.extend(s.variables.iter().map(|v| format!("var {} {}", ty(Some(&v.ty)), v.name.key())));
        own.extend(s.properties.iter().map(|x| {
            let flags = match x.auto {
                Auto::Auto => 7,
                Auto::ReadOnly => 1,
                Auto::No => u8::from(x.get.is_some()) + 2 * u8::from(x.set.is_some()),
            };
            format!("prop {} {} {flags}", ty(Some(&x.ty)), x.name.key())
        }));
        own.extend(s.functions.iter().map(|f| format!(": {}", sign(f))));
        own.extend(s.states.iter().flat_map(|st| st.functions.iter().map(|f| format!("{}: {}", st.name.key(), sign(f)))));
        pex.sort();
        own.sort();
        Some(if pex == own {
            String::new()
        } else {
            let a: Vec<_> = own.iter().filter(|x| !pex.contains(x)).take(3).collect();
            let b: Vec<_> = pex.iter().filter(|x| !own.contains(x)).take(3).collect();
            format!("{}: только в PSC {a:?}, только в PEX {b:?}", names[i])
        })
    });
    let all: Vec<String> = diff.into_iter().flatten().collect();
    let bad: Vec<&String> = all.iter().filter(|d| !d.is_empty()).collect();
    eprintln!("с PEX {}, расходятся {}", all.len(), bad.len());
    bad.iter().step_by((bad.len() / 15).max(1)).for_each(|b| eprintln!("  {b}"));
    assert!(all.len() > 13_000 && bad.is_empty());
}

#[test]
fn definition_and_references() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut lib = library(&data);
    let text = b"Scriptname ZzGo extends ObjectReference\nActor Property Who Auto\nFunction Go(Int n)\n  Who.MoveTo(self)\n  Int k = n + 1\n  Go(k)\nEndFunction\n";
    lib.set_text("ZzGo", text.to_vec());
    let a = check(&lib, "zzgo");
    assert!(a.errors.is_empty(), "{:?}", a.errors);
    let at = |s: &str, k: usize| text.windows(s.len()).enumerate().filter(|w| w.1 == s.as_bytes()).nth(k).unwrap().0 as u32;
    let d = a.definition(at("MoveTo", 0) + 2).unwrap();
    assert_eq!((&*d.script, d.kind), ("objectreference", DefKind::Function));
    let home = lib.get("objectreference").unwrap();
    assert!(home.text[d.span.from as usize..d.span.to as usize].eq_ignore_ascii_case(b"moveto"));
    assert_eq!(a.definition(at("Who", 1)).unwrap().span.from, at("Who", 0));
    let k = a.definition(at("k)", 0)).unwrap().clone();
    assert_eq!((k.kind, k.span.from), (DefKind::Local, at("k = ", 0)));
    assert_eq!(references(&lib, &k).len(), 2);
    assert_eq!(a.definition(at("n + 1", 0)).unwrap().kind, DefKind::Param);
    assert!(a.definition(at("= n", 0)).is_none_or(|d| d.kind == DefKind::Local));
    // References to a native function across the whole set: each one is the word MoveTo.
    let t = std::time::Instant::now();
    let r = references(&lib, d);
    eprintln!("MoveTo: {} мест за {:?}", r.len(), t.elapsed());
    assert!(r.len() > 500 && r.iter().any(|x| x.0 == "zzgo"));
    for (n, s) in &r {
        let src = lib.get(n).unwrap();
        assert!(src.text[s.from as usize..s.to as usize].eq_ignore_ascii_case(b"moveto"), "{n}");
    }
}
