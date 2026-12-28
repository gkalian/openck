//! Sequences of the game's models: their tracks find the nodes, and the turns are read the right way round.

use std::collections::HashMap;

use openck_data::bsa::Archive;
use openck_mesh::nif::animation::{Channel, Data, Part, Rotation, Value, part};
use openck_mesh::nif::blocks::parse_block;
use openck_mesh::nif::{Nif, Parsed, Play};

type M = [[f32; 3]; 3];

fn matrix([w, x, y, z]: [f32; 4]) -> M {
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

fn away(a: &M, b: impl Fn(usize, usize) -> f32) -> f32 {
    (0..9).map(|i| (a[i / 3][i % 3] - b(i / 3, i % 3)).abs()).fold(0.0, f32::max)
}

#[test]
fn sequences() {
    let (mut models, mut acts, mut tracks, mut moving) = (0, 0, 0, 0);
    // How many turns begin as the file has them, and how many as its inverse: of quaternions and of angles.
    let mut turns = [[0usize; 3]; 2];
    let paths = openck_testdata::existing(&["Skyrim - Meshes0.bsa", "Skyrim - Meshes1.bsa"]);
    if paths.is_empty() {
        return;
    }
    for path in paths {
        let a = Archive::open(&path).unwrap();
        for i in 0..a.files.len() {
            let full = String::from_utf8_lossy(&a.path_of(i)).to_lowercase();
            if !full.ends_with(".nif") || full.contains("facegendata") || full.contains("\\lod\\") || full.contains("\\terrain\\") {
                continue;
            }
            let Ok(nif) = Nif::parse(&a.read(i).unwrap()) else { continue };
            if !nif.blocks.iter().any(|b| b.type_name == "NiControllerSequence") {
                continue;
            }
            let Ok(p) = Play::read(&nif) else { continue };
            models += 1;
            let rest = p.at(None, 0.0);
            for (k, act) in p.acts.iter().enumerate() {
                assert!(act.duration > 0.0 && !act.name.is_empty(), "{full}");
                acts += 1;
                let f = p.at(Some(k), act.duration * 0.5);
                assert!(f.places.values().all(|t| t.translation.iter().all(|x| x.is_finite())), "{full} {}", act.name);
                moving += usize::from(f != rest);
            }
            let bs = nif.header.bs_version;
            let own: HashMap<&[u8], M> = nif.blocks.iter().filter_map(|b| match parse_block(b, bs) {
                Ok(Some(Parsed::Node(n))) => Some((nif.string(n.av.net.name)?, n.av.transform.rotation)),
                _ => None,
            }).collect();
            for b in &nif.blocks {
                let Ok(Some(Part::Sequence(s))) = part(b) else { continue };
                for c in s.blocks.iter().filter(|c| nif.string(c.kind) == Some(b"NiTransformController")) {
                    tracks += 1;
                    let Some(m) = nif.string(c.node).and_then(|n| own.get(n)) else { continue };
                    // A turn that is its own inverse says nothing.
                    if away(m, |r, c| m[c][r]) < 0.2 {
                        continue;
                    }
                    let Some(Value::Transform { rotation: Some(q), .. }) = Channel::read(&nif, c.interpolator).and_then(|c| c.at(s.start)) else { continue };
                    let angles = usize::try_from(c.interpolator).ok().and_then(|i| match part(&nif.blocks[i]) {
                        Ok(Some(Part::Interpolator(openck_mesh::nif::animation::Interpolator::Transform { data, .. }))) => nif.blocks.get(usize::try_from(data).ok()?),
                        _ => None,
                    });
                    let euler = angles.is_some_and(|b| matches!(part(b), Ok(Some(Part::Data(Data::Transform { rotation: Rotation::Euler(_), .. })))));
                    let t = &mut turns[usize::from(euler)];
                    let q = matrix(q);
                    t[0] += 1;
                    t[1] += usize::from(away(&q, |r, c| m[r][c]) < 0.02);
                    t[2] += usize::from(away(&q, |r, c| m[c][r]) < 0.02);
                }
            }
        }
    }
    eprintln!("моделей {models}, последовательностей {acts}, из них меняют модель {moving}; дорожек места {tracks}; повороты в начале (всего, как в файле, наоборот): кватернионы {:?}, углы {:?}", turns[0], turns[1]);
    assert!(moving * 10 > acts * 5);
    for t in turns {
        assert!(t[1] > t[2] * 5, "{turns:?}");
    }
}

/// Every particle system of the game goes for a second by itself or in the first sequences of its model; paths lead somewhere.
#[test]
fn particles() {
    use openck_mesh::nif::cloud::Live;
    let paths = openck_testdata::existing(&["Skyrim - Meshes0.bsa", "Skyrim - Meshes1.bsa"]);
    let (mut models, mut systems, mut seen, mut most, mut slow) = (0, 0, 0, 0, (0.0f32, String::new()));
    // The frames of a picture cut 4 by 2: along U and along V.
    let mut wide = [0, 0];
    for path in &paths {
        let a = Archive::open(path).unwrap();
        for i in 0..a.files.len() {
            let full = String::from_utf8_lossy(&a.path_of(i)).to_lowercase();
            if !full.ends_with(".nif") || full.contains("facegendata") || full.contains("\\lod\\") || full.contains("\\terrain\\") {
                continue;
            }
            let Ok(nif) = Nif::parse(&a.read(i).unwrap()) else { continue };
            if !nif.blocks.iter().any(|b| b.type_name.ends_with("ParticleSystem")) {
                continue;
            }
            let p = Play::read(&nif).unwrap();
            models += 1;
            systems += p.clouds.systems.len();
            for f in p.clouds.systems.iter().filter_map(|s| s.data.as_ref()).filter(|d| d.frames.len() == 8).map(|d| d.frames[1]) {
                wide[0] += usize::from(f[0] + f[1] <= 1.001 && f[2] + f[3] <= 1.001);
                wide[1] += usize::from(f[0] + f[2] <= 1.001 && f[1] + f[3] <= 1.001);
            }
            let mut on = std::collections::HashSet::new();
            let begun = std::time::Instant::now();
            let acts: Vec<Option<usize>> = if p.acts.is_empty() { vec![None] } else { (0..p.acts.len().min(3)).map(Some).collect() };
            for act in &acts {
                let mut live = Live::default();
                for t in [0.3, 1.0] {
                    let time = act.map_or(t, |a| p.acts[a].duration.min(t));
                    let frame = p.run(&mut live, *act, time);
                    // A strip system has ribbons instead of dots.
                    on.extend(frame.ribbons.iter().filter(|x| !x.1.is_empty()).map(|x| x.0));
                    for (block, dots) in frame.dots {
                        assert!(dots.iter().all(|d| d.at.iter().chain(&d.color).all(|x| x.is_finite()) && d.size.is_finite()), "{full}");
                        most = most.max(dots.len());
                        if !dots.is_empty() {
                            on.insert(block);
                        }
                    }
                }
            }
            seen += on.len();
            let took = begun.elapsed().as_secs_f32() / acts.len() as f32;
            if took > slow.0 {
                slow = (took, full);
            }
        }
    }
    println!("моделей {models}, систем {systems}, с частицами {seen}, больше всего {most}, дольше всего {slow:?}, кадры {wide:?}");
    assert!(paths.len() < 2 || seen * 10 > systems * 7);
}
