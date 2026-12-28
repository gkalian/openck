//! Behavior graphs of all archives: state, event and variable numbers lead to the right places, the files exist.
use std::collections::{BTreeMap, HashSet};

use openck_data::bsa::Archive;
use openck_mesh::hkx::Hkx;
use openck_mesh::hkx::graph::{Graph, Kind, Problem};

#[test]
fn behaviors() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut files: HashSet<String> = HashSet::new();
    let mut graphs = Vec::new();
    for e in std::fs::read_dir(&data).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("bsa")) {
            let a = Archive::open(e.path()).unwrap();
            for i in 0..a.files.len() {
                let n = String::from_utf8_lossy(&a.path_of(i)).to_lowercase().replace(char::from(92), "/");
                if !n.ends_with(".hkx") {
                    continue;
                }
                if let Ok(h) = Hkx::parse(&a.read(i).unwrap())
                    && let Some(g) = Graph::read(&h).unwrap()
                {
                    graphs.push((n.clone(), g));
                }
                files.insert(n);
            }
        }
    }
    let (mut machines, mut states, mut moves, mut clips, mut triggers, mut bound) = (0, 0, 0, 0, 0, 0);
    let (mut found, mut lost, mut roots, mut named) = (0, 0, 0, 0);
    let (mut seen, mut all) = (0, 0);
    let mut why: BTreeMap<String, usize> = BTreeMap::new();
    let mut example: BTreeMap<String, String> = BTreeMap::new();
    for (n, g) in &graphs {
        roots += usize::from(g.root.is_some_and(|r| !matches!(g.nodes[&r].kind, Kind::Other) || !g.nodes[&r].name.is_empty()));
        all += g.nodes.len();
        // The root, the graph data and the file's table are not visible from the tree root: they are above it.
        seen += g.reachable().len();
        let root = n.rsplit_once("/behaviors").map_or("", |x| x.0);
        for x in g.nodes.values() {
            bound += x.bound.len();
            match &x.kind {
                Kind::Machine { states: s, wildcard, .. } => {
                    machines += 1;
                    states += s.len();
                    named += s.iter().filter(|s| !s.name.is_empty()).count();
                    moves += wildcard.len() + s.iter().map(|s| s.transitions.len()).sum::<usize>();
                }
                Kind::Clip { animation, triggers: t, speed, .. } => {
                    clips += 1;
                    triggers += t.len();
                    assert!(speed.is_finite() && t.iter().all(|t| t.time.is_finite()), "{n}: {}", x.name);
                    let p = format!("{root}/{}", animation.to_lowercase().replace(char::from(92), "/"));
                    if files.contains(&p) { found += 1 } else { lost += 1 }
                }
                _ => {}
            }
        }
        for p in g.check() {
            let k = format!("{p:?}").split([' ', '{']).next().unwrap().to_string();
            example.entry(k.clone()).or_insert(format!("{n}: {p:?}"));
            *why.entry(k).or_default() += 1;
        }
    }
    eprintln!("графов {}, корень понятен у {roots}; автоматов {machines}, состояний {states} (с именем {named}), переходов {moves}", graphs.len());
    eprintln!("клипов {clips}, событий клипов {triggers}, привязок переменных {bound}; файлов анимаций найдено {found}, нет {lost}; достижимо {seen} из {all}");
    eprintln!("замечания {why:?}\n{example:#?}");
    assert!(graphs.len() > 400 && roots + 5 >= graphs.len() && machines > 3000 && named * 100 > states * 99);
    assert!(seen * 100 > all * 85 && found * 10 > lost * 8);
    let of = |k: &str| why.get(k).copied().unwrap_or(0);
    assert!(of("NoEvent") == 0 && of("NoVariable") == 0);
    assert!((of("NoStart") + of("NoState")) * 50 < machines);

    // The character's jump event changes the state.
    let (_, g) = graphs.iter().find(|(n, _)| n.ends_with("actors/character/behaviors/0_master.hkx")).unwrap();
    assert!(!g.on_event("JumpStandingStart").is_empty() && g.on_event("нет такого").is_empty());
    assert!(g.animations().len() > 100);
    // Corruption is caught.
    let mut bad = g.clone();
    let m = bad.nodes.values_mut().find(|n| matches!(&n.kind, Kind::Machine { states, .. } if states.len() > 1 && n.bound.is_empty())).unwrap();
    if let Kind::Machine { start, .. } = &mut m.kind {
        *start = 987_654;
    }
    assert!(bad.check().iter().any(|p| matches!(p, Problem::NoStart { start: 987_654, .. })));
}
