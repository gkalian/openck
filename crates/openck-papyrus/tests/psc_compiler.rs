//! The same verdict as PapyrusCompiler on randomly corrupted sources. The seed is fixed: a rerun is reproducible.
#[path = "psc_common/mod.rs"]
mod common;

#[test]
fn same_verdict() {
    let Some(c) = common::duel(20_261_201, 500) else { return };
    let wrong: Vec<_> = c.iter().filter(|c| c.ours.is_empty() != c.theirs.is_empty()).collect();
    let bad = c.iter().filter(|c| !c.theirs.is_empty()).count();
    let line = c.iter().filter(|c| !c.ours.is_empty() && !c.theirs.is_empty() && c.ours[0] == *c.theirs.iter().min().unwrap()).count();
    eprintln!("скриптов {}, с ошибкой {bad}, вердикт другой {}, первая строка та же {line}", c.len(), wrong.len());
    wrong.iter().for_each(|w| eprintln!("  {}: {}", w.name, w.what));
    assert!(c.len() >= 400 && bad > 300 && bad < c.len());
    assert!(wrong.len() * 100 <= c.len() && line * 10 >= bad * 9);
}
