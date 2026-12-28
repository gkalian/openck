//! Animation of all game models: blocks parse to the last byte, references point to blocks of the right kind, node
//! names
//! are in the model.
use std::collections::{BTreeMap, HashSet};

use openck_data::bsa::Archive;
use openck_mesh::nif::animation::*;
use openck_mesh::nif::{BS_VERSION_SSE, Nif};

#[derive(Default)]
struct Out {
    models: usize,
    parsed: BTreeMap<String, usize>,
    errors: BTreeMap<String, String>,
    unknown: BTreeMap<String, usize>,
    links: [usize; 2],
    order: [usize; 2],
    names: [usize; 2],
    quats: [usize; 2],
    spans: [usize; 2],
    values: [usize; 3],
    bad: Vec<String>,
}

fn times<const N: usize>(k: &Keys<N>, o: &mut Out) {
    for w in k.keys.windows(2) {
        o.order[1] += 1;
        o.order[0] += usize::from(w[0].time <= w[1].time);
    }
}

#[test]
fn all_models() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut o = Out::default();
    for name in ["Skyrim - Meshes0.bsa", "Skyrim - Meshes1.bsa", "Dwarfsphere.bsa", "legacyorsinium.bsa"] {
        let Ok(a) = Archive::open(data.join(name)) else { continue };
        for i in 0..a.files.len() {
            let path = String::from_utf8_lossy(&a.path_of(i)).into_owned();
            if !path.ends_with(".nif") {
                continue;
            }
            match Nif::parse(&a.read(i).unwrap()) {
                Ok(f) if f.header.bs_version == BS_VERSION_SSE => model(&f, &path, &mut o),
                _ => {}
            }
        }
    }
    let total: usize = o.parsed.values().sum();
    eprintln!("моделей {}, блоков анимации {total}, ошибок {}: {:?}", o.models, o.errors.len(), o.errors);
    eprintln!("не разбираются: {:?}", o.unknown);
    eprintln!("ссылки верного вида {} из {}; ключи по времени {} из {}; узлы последовательностей в модели {} из {}", o.links[0], o.links[1], o.order[0], o.order[1], o.names[0], o.names[1]);
    eprintln!("кватернионы единичные {} из {}; отрезки времени {} из {}; значений {} (конечных {}), без значения {}", o.quats[0], o.quats[1], o.spans[0], o.spans[1], o.values[0], o.values[1], o.values[2]);
    o.bad.iter().take(8).for_each(|b| eprintln!("  {b}"));
    let most = |p: [usize; 2], k: f64| p[0] as f64 >= p[1] as f64 * k;
    assert!(o.errors.is_empty() && total > 150_000);
    assert!(most(o.links, 1.0) && most(o.order, 0.9999) && most(o.names, 0.97) && most(o.quats, 0.999) && most(o.spans, 0.999));
    assert!(o.values[1] == o.values[0]);
}

fn model(f: &Nif, path: &str, o: &mut Out) {
    o.models += 1;
    let kind = |r: i32| usize::try_from(r).ok().and_then(|i| f.blocks.get(i)).map_or("", |b| &b.type_name[..]);
    let mut nodes: HashSet<Vec<u8>> = HashSet::new();
    let mut tangled = false;
    for b in &f.blocks {
        // The name is the first field of nodes and meshes.
        if b.data.len() >= 4 && ["Node", "Shape", "ParticleSystem", "Strips", "Light", "Billboard", "Camera"].iter().any(|s| b.type_name.contains(s)) {
            let i = i32::from_le_bytes(b.data[..4].try_into().unwrap());
            nodes.extend(f.string(i).map(<[u8]>::to_vec));
        }
        tangled |= b.type_name.starts_with("BSTreadTransf");
    }
    let link = |r: i32, ok: &dyn Fn(&str) -> bool, o: &mut Out, what: &str| {
        if r != -1 {
            o.links[1] += 1;
            let good = ok(kind(r));
            o.links[0] += usize::from(good);
            if !good {
                o.bad.push(format!("{path}: {what} → {}", kind(r)));
            }
        }
    };
    let interp = |k: &str| k.contains("Interpolator") || k.contains("Interp");
    for (i, b) in f.blocks.iter().enumerate() {
        let p = match part(b) {
            Ok(Some(p)) => p,
            Ok(None) => {
                if b.type_name.contains("Controller") || b.type_name.contains("Ctlr") || b.type_name.contains("Interpolator") {
                    *o.unknown.entry(b.type_name.clone()).or_default() += 1;
                }
                continue;
            }
            Err(e) => {
                o.errors.insert(b.type_name.clone(), format!("{path}: {e}"));
                continue;
            }
        };
        *o.parsed.entry(b.type_name.clone()).or_default() += 1;
        match p {
            Part::Controller(c) => {
                link(c.interpolator, &interp, o, &b.type_name);
                link(c.next, &|k| k.contains("Controller") || k.contains("Ctlr"), o, &b.type_name);
                o.spans[1] += 1;
                // The manager and empty controllers have a "reversed" range: ±FLT_MAX.
                o.spans[0] += usize::from(c.stop >= c.start || c.start > 1e30);
                match &c.what {
                    Target::Manager { sequences, palette, .. } => {
                        sequences.iter().for_each(|s| link(*s, &|k| k == "NiControllerSequence", o, "последовательность"));
                        link(*palette, &|k| k == "NiDefaultAVObjectPalette", o, "палитра");
                    }
                    Target::Particles { visibility: Some(v), .. } => link(*v, &interp, o, "видимость"),
                    _ => {}
                }
            }
            Part::Interpolator(x) => {
                match x {
                    Interpolator::Float { data, .. } => link(data, &|k| k == "NiFloatData", o, "числа"),
                    Interpolator::Bool { data, .. } => link(data, &|k| k == "NiBoolData", o, "биты"),
                    Interpolator::Point { data, .. } => link(data, &|k| k == "NiPosData", o, "точки"),
                    Interpolator::Transform { data, .. } => link(data, &|k| k == "NiTransformData", o, "преобразования"),
                    Interpolator::Path { path, percent, .. } => {
                        link(path, &|k| k == "NiPosData", o, "путь");
                        link(percent, &|k| k == "NiFloatData", o, "доля пути");
                    }
                    _ => {}
                }
                for t in [0.0, 0.37, 1.9] {
                    match sample(f, i as i32, t) {
                        None => o.values[2] += 1,
                        Some(v) => {
                            o.values[0] += 1;
                            let fine = match v {
                                Value::Float(x) => x.is_finite(),
                                Value::Bool(_) => true,
                                Value::Point(p) => p.iter().all(|x| x.is_finite()),
                                Value::Transform { translation, rotation, scale } => {
                                    translation.iter().flatten().chain(rotation.iter().flatten()).chain(&scale).all(|x| x.is_finite())
                                }
                            };
                            o.values[1] += usize::from(fine);
                        }
                    }
                }
            }
            Part::Data(Data::Float(k) | Data::Bool(k)) => times(&k, o),
            Part::Data(Data::Pos(k)) => times(&k, o),
            Part::Data(Data::Transform { rotation, translation, scale }) => {
                times(&translation, o);
                times(&scale, o);
                match rotation {
                    Rotation::Quat(k) => {
                        times(&k, o);
                        for x in &k.keys {
                            o.quats[1] += 1;
                            o.quats[0] += usize::from((x.value.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 0.01);
                        }
                    }
                    Rotation::Euler(k) => k.iter().for_each(|k| times(k, o)),
                    Rotation::None => {}
                }
            }
            Part::Sequence(s) => {
                link(s.manager, &|k| k == "NiControllerManager", o, "менеджер");
                link(s.text_keys, &|k| k == "NiTextKeyExtraData", o, "события");
                o.spans[1] += 1;
                o.spans[0] += usize::from(s.stop >= s.start && s.cycle < 3);
                for c in &s.blocks {
                    link(c.interpolator, &interp, o, "интерполятор последовательности");
                    link(c.controller, &|k| k.contains("Controller") || k.contains("Ctlr"), o, "контроллер последовательности");
                    if !tangled && let Some(n) = f.string(c.node) {
                        o.names[1] += 1;
                        o.names[0] += usize::from(nodes.contains(n));
                    }
                }
            }
            Part::Palette { .. } | Part::TextKeys { .. } => {}
        }
    }
}

#[test]
fn curves() {
    let k = |time, value| Key { time, value: [value], forward: [0.0], backward: [0.0], tbc: [0.0; 3] };
    let mut c = Keys { curve: Curve::Linear, keys: vec![k(0.0, 1.0), k(1.0, 3.0), k(2.0, 3.0)] };
    assert_eq!(c.at(-1.0), Some([1.0]));
    assert_eq!(c.at(0.5), Some([2.0]));
    assert_eq!(c.at(9.0), Some([3.0]));
    assert_eq!(c.at(f32::NAN), Some([1.0]));
    c.curve = Curve::Step;
    assert_eq!(c.at(0.99), Some([1.0]));
    // Hermite with zero tangents: the middle is in the middle, the ends exact.
    c.curve = Curve::Quadratic;
    assert_eq!(c.at(0.5), Some([2.0]));
    assert!(c.at(0.1).unwrap()[0] < 1.2);
    c.curve = Curve::Tbc;
    assert!((c.at(1.0).unwrap()[0] - 3.0).abs() < 1e-6);
    assert_eq!(Keys::<1> { curve: Curve::Linear, keys: vec![] }.at(0.0), None);
    // Keys in any order (a broken file): no crashes.
    for t in [f32::NAN, 5.0, -5.0, f32::INFINITY] {
        let c = Keys { curve: Curve::Tbc, keys: vec![k(0.0, 1.0), k(f32::NAN, 2.0), k(t, 3.0), k(-1.0, 4.0)] };
        for x in [-9.0, 0.5, 3.0, f32::MAX, f32::INFINITY] {
            assert!(c.at(x).is_some());
        }
    }
    let half = std::f32::consts::FRAC_PI_2;
    let e = |v| Keys { curve: Curve::Linear, keys: vec![k(0.0, v)] };
    let q = Rotation::Euler([e(0.0), e(0.0), e(half)]).at(0.0).unwrap();
    assert!((q[0] - 0.5f32.sqrt()).abs() < 1e-6 && (q[3] - 0.5f32.sqrt()).abs() < 1e-6);
    assert_eq!(cycle(2.5, 0.0, 1.0, 0), 0.5);
    assert_eq!(cycle(1.25, 0.0, 1.0, 1), 0.75);
    assert_eq!(cycle(9.0, 0.0, 1.0, 2), 1.0);
    assert_eq!(cycle(1.0, 2.0, 2.0, 0), 2.0);
}
