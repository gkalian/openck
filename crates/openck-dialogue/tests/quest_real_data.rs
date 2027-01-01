//! Quests and dialogues of the set: the checks find almost nothing in vanilla, so the links are understood correctly.

use std::collections::BTreeMap;

use openck_plugins::{LoadOrder, PluginSet, parse_ccc};
use openck_dialogue::quest::story::StoryManager;
use openck_dialogue::quest::views::{NodeKind, View};
use openck_dialogue::quest::{Dialogue, check};

fn load() -> Option<PluginSet> {
    let data = openck_testdata::data_dir()?;
    let ccc = std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = ["Dwarfsphere.esp", "legacyorsinium.esm"]
        .iter()
        .filter(|n| data.join(n).is_file())
        .map(|n| (n.to_string(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    Some(PluginSet::load(&data, &order).unwrap())
}

#[test]
fn dialogue_and_story() {
    let Some(set) = load() else { return };
    let d = Dialogue::build(&set).unwrap();
    eprintln!(
        "квестов {}, веток {}, тем {}, реплик {}, сцен {}, видов {}, пакетов {}",
        d.quests.len(),
        d.branches.len(),
        d.topics.len(),
        d.infos.len(),
        d.scenes.len(),
        d.views.len(),
        d.packages.len()
    );
    let actions: usize = d.scenes.values().map(|s| s.actions.len()).sum();
    let issues = check(&set, &d, None).unwrap();
    let mut by: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    for i in &issues {
        let name = format!("{:?}", i.problem);
        let name = name.split('(').next().unwrap().to_string();
        let e = by.entry(name).or_default();
        e.0 += 1;
        if e.1.len() < 3 {
            e.1.push(format!("{} {} {:?}", set.plugins[i.plugin].entry.name, i.form, i.problem));
        }
    }
    for (k, (n, ex)) in &by {
        eprintln!("{k}: {n} {ex:?}");
    }
    let mods = |name: &str| issues.iter().filter(|i| set.plugins[i.plugin].entry.name == name).count();
    eprintln!("действий сцен {actions}; Dwarfsphere {}, legacyorsinium {}", mods("Dwarfsphere.esp"), mods("legacyorsinium.esm"));
    let count = |k: &str| by.get(k).map_or(0, |x| x.0);
    // Shares: a rule that lies would fire on many records.
    assert!(count("InfoNoTopic") * 1000 < d.infos.len());
    assert!(count("SceneActor") * 100 < d.scenes.len());
    assert!(count("ActionActor") * 100 < actions);
    assert!(count("PackageCount") == 0 && count("PackageInput") * 100 < d.packages.len());
    assert!(count("TopicNoQuest") * 100 < d.topics.len());

    let sm = StoryManager::build(&set).unwrap();
    let placed: usize = sm.nodes.values().map(|n| n.children.len()).sum();
    eprintln!("Story Manager: узлов {}, корней {}, в дереве {placed}, {:?}", sm.nodes.len(), sm.roots.len(), sm.problems);
    assert_eq!(sm.roots.len(), 1);
    let hard = sm.problems.iter().filter(|p| p.1 != openck_dialogue::quest::story::StoryProblem::Ambiguous).count();
    eprintln!("кроме неоднозначных: {hard}");
    assert!(hard * 50 < sm.nodes.len());
}

/// Our view after a topic was dragged and saved in the CK (sample `2027-01-01-view`): it reads back, and our own move
/// of the same topic gives the frame the CK drew.
#[test]
fn a_block_moved_in_the_ck() {
    let Some(dir) = openck_testdata::ck_sample("2027-01-01-view") else { return };
    let b = std::fs::read(dir.join("ck.xml")).unwrap();
    let mut v = View::parse(&b).unwrap();
    assert_eq!(v.to_bytes(), b);
    let at = |v: &View, form: u32| v.nodes.iter().find(|n| n.form == Some(form)).map(|n| (n.id, n.bounds)).unwrap();
    let (topic, was) = at(&v, 0x01000807);
    let frame = at(&v, 0x01000802).1;
    assert_eq!((was[0], was[1]), (88.0, 312.0));
    v.place(topic, 25.0, 393.0).unwrap();
    assert_ne!(at(&v, 0x01000802).1, frame);
    v.place(topic, was[0], was[1]).unwrap();
    assert_eq!(at(&v, 0x01000802).1, frame);
}

#[test]
fn view_files() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let Ok(dir) = std::fs::read_dir(data.join("DialogueViews")) else { return };
    let (mut files, mut topics, mut branches, mut rows, mut no_form, mut links) = (0, 0, 0, 0, 0, 0);
    for e in dir {
        let p = e.unwrap().path();
        let b = std::fs::read(&p).unwrap();
        if b.is_empty() {
            assert!(View::parse(&b).is_err());
            continue;
        }
        let mut v = View::parse(&b).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        files += 1;
        assert_eq!(v.to_bytes(), b);
        assert_eq!(v.nodes.len(), b.windows(6).filter(|w| w == b"<Node ").count(), "{}", p.display());
        assert_eq!(v.links.len(), b.windows(6).filter(|w| w == b"<Link ").count(), "{}", p.display());
        for n in &v.nodes {
            topics += (n.kind == NodeKind::Topic) as usize;
            branches += (n.kind == NodeKind::Branch) as usize;
            rows += n.rows.len();
            no_form += n.form.is_none() as usize;
        }
        links += v.links.len();
        // Moving to the same place changes at most how the numbers are written.
        if let Some(n) = v.nodes.first().cloned() {
            assert!(v.move_node(n.id, n.bounds[0], n.bounds[1]).unwrap());
            assert!(v.to_bytes() == b, "{}", p.display());
        }
    }
    // A new CK view is the same file as the empty untouched views of Skyrim.esm.
    if let Ok(b) = std::fs::read(data.join("DialogueViews/000009FA.xml")) {
        assert_eq!(View::new().to_bytes(), b);
    }
    eprintln!("файлов {files}: тем {topics}, веток {branches}, реплик {rows}, связей {links}, узлов без FormID {no_form}");
}
