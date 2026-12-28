//! Editing the graph and animations of real files: reads back, everything else unchanged.
use openck_data::bsa::Archive;
use openck_mesh::hkx::anim::Animation;
use openck_mesh::hkx::fields::{self, Kind, Value};
use openck_mesh::hkx::graph::{Graph, Kind as Node};
use openck_mesh::hkx::{Hkx, animations};

fn each(archive: &str, mut f: impl FnMut(&str, Vec<u8>)) {
    let Some(data) = openck_testdata::data_dir() else { return };
    let a = Archive::open(data.join(archive)).unwrap();
    for i in 0..a.files.len() {
        let n = String::from_utf8_lossy(&a.path_of(i)).to_lowercase();
        if n.ends_with(".hkx") {
            f(&n, a.read(i).unwrap());
        }
    }
}

/// Writing each field with its own value does not change the file.
#[test]
fn same_values() {
    let (mut files, mut sets) = (0, 0);
    each("Skyrim - Animations.bsa", |n, b| {
        if !n.contains("behaviors") || files > 60 {
            return;
        }
        let Ok(mut h) = Hkx::parse(&b) else { return };
        files += 1;
        for o in h.objects() {
            for f in fields::of(&o.class).into_iter().flatten().filter(|f| f.kind != Kind::Rows) {
                let v = h.field((o.section, o.at), f.name).unwrap();
                let empty = matches!(&v, Value::Text(t) if t.is_empty()) || matches!(&v, Value::Float(x) if !x.is_finite()) || matches!(&v, Value::Vec4(x) if x.iter().any(|x| !x.is_finite()));
                if !empty {
                    h.set_field((o.section, o.at), f.name, &v).unwrap();
                    sets += 1;
                }
            }
        }
        let (again, old) = (Hkx::parse(&h.to_bytes()).unwrap(), Hkx::parse(&b).unwrap());
        assert_eq!(Graph::read(&again).unwrap(), Graph::read(&old).unwrap(), "{n}");
        assert!(again.sections.iter().zip(&old.sections).all(|(a, b)| a.data == b.data), "{n}: данные");
    });
    eprintln!("файлов {files}, записей полей {sets}");
    assert!(files == 0 || sets > 10_000);
}

#[test]
fn graph() {
    let mut done = 0;
    each("Skyrim - Animations.bsa", |n, b| {
        if !n.ends_with("actors\\character\\behaviors\\0_master.hkx") && !n.ends_with("actors/character/behaviors/0_master.hkx") {
            return;
        }
        let mut h = Hkx::parse(&b).unwrap();
        let g = Graph::read(&h).unwrap().unwrap();
        let list = h.objects();
        let place = |id: usize| (list[id].section, list[id].at);
        // A state machine whose state has a transition.
        let (m, states) = g.nodes.values().find_map(|n| match &n.kind {
            Node::Machine { states, .. } if states.iter().any(|s| !s.transitions.is_empty()) => Some((n.id, states)),
            _ => None,
        }).unwrap();
        let s = states.iter().position(|s| !s.transitions.is_empty()).unwrap();
        let generator = place(states[s].generator.unwrap());
        let event = h.add_event("OpenCKTest").unwrap();
        assert_eq!((event, h.add_event("OpenCKTest").unwrap()), (g.events.len(), event));
        let (new, id) = h.add_state(place(m), s, "Новое", generator).unwrap();
        let Value::Ref(Some(sample)) = h.field(place(states[s].object), "transitions").unwrap() else { panic!() };
        h.add_transition(place(states[s].object), (sample, 0), event, id).unwrap();
        h.add_transition(new, (sample, 0), event, states[s].id).unwrap();
        let clip = g.nodes.values().find(|n| matches!(n.kind, Node::Clip { .. })).unwrap();
        h.set_field(place(clip.id), "playbackSpeed", &Value::Float(1.75)).unwrap();
        h.set_field(place(clip.id), "name", &Value::Text("Клип с длинным именем".into())).unwrap();
        let g2 = Graph::read(&Hkx::parse(&h.to_bytes()).unwrap()).unwrap().unwrap();
        assert!(g2.check().is_empty(), "{:?}", g2.check());
        assert_eq!(g2.events.len(), g.events.len() + 1);
        assert_eq!(g2.on_event("OpenCKTest").len(), 2);
        assert_eq!(g2.nodes[&clip.id].name, "Клип с длинным именем");
        assert!(matches!(g2.nodes[&clip.id].kind, Node::Clip { speed: 1.75, .. }));
        let Node::Machine { states: st, .. } = &g2.nodes[&m].kind else { panic!() };
        assert_eq!((st.len(), &st.last().unwrap().name[..], st.last().unwrap().transitions.len()), (states.len() + 1, "Новое", 1));
        assert_eq!(st[s].transitions.len(), states[s].transitions.len() + 1);
        assert_eq!(st[s].transitions[..states[s].transitions.len()], states[s].transitions[..]);
        // Other nodes did not change.
        for (i, n) in g.nodes.iter().filter(|(i, n)| **i != clip.id && **i != m && n.class != "hkbStateMachineTransitionInfoArray") {
            assert_eq!(g2.nodes[i].kind, n.kind, "{}", n.name);
        }
        // Invalid input.
        for (f, v) in [("playbackSpeed", Value::Float(f32::NAN)), ("playbackSpeed", Value::Int(1)), ("mode", Value::Int(300)), ("triggers", Value::Ref(Some((2, 7)))), ("нет", Value::Int(0)), ("name", Value::Text("а\0".into()))] {
            assert!(h.set_field(place(clip.id), f, &v).is_err(), "{f}");
        }
        done += 1;
    });
    if openck_testdata::data_dir().is_some() {
        assert_eq!(done, 1);
    }
}

/// An animation sampled by frames and rebuilt gives the same poses.
#[test]
fn rewrite_animations() {
    let (mut seen, mut done, mut long) = (0, 0, 0);
    let (mut pos, mut rot, mut float) = (0.0f32, 0.0f32, 0.0f32);
    each("Skyrim - Animations.bsa", |n, b| {
        seen += 1;
        if seen % 12 != 0 {
            return;
        }
        let Ok(mut h) = Hkx::parse(&b) else { return };
        let Some(o) = h.objects().into_iter().find(|o| o.class == "hkaSplineCompressedAnimation") else { return };
        let Some(a) = animations(&h).into_iter().flatten().next() else { return };
        if a.frames < 2 {
            return;
        }
        let frames: Vec<_> = (0..a.frames).map(|i| a.sample(i as f32 * a.frame_duration)).collect();
        h.set_animation((o.section, o.at), &frames, a.frame_duration).unwrap();
        let again = Hkx::parse(&h.to_bytes()).unwrap();
        let x: Animation = animations(&again).unwrap().remove(0);
        assert_eq!((x.unread(), x.frames, x.tracks, &x.annotations), (0, a.frames, a.tracks, &a.annotations), "{n}");
        long += usize::from(x.blocks() > 1);
        for (i, f) in frames.iter().enumerate() {
            let t = i as f32 * a.frame_duration;
            for (p, q) in f.iter().zip(x.sample(t)) {
                let size = p.pos.iter().map(|x| x.abs()).fold(1.0, f32::max);
                pos = pos.max((0..3).map(|k| (p.pos[k] - q.pos[k]).abs()).fold(0.0, f32::max) / size);
                let d: f32 = p.rot.iter().zip(&q.rot).map(|(a, b)| a * b).sum::<f32>().abs().min(1.0);
                rot = rot.max((2.0f32 * (1.0f32 - d * d).max(0.0).sqrt()).to_degrees());
            }
            for (p, q) in a.sample_floats(t).iter().zip(x.sample_floats(t)) {
                float = float.max((p - q).abs());
            }
        }
        done += 1;
    });
    eprintln!("анимаций {done}, из нескольких блоков {long}; наибольшая ошибка: перенос {pos:.5} (доля), поворот {rot:.4}°, числа {float:.5}");
    if openck_testdata::data_dir().is_some() {
        assert!(done > 300 && long > 5 && pos < 0.01 && rot < 0.15);
    }
}
