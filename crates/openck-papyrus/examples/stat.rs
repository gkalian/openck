//! Check all scripts of the installation: kinds of errors and examples.
use std::collections::BTreeMap;

fn main() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let lib = openck_papyrus::psc::Library::new(&[data.join("Scripts").join("Source"), data.join("Source").join("Scripts")]);
    let names = lib.names();
    let t = std::time::Instant::now();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut all: Vec<(String, openck_papyrus::psc::Error)> = std::thread::scope(|s| {
        let work = || {
            let mut v = Vec::new();
            while let Some(n) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                v.extend(openck_papyrus::psc::check(&lib, n).errors.into_iter().map(|e| (n.clone(), e)));
            }
            v
        };
        let hs: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    all.sort_by(|a, b| a.0.cmp(&b.0));
    println!("скриптов {}, ошибок {}, {:?}", names.len(), all.len(), t.elapsed());
    let mut by: BTreeMap<openck_papyrus::psc::Kind, Vec<String>> = BTreeMap::new();
    for (n, e) in &all {
        let s = lib.get(n).unwrap();
        by.entry(e.kind).or_default().push(format!("{}{n}({:?}): {}", if e.warning { "⚠ " } else { "" }, openck_papyrus::psc::line_col(&s.text, e.span.from), e.text));
    }
    for (k, v) in by {
        println!("== {k:?} {}", v.len());
        for x in v.iter().step_by((v.len() / 14).max(1)).take(14) {
            println!("  {x}");
        }
    }
}
