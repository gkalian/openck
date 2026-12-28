//! The loader without a window: model and texture bytes from the game's archives.

use std::sync::Arc;

use glam::Vec3;
use openck_data::DataFs;
use openck_plugins::{GlobalId, LoadOrder, parse_ccc};
use openck_esp::Sig;
use openck_session::{Active, AltTextures, Alternate, ModelRef, OpenOptions, Session};

use super::load::{Caps, Cloud, GROUND, Job, Kind, Loaded, Loader, ModelData, Pixels, TextureData, flag};

fn game() -> Option<Arc<DataFs>> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent()?;
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let order = LoadOrder::build(&data, &[("Update.esm".into(), true)], &parse_ccc(&ccc)).unwrap();
    Some(Arc::new(DataFs::for_game(root, &order).unwrap().0))
}

#[test]
fn bad_files() {
    assert!(ModelData::parse(b"", &ModelRef::default()).is_err());
    assert!(ModelData::parse(b"Gamebryo File Format, Version 20.2.0.7\n", &ModelRef::default()).is_err());
    assert!(TextureData::parse(b"DDS ", Caps::default()).is_err());
}

/// A model that plays has the meshes its sequences show, and each hangs on its block; the same model of others does not.
#[test]
fn played() {
    use openck_mesh::nif::{Nif, Play, play::What};
    use super::load::Played;
    let file = openck_testdata::door();
    let plain = ModelData::parse(&file, &ModelRef::default()).unwrap();
    assert_eq!((plain.meshes.len(), plain.played.len()), (1, 0));
    let m = ModelData::parse(&file, &ModelRef { plays: true, ..Default::default() }).unwrap();
    assert_eq!(m.meshes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Leaf:0", "Lamp:0"]);
    assert_eq!(m.played, [Played { mesh: 0, block: 2, hidden: false, cloud: Cloud::No }, Played { mesh: 1, block: 4, hidden: true, cloud: Cloud::No }]);
    // The knob of the sequence is the alpha of the look.
    let f = Play::read(&Nif::parse(&file).unwrap()).unwrap().at(Some(0), 1.0);
    let mut look = m.meshes[0].look.clone();
    f.knobs.iter().for_each(|k| look.change(k.1, k.2));
    assert_eq!((m.meshes[0].look.alpha, look.alpha), (1.0, 0.5));
    let number = |effect, variable| What::Shader { effect, color: false, variable };
    for (what, x) in [(What::Threshold, 51.0), (number(true, 8), 0.3), (number(false, 21), 4.0), (number(false, 0), 7.0), (What::Shader { effect: false, color: true, variable: 0 }, 0.6)] {
        look.change(what, [x, x, x]);
    }
    assert_eq!((look.alpha_threshold, look.uv, look.specular), (0.2, [0.0, 0.3, 4.0, 1.0], [0.6, 0.6, 0.6, 0.0]));
}

/// Particles have room among the meshes, in the colours of their corners, and the camera sees where they will be.
#[test]
fn clouds() {
    use openck_mesh::nif::{Nif, Play, cloud::Live};
    use super::load::{Cloud, Played, bands, squares, stones};
    let file = openck_testdata::smoke();
    assert!(ModelData::parse(&file, &ModelRef::default()).unwrap().meshes.is_empty());
    let m = ModelData::parse(&file, &ModelRef { plays: true, ..Default::default() }).unwrap();
    assert_eq!(m.played, [Played { mesh: 0, block: 2, hidden: false, cloud: Cloud::Squares }]);
    assert_eq!((m.meshes[0].vertices.len(), m.meshes[0].indices.len(), m.meshes[0].look.kind), (400, 200, Kind::Effect));
    assert!(m.meshes[0].look.flags1 & flag::VERTEX_ALPHA != 0);
    let (lo, hi) = m.bounds.unwrap();
    assert!(lo.z < 12.0 && hi.z > 15.0, "{lo} {hi}");

    let f = Play::read(&Nif::parse(&file).unwrap()).unwrap().run(&mut Live::default(), None, 1.0);
    let dots = &f.dots[0].1;
    let (v, center, radius) = squares(dots, Vec3::X, Vec3::Z);
    assert_eq!(v.len(), dots.len() * 4);
    assert!(radius > 1.0 && center.z > 10.0);
    // The eye looks along +Y: the far ones go first. The frame is the lower left quarter of the picture.
    assert!(v.chunks(4).is_sorted_by(|a, b| a[0].position[1] >= b[0].position[1]));
    assert_eq!([v[0].uv, v[2].uv], [[0.0, 0.5], [0.5, 1.0]]);
    assert!(squares(&[], Vec3::X, Vec3::Z).0.is_empty());

    // Lightning, with the texture across it.
    let file = openck_testdata::bolt();
    let m = ModelData::parse(&file, &ModelRef { plays: true, ..Default::default() }).unwrap();
    assert_eq!((m.played[1], m.meshes[1].vertices.len()), (Played { mesh: 1, block: 4, hidden: false, cloud: Cloud::Lightning }, (8 + 4) * 2 * 4));
    let f = Play::read(&Nif::parse(&file).unwrap()).unwrap().run(&mut Live::default(), Some(0), 0.2);
    let (v, _, radius) = bands(&f.bolts[0].1, true);
    assert_eq!((v.len(), v[0].uv, v[1].uv, v[2].uv), (m.meshes[1].vertices.len(), [1.0, 0.0], [0.0, 0.0], [0.0, 0.125]));
    assert!(radius > 50.0 && m.bounds.unwrap().1.y > 99.0);

    // Ribbons: two bands between every two points, from the tail to the head.
    let read = |file: &[u8]| ModelData::parse(file, &ModelRef { plays: true, ..Default::default() }).unwrap();
    let file = openck_testdata::comets();
    let m = read(&file);
    assert_eq!((m.played[0].cloud, m.meshes[0].vertices.len()), (Cloud::Ribbons, 100 * 62 * 4));
    let f = Play::read(&Nif::parse(&file).unwrap()).unwrap().run(&mut Live::default(), None, 1.0);
    let ribbons = &f.ribbons[0].1;
    let (v, _, radius) = bands(ribbons, false);
    assert_eq!(v.len(), ribbons.iter().map(|r| (r.len() - 1) * 8).sum::<usize>());
    assert!(radius > 1.0 && v[0].uv == [0.0, 0.0] && v[1].uv == [0.0, 1.0] && v[2].uv[0] > 0.0);

    // Meshes: the triangle of the stone at every particle, as large as it.
    let file = openck_testdata::stones();
    let m = read(&file);
    assert_eq!((m.played[0].cloud, m.stones.len()), (Cloud::Stones(0), 1));
    assert_eq!((m.meshes[0].vertices.len(), m.meshes[0].indices.len()), (300, 100));
    assert_eq!(m.meshes[0].indices[1], [3, 4, 5]);
    let f = Play::read(&Nif::parse(&file).unwrap()).unwrap().run(&mut Live::default(), None, 1.0);
    let (dots, one) = (&f.dots[0].1, &m.stones[0]);
    assert_eq!(one[0].position, [0.0; 3], "the place of the node is not that of the stone");
    let (v, _, _) = stones(dots, one, 300);
    assert_eq!((v.len(), v[0].position), (dots.len() * 3, dots[0].at));
    assert!((v[1].position[0] - dots[0].at[0] - 20.0 * dots[0].size).abs() < 1e-3);
    assert_eq!(stones(dots, one, 7).0.len(), 6);
}

/// The threads answer every job, a missing file gives an error and not silence.
#[test]
fn game_files() {
    let Some(fs) = game() else { return };
    let caps = Caps { s3tc: true, bptc: true };
    let l = Loader::new(&fs, caps, || {});
    let sword = ModelRef::file(r"Weapons\Iron\LongSword.nif");
    l.push(Job::Model(0, sword.clone()));
    l.push(Job::Model(1, ModelRef { path: GROUND.into(), ..Default::default() }));
    l.push(Job::Model(2, ModelRef::file("no/such.nif")));
    l.push(Job::Texture(3, "textures/weapons/iron/ironlongsword.dds".into()));
    l.push(Job::Texture(4, "textures/cubemaps/shinydull_e.dds".into()));
    let mut got = Vec::new();
    for _ in 0..5 {
        got.push(l.results.recv_timeout(std::time::Duration::from_secs(30)).unwrap());
    }
    for r in got {
        match r {
            Loaded::Model(0, m) => {
                let m = m.unwrap();
                let blade = m.meshes.iter().find(|m| m.name == "IronLongSword01:0").unwrap();
                assert_eq!(blade.look.textures[0], "textures/weapons/iron/ironlongsword.dds");
                assert!(blade.look.flags1 & flag::ENVIRONMENT != 0 && blade.look.env_scale == 1.0);
                assert_eq!(blade.look.kind, Kind::Lighting);
                assert_eq!(m.triangles, m.meshes.iter().map(|m| m.indices.len()).sum::<usize>());
                let (lo, hi) = m.bounds.unwrap();
                assert!((hi - lo).max_element() > 50.0 && (hi - lo).max_element() < 200.0, "{lo} {hi}");
            }
            Loaded::Model(1, m) => assert_eq!(m.unwrap().bounds.unwrap().1.to_array(), [512.0, 512.0, 0.0]),
            Loaded::Model(2, m) => assert!(m.is_err()),
            Loaded::Texture(3, t) => {
                let t = t.unwrap();
                assert!(matches!(t.pixels, Pixels::Block(_)) && t.faces == 1 && t.mips() > 1);
            }
            Loaded::Texture(4, t) => assert_eq!(t.unwrap().faces, 6),
            Loaded::Model(i, _) | Loaded::Texture(i, _) => panic!("лишний ответ {i}"),
        }
    }

    // Without the compressed formats the same texture is unpacked.
    let b = fs.read("textures/weapons/iron/ironlongsword.dds").unwrap().unwrap();
    let t = TextureData::parse(&b, Caps::default()).unwrap();
    assert_eq!((t.pixels, t.levels[0].len()), (Pixels::Rgba, (t.width * t.height * 4) as usize));

    // Alternate textures go to the shape they name, empty slots keep the model's own.
    let mut slots: [String; 8] = Default::default();
    slots[0] = "textures/x.dds".into();
    let model = ModelRef { textures: vec![AltTextures { shape: "ironlongsword01:0".into(), index: 0, slots }], ..sword };
    let b = fs.read(&model.path).unwrap().unwrap();
    let m = ModelData::parse(&b, &model).unwrap();
    for m in &m.meshes {
        assert_eq!(m.look.textures[0] == "textures/x.dds", m.name == "IronLongSword01:0", "{}", m.name);
        assert!(m.look.kind == Kind::Effect || m.look.textures[1].ends_with("_n.dds"));
    }
}

/// How the index of an alternate texture counts shapes, and that writing the entries back gives the same bytes.
#[test]
fn alternate_index() {
    let (Some(fs), Some(data)) = (game(), openck_testdata::data_dir()) else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-editor-test.esp".into()),
    })
    .unwrap();
    let (mut n, mut hit) = (0, 0);
    let mut nifs = std::collections::HashMap::new();
    for sig in [b"STAT", b"ACTI", b"MISC", b"WEAP", b"FURN", b"DOOR", b"CONT", b"BOOK", b"ARMO", b"ARMA"] {
        for g in s.forms_of(Sig(*sig)) {
            let Ok(mut f) = s.open_form(g) else { continue };
            for (path, alt) in [(b"MODL", b"MODS"), (b"MOD2", b"MO2S"), (b"MOD3", b"MO3S")] {
                if sig == b"ARMA" && path == b"MODL" || f.path(path).is_none() {
                    continue;
                }
                let all = f.alternates(alt);
                if all.is_empty() {
                    continue;
                }
                f.set_alternates(alt, &all).unwrap();
                assert!(!f.is_changed(), "{}", s.describe(g));
                let Some(m) = s.form_model(&f, path, alt) else { continue };
                let names = nifs.entry(m.path.clone()).or_insert_with(|| {
                    let nif = openck_mesh::nif::Nif::parse(&fs.read(&m.path).ok()??).ok()?;
                    let sc = openck_mesh::nif::scene(&nif).ok()?;
                    Some(sc.meshes.iter().map(|m| m.name.clone()).collect::<Vec<_>>())
                });
                let Some(shapes) = names else { continue };
                for a in &all {
                    n += 1;
                    hit += usize::from(shapes.get(a.index as usize).is_some_and(|x| x.eq_ignore_ascii_case(&a.name())));
                }
            }
        }
    }
    // An edit is seen in the open form at once and in the session after it is applied.
    let g = GlobalId(0x12EB7);
    let set = s.forms_of(Sig(*b"TXST")).into_iter().find(|&t| s.texture_slots(t).is_some_and(|x| !x[0].is_empty())).unwrap();
    let was = s.model_of(g).unwrap();
    let mut f = s.open_form(g).unwrap();
    f.set_alternates(b"MODS", &[Alternate { shape: b"IronLongSword01:0".to_vec(), set, index: 3 }]).unwrap();
    let m = s.form_model(&f, b"MODL", b"MODS").unwrap();
    assert_eq!((m.textures.len(), s.model_of(g)), (1, Some(was.clone())));
    s.apply(&f).unwrap();
    assert_eq!(s.model_of(g), Some(m));
    let mut f = s.open_form(g).unwrap();
    assert_eq!(f.alternates(b"MODS")[0].set, set);
    f.set_alternates(b"MODS", &[]).unwrap();
    s.apply(&f).unwrap();
    assert_eq!(s.model_of(g), Some(was));
    eprintln!("{n} записей, по индексу найдено {hit}");
    // The rest name shapes the model does not have there: the model was changed after the form.
    assert!(n > 2000 && hit * 100 > n * 98);
}

/// The edge of the neck of a head meets the body it stands on.
#[test]
fn necks() {
    let (Some(fs), Some(data)) = (game(), openck_testdata::data_dir()) else { return };
    let s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-editor-test.esp".into()),
    })
    .unwrap();
    for g in [0x13BA1, 0x13478] {
        let look = s.actor_look(GlobalId(g), 1).unwrap();
        let read = |p: &str| match look.files.iter().find(|f| f.0 == p) {
            Some(f) => Ok(Arc::new(f.1.clone())),
            None => fs.read(p).map_err(|e| e.to_string())?.map(Arc::new).ok_or("нет".to_string()),
        };
        let all: Vec<_> = look.body.iter().map(|m| super::load::model(&read, m).unwrap()).collect();
        let points = |face: bool| -> Vec<glam::Vec3> {
            all.iter()
                .flat_map(|d| &d.meshes)
                .filter(|m| m.look.tone == if face { 2 } else { 1 })
                .flat_map(|m| m.vertices.iter().map(|v| m.world.transform_point3(v.position.into())))
                .collect()
        };
        let (face, body) = (points(true), points(false));
        // The edge is where the head and the body have a vertex in one place.
        let edge = face.iter().filter(|p| body.iter().any(|q| q.distance(**p) < 0.1)).count();
        eprintln!("{g:X}: общих вершин шеи {edge}");
        assert!(edge >= 12, "{g:X}: {edge}");
    }
}

/// A weapon hangs on the bone its file names, without one of the skeleton on the bone of its kind.
#[test]
fn hung() {
    use openck_mesh::nif::{Skin, blocks::Transform};
    let bone = |x: f32| Transform { translation: [x, 0.0, 0.0], ..Transform::IDENTITY };
    let body = openck_session::BodyLook { holder: "WeaponSword", ..Default::default() };
    let model = ModelRef { path: "a.nif".into(), body: Some(Box::new(body)), ..Default::default() };
    let at = |bones: &[(&str, f32)]| {
        let bones = bones.iter().map(|(n, x)| (n.as_bytes().to_vec(), bone(*x))).collect();
        ModelData::parse_on(&openck_testdata::blade(), &model, &bones).unwrap().bounds.unwrap().0.x
    };
    assert_eq!(at(&[("weaponsword", 100.0), ("weaponback", 50.0)]), 50.0);
    assert_eq!(at(&[("weaponsword", 100.0)]), 100.0);
    assert_eq!(at(&[]), 0.0);
    // A skin on the bones of the actor goes by them, one on its own bones does not.
    let bones = [(b"weaponbow".to_vec(), bone(1.0)), (b"npc spine".to_vec(), bone(2.0))].into_iter().collect();
    let skin = |names: &[&str]| Skin { bones: names.iter().map(|n| (n.as_bytes().to_vec(), bone(0.0))).collect(), weights: Vec::new() };
    assert!(super::load::alien(&skin(&["bow_string"]), &bones) && !super::load::alien(&skin(&["bow_string", "npc spine"]), &bones));
}

/// The bow of the game hangs on the back, though it has a skin.
#[test]
fn hung_bow() {
    use openck_mesh::nif::blocks::Transform;
    let Some(fs) = game() else { return };
    let file = fs.read("meshes/weapons/steel/steelbow.nif").unwrap().unwrap();
    let body = |live| openck_session::BodyLook { holder: "WeaponBow", live, ..Default::default() };
    let bones = [(b"weaponbow".to_vec(), Transform { translation: [0.0, 0.0, 500.0], ..Transform::IDENTITY })].into_iter().collect();
    for live in [0, 1] {
        let model = ModelRef { path: "a.nif".into(), body: Some(Box::new(body(live))), ..Default::default() };
        let m = ModelData::parse_on(&file, &model, &bones).unwrap();
        let (lo, _) = m.bounds.unwrap();
        assert!(lo.z > 300.0, "{lo}");
        assert!(m.rigs.iter().all(|r| matches!(&r.hang, super::rig::Hang::Held(b, _) if b == b"weaponbow")) && m.rigs.is_empty() == (live == 0));
    }
}
