//! Export against files taken from the CK. The samples are `2026-11-30-user` in the
//! `OPENCK_CK_SAMPLES` folder; without it the test is skipped.

use std::collections::{HashMap, HashSet};

use openck_data::{DataFs, PluginStrings};
use openck_esp::{Plugin, Sig};
use openck_plugins::{LoadOrder, PluginSet};

fn compare(name: &str, ours: &[u8], ck: &[u8]) -> (usize, usize, usize) {
    let split = |b: &[u8]| -> Vec<String> {
        b.split(|c| *c == b'\n')
            .filter(|l| !l.is_empty())
            .map(|l| String::from_utf8_lossy(l).into_owned())
            .collect()
    };
    let (a, b) = (split(ours), split(ck));
    let (sa, sb): (HashSet<_>, HashSet<_>) = (a.iter().collect(), b.iter().collect());
    let lost: Vec<_> = b.iter().filter(|l| !sa.contains(l)).collect();
    let extra: Vec<_> = a.iter().filter(|l| !sb.contains(l)).collect();
    let same_place = a.iter().zip(&b).filter(|(x, y)| x == y).count();
    let first = a.iter().zip(&b).position(|(x, y)| x != y);
    eprintln!(
        "{name}: у нас {}, в CK {}, нет {}, лишних {}, на своих местах {same_place}, первое расхождение {first:?}, байт в байт {}",
        a.len(),
        b.len(),
        lost.len(),
        extra.len(),
        ours == ck
    );
    if let Some(i) = first {
        eprintln!("   мы {:?}\n   CK {:?}", a.get(i), b.get(i));
    }
    lost.iter().take(5).for_each(|l| eprintln!("   нет {l:?}"));
    extra.iter().take(5).for_each(|l| eprintln!("   лишняя {l:?}"));
    (b.len(), lost.len(), extra.len())
}

#[test]
fn like_ck() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let Some(dir) = openck_testdata::ck_sample("2026-11-30-user") else { return };
    let root = data.parent().unwrap();
    let all = LoadOrder::build(&data, &[("Dwarfsphere.esp".into(), true)], &[]).unwrap();
    let order = all.with_masters_of("Dwarfsphere.esp").unwrap();
    let list = order
        .entries
        .iter()
        .map(|e| {
            let path = match e.name.as_str() {
                "Dwarfsphere.esp" => dir.join("Dwarfsphere.land.esp"),
                n => data.join(n),
            };
            (e.clone(), Plugin::open(path).unwrap())
        })
        .collect();
    let set = PluginSet::from_plugins(list).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let tables: HashMap<usize, PluginStrings> = set
        .plugins
        .iter()
        .enumerate()
        .map(|(p, l)| (p, PluginStrings::load(&fs, &l.entry.name, "english").unwrap()))
        .collect();
    let look = |p: usize, r: Sig, f: Sig, id: u32| tables[&p].lookup(r.0, f.0, id).map(<[u8]>::to_vec);
    let d = openck_dialogue::quest::export::dialogue(&set, &look, |_| true).unwrap();
    let (n, lost, extra) = compare("реплики", &d, &std::fs::read(dir.join("dwarf.TXT")).unwrap());
    let q = openck_dialogue::quest::export::quests(&set, &look, |_| true).unwrap();
    let (m, qlost, qextra) = compare("журнал", &q, &std::fs::read(dir.join("quests.TXT")).unwrap());
    assert!((lost + extra) * 200 < n && (qlost + qextra) * 200 < m);
}
