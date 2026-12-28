//! Comparison with PapyrusCompiler on corrupted scripts: `duel [seed] [count]`.
#[path = "../tests/psc_common/mod.rs"]
mod common;

fn main() {
    let a: Vec<u64> = std::env::args().skip(1).filter_map(|x| x.parse().ok()).collect();
    let Some(c) = common::duel(*a.first().unwrap_or(&1), *a.get(1).unwrap_or(&300) as usize) else { return };
    let same = c.iter().filter(|c| c.ours.is_empty() == c.theirs.is_empty()).count();
    let bad = c.iter().filter(|c| !c.theirs.is_empty()).count();
    let line = c.iter().filter(|c| !c.ours.is_empty() && !c.theirs.is_empty() && c.ours[0] == *c.theirs.iter().min().unwrap()).count();
    println!("скриптов {}, вердикт тот же {same}; с ошибкой по компилятору {bad}, первая строка та же {line}", c.len());
    for x in &c {
        if x.ours.is_empty() != x.theirs.is_empty() {
            println!("{} {}: {}", if x.ours.is_empty() { "ПРОПУСК" } else { "ЛОЖНАЯ" }, x.name, x.what);
        }
    }
    for x in c.iter().filter(|c| !c.ours.is_empty() && !c.theirs.is_empty() && c.ours[0] != *c.theirs.iter().min().unwrap()).take(12) {
        println!("строка {:?} / {:?} {}: {}", x.ours, x.theirs, x.name, x.what);
    }
}
