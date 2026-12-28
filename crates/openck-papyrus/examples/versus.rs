//! Our PEX against finished ones: `versus [name]`, over the set or in detail for one script. `ZZ_PEX` is a folder of
//! finished PEX instead of archives, `ZZ_SRC` an extra source folder (first), `ZZ_OP` builds with `-op`.
#[path = "../tests/psc_pex/mod.rs"]
mod pex;

use openck_papyrus::pex::{Pex, pex_path};

fn main() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = openck_plugins::LoadOrder::build(&data, &[], &openck_plugins::parse_ccc(&ccc)).unwrap();
    let (fs, _) = openck_data::DataFs::for_game(root, &order).unwrap();
    let one = std::env::args().nth(1);
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("ZZ_SRC").map(Into::into).into_iter().collect();
    dirs.extend([data.join("Scripts").join("Source"), data.join("Source").join("Scripts")]);
    let lib = openck_papyrus::psc::Library::new(&dirs);
    let optimize = std::env::var_os("ZZ_OP").is_some();
    let names = one.clone().map_or_else(|| lib.names(), |n| vec![n]);
    let t = std::time::Instant::now();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut v: Vec<(String, bool, String)> = Vec::new();
        while let Some(n) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            if n.starts_with("sheson") {
                continue;
            }
            let fresh = std::env::var_os("ZZ_PEX").map(|d| std::path::PathBuf::from(d).join(format!("{n}.pex")));
            let Some(b) = (match fresh { Some(f) => std::fs::read(f).ok(), None => fs.read(&pex_path(n)).unwrap() }) else { continue };
            let theirs = Pex::decode(&b).unwrap();
            let ours = match openck_papyrus::psc::compile_with(&lib, n, &openck_papyrus::psc::Stamp::default(), optimize) {
                Ok(p) => Pex::decode(&p.encode()).unwrap(),
                Err(e) => {
                    v.push((n.clone(), false, format!("не собран: {e:?}")));
                    continue;
                }
            };
            let same = pex::same(&ours, &theirs);
            let (a, b) = (pex::parts(&ours, false), pex::parts(&theirs, false));
            let mut d = String::new();
            for x in &a {
                match b.iter().find(|y| y.0 == x.0) {
                    None => d.push_str(&format!("лишнее {}\n", x.0)),
                    Some(y) if y.1 != x.1 => {
                        let diff = x.1.lines().zip(y.1.lines()).find(|(p, q)| p != q);
                        let (p, q) = diff.unwrap_or(("короче", "длиннее"));
                        d.push_str(&format!("{}: наш {p}\n     их {q}\n", x.0));
                    }
                    _ => {}
                }
            }
            b.iter().filter(|y| !a.iter().any(|x| x.0 == y.0)).for_each(|y| d.push_str(&format!("нет {}\n", y.0)));
            if d.is_empty() && !same {
                let (a, b) = (pex::parts(&ours, true), pex::parts(&theirs, true));
                if let Some((x, y)) = a.iter().zip(&b).find(|(x, y)| x.1 != y.1 && !y.1.contains("    [0]"))
                    && let Some((p, q)) = x.1.lines().zip(y.1.lines()).find(|(p, q)| p != q)
                {
                    d = format!("СТРОКИ {}: наш {p} их {q}\n", x.0);
                }
            }
            v.push((n.clone(), same, d));
        }
        v
    };
    let mut all: Vec<_> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    all.sort();
    let same = all.iter().filter(|x| x.1).count();
    let lines = all.iter().filter(|x| !x.1 && x.2.starts_with("СТРОКИ")).count();
    println!("скриптов {}, совпали {same}, только строки отладки {lines}, {:?}", all.len(), t.elapsed());
    let bad: Vec<_> = all.iter().filter(|x| !x.1).collect();
    if let Some(d) = std::env::var_os("ZZ_COPY") {
        for x in &bad {
            let s = lib.get(&x.0).unwrap();
            std::fs::write(std::path::PathBuf::from(&d).join(s.path.file_name().unwrap()), &s.text).unwrap();
        }
    }
    let show = if one.is_some() { 1000 } else { 25 };
    for x in bad.iter().step_by((bad.len() / show).max(1)).take(show) {
        let text: Vec<&str> = x.2.lines().take(if one.is_some() { 60 } else { 2 }).collect();
        println!("-- {}\n   {}", x.0, text.join("\n   "));
    }
}
