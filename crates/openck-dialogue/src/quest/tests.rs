use bytes::Bytes;
use openck_esp::{Field, FormId, Plugin, Record, RecordHeader, Sig};
use openck_plugins::{GlobalId, LoadEntry, PluginSet, Slot};

use crate::quest::story::{StoryManager, StoryProblem};
use crate::quest::views::{NodeKind, View};
use crate::quest::{Dialogue, Problem, check};

fn f(sig: &[u8; 4], data: &[u8]) -> Field {
    Field::new(Sig(*sig), data.to_vec())
}

fn id(sig: &[u8; 4], v: u32) -> Field {
    f(sig, &v.to_le_bytes())
}

fn rec(sig: &[u8; 4], id: u32, fields: Vec<Field>) -> Record {
    Record::new(RecordHeader::new(Sig(*sig), FormId(id)), fields)
}

fn set(build: impl FnOnce(&mut Plugin)) -> PluginSet {
    let mut b = Vec::new();
    rec(b"TES4", 0, vec![]).write(&mut b);
    let mut p = Plugin::parse(Bytes::from(b)).unwrap();
    build(&mut p);
    let e = LoadEntry {
        name: "A.esm".into(),
        master: true,
        light: false,
        masters: vec![],
        slot: Slot::Full(0),
    };
    PluginSet::from_plugins(vec![(e, p)]).unwrap()
}

#[test]
fn dialogue_links() {
    let s = set(|p| {
        p.insert_record(rec(
            b"QUST",
            0x800,
            vec![
                f(b"INDX", &[10, 0, 0, 0]),
                f(b"INDX", &[10, 0, 0, 0]),
                f(b"QOBJ", &[5, 0]),
                f(b"QSTA", &[9, 0, 0, 0, 0, 0, 0, 0]),
                id(b"ALST", 1),
                f(b"ALID", b"Hero\0"),
            ],
        ))
        .unwrap();
        p.insert_record(rec(b"DLBR", 0x801, vec![id(b"QNAM", 0x800), id(b"SNAM", 0x802)]))
            .unwrap();
        for (t, branch) in [(0x802, 0x801), (0x803, 0x801), (0x804, 0x801)] {
            p.insert_record(rec(
                b"DIAL",
                t,
                vec![id(b"BNAM", branch), id(b"QNAM", 0x800), f(b"SNAM", b"CUST")],
            ))
            .unwrap();
        }
        let info = |i, links: &[u32]| {
            let mut v = vec![f(b"TRDT", &[0; 24])];
            v.extend(links.iter().map(|l| id(b"TCLT", *l)));
            rec(b"INFO", i, v)
        };
        p.insert_info(FormId(0x802), info(0x810, &[0x803]), None).unwrap();
        p.insert_info(FormId(0x803), info(0x811, &[0x899]), None).unwrap();
        p.insert_info(FormId(0x804), info(0x812, &[]), None).unwrap();
    });
    let d = Dialogue::build(&s).unwrap();
    let g = GlobalId;
    assert_eq!(d.quests[&g(0x800)].alias(1).unwrap().name, "Hero");
    assert_eq!(d.next_topics(g(0x802)), [g(0x803)]);
    assert_eq!(d.reachable(g(0x801)), [g(0x802), g(0x803), g(0x899)]);
    let got: Vec<_> = check(&s, &d, None).unwrap().into_iter().map(|i| (i.form.0, i.problem)).collect();
    assert_eq!(
        got,
        [
            (0x800, Problem::DuplicateStage(10)),
            (0x800, Problem::ObjectiveAlias(5, 9)),
            (0x804, Problem::TopicUnreachable),
            (0x811, Problem::InfoLink(g(0x899))),
        ]
    );
}

#[test]
fn scene_actions() {
    let s = set(|p| {
        p.insert_record(rec(b"QUST", 0x800, vec![id(b"ALST", 3)])).unwrap();
        let mut v = vec![f(b"HNAM", b""), f(b"NEXT", b""), f(b"HNAM", b"")];
        v.extend([id(b"ALID", 3), id(b"LNAM", 0), id(b"DNAM", 0)]);
        v.extend([f(b"ANAM", &[2, 0]), id(b"ALID", 0xFFFF_FFFF), id(b"INAM", 1), id(b"SNAM", 0), id(b"ENAM", 0)]);
        v.extend([id(b"SNAM", 0x3F80_0000), f(b"ANAM", b"")]);
        v.extend([f(b"ANAM", &[0, 0]), id(b"ALID", 4), id(b"INAM", 2), id(b"SNAM", 0), id(b"ENAM", 1)]);
        v.extend([id(b"DATA", 0x900), f(b"ANAM", b""), id(b"PNAM", 0x800), id(b"INAM", 2)]);
        p.insert_record(rec(b"SCEN", 0x801, v)).unwrap();
    });
    let d = Dialogue::build(&s).unwrap();
    let sc = &d.scenes[&GlobalId(0x801)];
    assert_eq!((sc.phases, sc.actors.as_slice(), sc.actions.len()), (1, &[3][..], 2));
    let got: Vec<_> = check(&s, &d, Some(0)).unwrap().into_iter().map(|i| i.problem).collect();
    assert_eq!(
        got,
        [Problem::ActionActor(2, 4), Problem::ActionPhases(2), Problem::ActionTarget(2)]
    );
}

#[test]
fn story_order_and_loops() {
    let node = |i, parent, prev| rec(b"SMBN", i, vec![id(b"PNAM", parent), id(b"SNAM", prev)]);
    let s = set(|p| {
        for r in [
            node(0x800, 0, 0),
            node(0x801, 0x800, 0x802),
            node(0x802, 0x800, 0),
            node(0x803, 0x800, 0x801),
            node(0x810, 0x811, 0),
            node(0x811, 0x810, 0),
            node(0x812, 0x999, 0),
            node(0x820, 0x803, 0x821),
            node(0x821, 0x803, 0x820),
        ] {
            p.insert_record(r).unwrap();
        }
    });
    let sm = StoryManager::build(&s).unwrap();
    let g = GlobalId;
    assert_eq!(sm.roots, [g(0x800)]);
    assert_eq!(sm.nodes[&g(0x800)].children, [g(0x802), g(0x801), g(0x803)]);
    assert_eq!(sm.nodes[&g(0x803)].children.len(), 2);
    use StoryProblem::*;
    assert_eq!(
        sm.problems,
        [
            (g(0x810), ParentLoop),
            (g(0x811), ParentLoop),
            (g(0x812), NoParent),
            (g(0x820), SiblingLoop),
            (g(0x821), SiblingLoop),
        ]
    );
}

const XML: &str = "<Diagram Version=\"12\"><Nodes><Node Class=\"std:ShapeNode\" Id=\"0\" Version=\"1\">\
<Bounds>1.000000, 2.000000, 3.000000, 4.000000</Bounds><ToolTip>00013F2E , in use</ToolTip><Text>A &amp; B</Text>\
</Node><Node Class=\"std:TableNode\" Id=\"1\" Version=\"1\"><Bounds>5.0, 6.0, 7.0, 8.0</Bounds><ToolTip>00013F2B\
</ToolTip><Cells><Cell><Text>00013F2C</Text></Cell><Cell><Text>hi</Text></Cell></Cells><Caption>T</Caption></Node>\
</Nodes><Links><Link Class=\"std:DiagramLink\" Id=\"2\" Version=\"1\"><Origin Id=\"1\" ClassId=\"x\"/><Destination \
Id=\"0\" ClassId=\"x\"/><OriginRow>0</OriginRow></Link></Links></Diagram>";

#[test]
fn view_new() {
    let v = View::new();
    assert!(v.nodes.is_empty() && v.links.is_empty());
    assert_eq!(v.to_bytes(), crate::quest::views::EMPTY);
    assert!(v.to_bytes().ends_with(b"</Diagram>\r\n"));
}

#[test]
fn view_file() {
    let mut v = View::parse(XML.as_bytes()).unwrap();
    assert_eq!(v.nodes.len(), 2);
    assert_eq!((v.nodes[0].kind, v.nodes[0].title.as_str()), (NodeKind::Branch, "A & B"));
    assert_eq!(v.nodes[0].form, Some(0x13F2E));
    assert_eq!(v.nodes[1].rows, [(Some(0x13F2C), "hi".to_string())]);
    assert_eq!((v.links[0].from, v.links[0].to, v.links[0].from_row), (1, 0, 0));
    assert!(v.move_node(1, -10.5, 20.0).unwrap());
    assert_eq!(v.nodes[1].bounds, [-10.5, 20.0, 7.0, 8.0]);
    assert!(!v.move_node(9, 0.0, 0.0).unwrap());
    let back = XML.replace("5.0, 6.0, 7.0, 8.0", "-10.500000, 20.000000, 7.000000, 8.000000");
    assert_eq!(v.to_bytes(), back.as_bytes());
    // A truncated or non-UTF-8 file gives an error or fewer nodes, but no panic.
    for n in 0..XML.len() {
        let _ = View::parse(&XML.as_bytes()[..n]);
    }
    let cp1251 = XML.replace("hi", "zz").into_bytes().iter().map(|b| if *b == b'z' { 0xEF } else { *b }).collect::<Vec<_>>();
    assert_eq!(View::parse(&cp1251).unwrap().to_bytes(), cp1251);
}

#[test]
fn path_name() {
    assert_eq!(crate::quest::views::path(0x19A0C), "DialogueViews\\00019A0C.xml");
}

/// A view built from nothing reads back, moves with its frame and links, and the elements are those of the CK's files.
#[test]
fn a_view_is_built() {
    use super::views::{BranchKind, NewTopic, View};
    let mut v = View::new();
    let rows = [(0x801, "Да & нет <b>?</b>".to_string()), (0x802, "x".repeat(200))];
    let one = v.add_topic(&NewTopic { form: 0x803, name: "One", prompt: "Hello \"you\"", rows: &rows, at: [25.0, 25.0], width: 368.0 }).unwrap();
    let two = v.add_topic(&NewTopic { form: 0x804, name: "Two", prompt: "", rows: &rows[..1], at: [500.0, 25.0], width: 368.0 }).unwrap();
    let frame = v.add_branch(0x805, "Branch", BranchKind::of(1), [0.0; 4]).unwrap();
    v.fit(frame, &[one, two]).unwrap();
    v.add_link(one, 1, two).unwrap();
    let get = |v: &View, id: u32| v.nodes.iter().find(|n| n.id == id).unwrap().clone();
    let n = get(&v, one);
    assert_eq!((n.form, &n.title[..], n.rows.len(), n.heights.len()), (Some(0x803), "One: <b>Hello \"you\"</b>", 2, 2));
    assert_eq!(n.rows[0], (Some(0x801), rows[0].1.clone()));
    assert_eq!(n.bounds[3], n.caption + n.heights.iter().sum::<f32>());
    assert_eq!(get(&v, frame).bounds, [0.0, 0.0, 893.0, n.bounds[3] + 50.0]);
    assert_eq!((v.links.len(), v.links[0].from, v.links[0].to, v.links[0].from_row), (1, one, two, 1));
    // A topic pulls its frame, a frame takes its topics.
    v.place(two, 600.0, 25.0).unwrap();
    assert_eq!(get(&v, frame).bounds[2], 993.0);
    v.place(frame, 100.0, 50.0).unwrap();
    assert_eq!((get(&v, one).bounds[0], get(&v, two).bounds[0], get(&v, two).bounds[1]), (125.0, 700.0, 75.0));
    let s = String::from_utf8(v.to_bytes().to_vec()).unwrap();
    assert!(s.contains("<Point>493.000000, ") && s.contains("<Point>700.000000, "), "{s}");
    assert_eq!(View::parse(v.to_bytes()).unwrap(), v);
    v.remove(two).unwrap();
    assert_eq!((v.nodes.len(), v.links.len()), (2, 0));
}
