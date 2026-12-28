//! All HKX of the game and mod archives.
use std::collections::{BTreeMap, HashMap};

use openck_data::bsa::Archive;
use openck_mesh::hkx::anim::turn;
use openck_mesh::hkx::{Error, Hkx, Skeleton, animations, behaviors, bindings, characters, skeletons};

#[derive(Default)]
struct Out {
    files: usize,
    tags: usize,
    anims: usize,
    blocks: usize,
    unread: usize,
    bad: Vec<String>,
    float_tracks: usize,
    notes: usize,
    /// The largest jump between adjacent frames of one block and at block seams, in degrees: how many exceed 45.
    jumps: [usize; 2],
    pairs: [usize; 2],
    behaviors: usize,
    events: usize,
    characters: Vec<(String, openck_mesh::hkx::Character)>,
    bones: [usize; 3],
    lengths: [usize; 3],
}

#[test]
fn everything() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut files: Vec<(std::sync::Arc<Archive>, usize, String)> = Vec::new();
    for e in std::fs::read_dir(&data).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("bsa")) {
            let a = std::sync::Arc::new(Archive::open(e.path()).unwrap());
            for i in 0..a.files.len() {
                let name = String::from_utf8_lossy(&a.path_of(i)).to_lowercase().replace('\\', "/");
                if name.ends_with(".hkx") {
                    files.push((a.clone(), i, name));
                }
            }
        }
    }
    // Skeletons: file name → first skeleton.
    let mut rigs: HashMap<String, Skeleton> = HashMap::new();
    for (a, i, n) in &files {
        if n.contains("skeleton")
            && let Ok(h) = Hkx::parse(&a.read(*i).unwrap())
            && let Some(s) = skeletons(&h).unwrap().into_iter().next()
        {
            assert_eq!(s.bones.len(), s.parents.len(), "{n}");
            assert_eq!(s.bones.len(), s.pose.len(), "{n}");
            for (k, p) in s.parents.iter().enumerate() {
                assert!(i32::from(*p) < k as i32, "{n}: родитель после потомка");
            }
            assert!(s.pose.iter().all(|t| (t.rot.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-3), "{n}");
            rigs.insert(n.rsplit_once("/character assets").or(n.rsplit_once("/characterassets")).map_or(n.clone(), |x| x.0.to_string()), s);
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let parts: Vec<Out> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..8).map(|_| s.spawn(|| work(&files, &rigs, &next))).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut o = Out::default();
    for p in parts {
        o.files += p.files;
        o.tags += p.tags;
        o.anims += p.anims;
        o.blocks += p.blocks;
        o.unread += p.unread;
        o.bad.extend(p.bad);
        o.float_tracks += p.float_tracks;
        o.notes += p.notes;
        for k in 0..2 {
            o.jumps[k] += p.jumps[k];
            o.pairs[k] += p.pairs[k];
        }
        for k in 0..3 {
            o.bones[k] += p.bones[k];
            o.lengths[k] += p.lengths[k];
        }
        o.behaviors += p.behaviors;
        o.events += p.events;
        o.characters.extend(p.characters);
    }
    let mut why: BTreeMap<String, usize> = BTreeMap::new();
    o.bad.iter().for_each(|b| *why.entry(b.rsplit(": ").next().unwrap().into()).or_default() += 1);
    eprintln!("файлов {}, тегфайлов {}, скелетов {}; анимаций {}, блоков {}, непрочитано байт {}, ошибок {} {why:?}", o.files, o.tags, rigs.len(), o.anims, o.blocks, o.unread, o.bad.len());
    eprintln!("дорожек чисел {}, событий анимаций {}; скачки > 45° внутри блока {} из {}, на стыке {} из {}", o.float_tracks, o.notes, o.jumps[0], o.pairs[0], o.jumps[1], o.pairs[1]);
    eprintln!("дорожек с костью {}, без кости {}, без скелета {}; длина кости как в исходной позе: {} из {}, контроль (чужая кость) {}", o.bones[0], o.bones[1], o.bones[2], o.lengths[0], o.lengths[1], o.lengths[2]);
    eprintln!("графов поведения {}, событий {}; персонажей {}", o.behaviors, o.events, o.characters.len());
    o.bad.iter().take(6).for_each(|b| eprintln!("  {b}"));
    let all: std::collections::HashSet<String> = files.iter().map(|f| f.2.clone()).collect();
    let (mut found, mut lost) = (0, Vec::new());
    for (n, c) in &o.characters {
        let root = n.rsplit_once("/characters").map_or("", |x| x.0);
        for f in [&c.skeleton, &c.behavior].into_iter().chain(&c.animations) {
            let p = format!("{root}/{}", f.to_lowercase().replace('\\', "/"));
            if all.contains(&p) { found += 1 } else { lost.push(p) }
        }
    }
    eprintln!("файлы персонажей: найдено {found}, нет {}: {:?}", lost.len(), &lost[..lost.len().min(4)]);
    assert!(o.files > 7000 && o.anims > 6000 && o.unread == 0 && o.bad.is_empty());
    assert!(o.jumps[0] * 1000 < o.pairs[0] && o.jumps[1] * 1000 < o.pairs[1].max(1000));
    assert!(o.lengths[0] * 100 > o.lengths[1] * 85 && o.lengths[2] * 2 < o.lengths[0]);
    assert!(found > 10 * lost.len().max(1));
}

fn angle(a: [f32; 4], b: [f32; 4]) -> f32 {
    let d: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    2.0 * d.abs().min(1.0).acos().to_degrees()
}

fn work(files: &[(std::sync::Arc<Archive>, usize, String)], rigs: &HashMap<String, Skeleton>, next: &std::sync::atomic::AtomicUsize) -> Out {
    let mut o = Out::default();
    while let Some((a, i, n)) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
        let b = a.read(*i).unwrap();
        let h = match Hkx::parse(&b) {
            Ok(h) => h,
            Err(Error::TagFile) => {
                o.tags += 1;
                continue;
            }
            Err(e) => {
                o.bad.push(format!("{n}: {e}"));
                continue;
            }
        };
        o.files += 1;
        assert!(h.to_bytes() == b, "{n}: сборка не байт в байт");
        for x in behaviors(&h).unwrap() {
            o.behaviors += 1;
            o.events += x.events.len();
        }
        o.characters.extend(characters(&h).unwrap().into_iter().map(|c| (n.clone(), c)));
        let list = match animations(&h) {
            Ok(l) => l,
            Err(e) => {
                o.bad.push(format!("{n}: {e}"));
                continue;
            }
        };
        let binds = bindings(&h).unwrap();
        let rig = n.split_once("/animations/").and_then(|x| rigs.get(x.0));
        for (k, x) in list.iter().enumerate() {
            o.anims += 1;
            o.blocks += x.blocks();
            o.unread += x.unread();
            o.float_tracks += x.float_tracks;
            o.notes += x.annotations.iter().map(|a| a.1.len()).sum::<usize>();
            let poses: Vec<_> = (0..x.frames).map(|f| x.sample(f as f32 * x.frame_duration)).collect();
            assert!(poses.iter().all(|p| p.len() == x.tracks), "{n}");
            assert!(poses.iter().flatten().all(|t| t.pos.iter().chain(&t.rot).chain(&t.scale).all(|v| v.is_finite())), "{n}");
            for (f, w) in poses.windows(2).enumerate() {
                let joint = usize::from((f + 1) % 255 == 0);
                for (p, q) in w[0].iter().zip(&w[1]) {
                    o.pairs[joint] += 1;
                    o.jumps[joint] += usize::from(angle(p.rot, q.rot) > 45.0);
                }
            }
            let Some(bind) = binds.get(k) else { continue };
            let Some(rig) = rig.filter(|r| r.name == bind.skeleton || bind.skeleton.is_empty() || !r.bones.is_empty()) else {
                o.bones[2] += x.tracks;
                continue;
            };
            for (t, pose) in poses[0].iter().enumerate() {
                let bone = if bind.bones.is_empty() { t } else { usize::try_from(*bind.bones.get(t).unwrap_or(&-1)).unwrap_or(usize::MAX) };
                match rig.pose.get(bone) {
                    None => o.bones[1] += 1,
                    Some(p) if bind.blend == 0 => {
                        o.bones[0] += 1;
                        // Bones do not stretch: the length of the offset from the parent is as in the reference pose.
                        let len = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
                        let (want, got) = (len(p.pos), len(pose.pos));
                        if want > 1.0 {
                            o.lengths[1] += 1;
                            o.lengths[0] += usize::from((want - got).abs() < 0.02 * want + 0.05);
                            let other = len(rig.pose[(bone + 7) % rig.pose.len()].pos);
                            o.lengths[2] += usize::from((other - got).abs() < 0.02 * other + 0.05);
                        }
                    }
                    Some(_) => o.bones[0] += 1,
                }
            }
        }
    }
    o
}

#[test]
fn turning() {
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let v = turn([0.0, 0.0, s, s], [1.0, 0.0, 0.0]);
    assert!((v[0]).abs() < 1e-6 && (v[1] - 1.0).abs() < 1e-6);
    // The character's hand in the world: the ancestor multiplied by the descendant.
    let k = Skeleton { parents: vec![-1, 0, 1], ..Skeleton::default() };
    let t = openck_mesh::hkx::anim::Transform { pos: [1.0, 0.0, 0.0], rot: [0.0, 0.0, s, s], scale: [1.0; 3] };
    let w = k.world(&[t; 3]);
    assert!((w[2].pos[0] - 0.0).abs() < 1e-5 && (w[2].pos[1] - 1.0).abs() < 1e-5, "{:?}", w[2]);
}

#[test]
fn hostile() {
    assert_eq!(Hkx::parse(b"").unwrap_err(), Error::Magic);
    let Some(data) = openck_testdata::data_dir() else { return };
    let a = Archive::open(data.join("Skyrim - Animations.bsa")).unwrap();
    let pick: Vec<Vec<u8>> = (0..a.files.len()).step_by(a.files.len() / 12).map(|i| a.read(i).unwrap()).filter(|b| b.len() < 60_000).collect();
    let mut r = 11u64;
    for n in 0..60_000 {
        let mut b = pick[n % pick.len()].clone();
        for _ in 0..3 {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            let i = (r >> 8) as usize % b.len();
            match r & 3 {
                0 => b[i] = (r >> 50) as u8,
                1 => b.truncate(i.max(64)),
                _ => b[i] ^= 1 << (r >> 60 & 7),
            }
        }
        if let Ok(h) = Hkx::parse(&b) {
            let _ = (h.to_bytes(), skeletons(&h), behaviors(&h), bindings(&h), characters(&h));
            for x in animations(&h).into_iter().flatten().filter(|x| x.tracks < 500) {
                x.sample(x.duration / 2.0);
                x.sample(f32::NAN);
                x.sample_floats(x.duration);
            }
        }
    }
}
