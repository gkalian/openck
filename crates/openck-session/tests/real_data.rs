//! The session on the real game: loading, Object Window rows with lstrings, an edit with override. Nothing is
//! written to Data.

use std::collections::BTreeSet;
use std::time::Instant;

use openck_esp::Sig;
use openck_model::{Item, Value, sub_def};
use openck_plugins::GlobalId;
use openck_session::{Active, ObjectKind, OpenOptions, RowState, Session, TextQuery};

#[test]
fn skyrim_session() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let game = data.parent().unwrap().to_path_buf();
    let t = Instant::now();
    let list = openck_session::available(&game).unwrap();
    assert_eq!(list[0].name, "Skyrim.esm");
    eprintln!("Data: {} плагинов за {:?}", list.len(), t.elapsed());

    let t = Instant::now();
    let mut s = Session::open(&OpenOptions {
        game,
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    eprintln!("загрузка {:?}, язык {}, {}", t.elapsed(), s.language, s.encoding.name());
    for w in &s.warnings {
        eprintln!("  {w}");
    }
    let t = Instant::now();
    let types = s.types();
    eprintln!("{} типов за {:?}", types.len(), t.elapsed());
    let weap = types.iter().find(|t| t.sig == Sig(*b"WEAP")).unwrap();
    assert!(weap.count > 500, "{weap:?}");
    assert!(!types.iter().any(|t| t.sig == Sig(*b"REFR") || t.sig == Sig(*b"INFO")));
    let t = Instant::now();
    let rows = s.rows(Sig(*b"WEAP")).to_vec();
    eprintln!("{} строк WEAP за {:?}", rows.len(), t.elapsed());
    // IronSword: a localized name from the string tables.
    let iron = GlobalId(0x0001_2EB7);
    let row = rows.iter().find(|r| r.form == iron).unwrap();
    assert_eq!(row.edid, "IronSword");
    assert!(!row.name.is_empty() && !row.name.starts_with('<'), "{row:?}");
    assert_eq!(row.state, RowState::Untouched);

    // Other languages of the vanilla tables (Skyrim - Interface.bsa has nine).
    eprintln!("языки строк: {:?}", s.languages());
    assert!(s.languages().iter().any(|l| l == "russian"), "{:?}", s.languages());
    let english = (s.language.clone(), row.name.clone());
    let t = Instant::now();
    s.set_language("russian").unwrap();
    let ru = s.rows(Sig(*b"WEAP")).iter().find(|r| r.form == iron).unwrap().name.clone();
    eprintln!("IronSword по-русски: «{ru}» за {:?}", t.elapsed());
    assert!(ru.chars().any(|c| ('а'..='я').contains(&c.to_lowercase().next().unwrap())), "{ru}");
    s.set_language(&english.0).unwrap();
    assert_eq!(s.rows(Sig(*b"WEAP")).iter().find(|r| r.form == iron).unwrap().name, english.1);
    assert!(!s.is_modified() || s.unsaved_new);

    // Every type at once (the *All node of the Object Window).
    let t = Instant::now();
    let all: usize = types.iter().map(|ty| s.rows(ty.sig).len()).sum();
    eprintln!("все типы: {all} строк за {:?}", t.elapsed());
    assert_eq!(all, types.iter().map(|ty| ty.count).sum::<usize>());

    // Model folders of the Object Window tree (CK screenshot 2026-12-21: Container → Architecture → Riften, WhiteRun,
    // Winterhold; AnimObject → AnimObjects).
    let folders: BTreeSet<String> = s.rows(Sig(*b"CONT")).iter().map(|r| r.folder.clone()).collect();
    for f in ["Architecture\\Riften\\Clutter", "Architecture\\WhiteRun\\WRClutter", "Architecture\\Winterhold", "Markers\\Misc"] {
        assert!(folders.contains(f), "{f}: {folders:?}");
    }
    assert!(s.rows(Sig(*b"ANIO")).iter().all(|r| r.folder == "AnimObjects"));
    // Folders of their own (CK screenshots 2026-12-21): Spell → Ability … Voice Power; Location → SovngardeLocation,
    // TamrielLocation; Actor → Actor, Preset → the ten playable races; every scroll in Scroll.
    let top = |s: &mut Session, sig: &[u8; 4]| -> BTreeSet<String> {
        s.rows(Sig(*sig)).iter().filter(|r| !r.folder.is_empty()).map(|r| r.folder.split('\\').next().unwrap().to_string()).collect()
    };
    let spells = top(&mut s, b"SPEL");
    println!("Spell: {spells:?}");
    for t in ["Ability", "Disease", "Lesser Power", "Poison", "Power", "Spell", "Voice Power"] {
        assert!(spells.contains(t), "{t}: {spells:?}");
    }
    let locations = top(&mut s, b"LCTN");
    println!("Location: {locations:?}");
    assert!(locations.contains("TamrielLocation") && locations.contains("SovngardeLocation"));
    let row = |s: &mut Session, sig: &[u8; 4], id: u32| s.rows(Sig(*sig)).iter().find(|r| r.form.0 == id).unwrap().folder.clone();
    let alftand = row(&mut s, b"LCTN", 0x0001_8EE1);
    println!("AlftandLocation: {alftand}");
    assert!(alftand.starts_with("TamrielLocation\\Winterh"), "{alftand}");
    assert_eq!(top(&mut s, b"NPC_"), ["Actor", "Preset"].map(String::from).into());
    assert_eq!(row(&mut s, b"NPC_", 0x0001_A696), "Actor\\NordRace\\Female");
    let presets: BTreeSet<String> = s
        .rows(Sig(*b"NPC_"))
        .iter()
        .filter_map(|r| r.folder.strip_prefix("Preset\\").and_then(|f| f.split('\\').next()).map(String::from))
        .collect();
    println!("Preset: {presets:?}");
    assert_eq!(presets.len(), 10);
    assert!(s.rows(Sig(*b"SCRL")).iter().all(|r| r.folder == "Scroll"));
    // Containers' Clutter: in the data it is spelled one way only.
    assert!(!folders.iter().any(|f| f.starts_with("CLUTTER")));

    // Columns of a type (CK screenshot 2026-12-21, Container: BarrelEmpty01 — Size 55, Weight 0.00,
    // Inventory -NONE-, Respawns Yes).
    let cells = |s: &mut Session, sig: &[u8; 4], id: u32| -> Vec<(&'static str, String)> {
        let row = s.rows(Sig(*sig)).iter().find(|r| r.form.0 == id).unwrap().clone();
        openck_session::columns(Sig(*sig)).iter().map(|c| c.title).zip(row.cells).collect()
    };
    let cell = |c: &[(&str, String)], t: &str| c.iter().find(|(x, _)| *x == t).unwrap().1.clone();
    let barrel = cells(&mut s, b"CONT", 0x0008_771D);
    println!("BarrelEmpty01: {barrel:?}");
    assert_eq!(cell(&barrel, "Size"), "55");
    assert_eq!(cell(&barrel, "Weight"), "0.00");
    assert_eq!(cell(&barrel, "Inventory"), "-NONE-");
    assert_eq!(cell(&barrel, "Respawns"), "Yes");
    let sword = cells(&mut s, b"WEAP", iron.0);
    println!("IronSword: {sword:?}");
    assert_eq!(cell(&sword, "Type"), "OneHandSword");
    assert_eq!(cell(&sword, "Value"), "25");
    assert_eq!(cell(&sword, "Weight"), "9.00");
    assert_eq!(cell(&sword, "Attack Damage"), "7");
    assert!(cell(&sword, "Keyword(s)").contains("WeapMaterialIron"));
    // CK screenshots 2026-12-21, Magic Effect and Package.
    let by_edid = |s: &mut Session, sig: &[u8; 4], edid: &str| -> Vec<(&'static str, String)> {
        let id = s.rows(Sig(*sig)).iter().find(|r| r.edid == edid).unwrap().form.0;
        cells(s, sig, id)
    };
    let flame = by_edid(&mut s, b"MGEF", "AbFXAtronachFlame");
    assert!(cell(&flame, "Model").starts_with("Actors\\AtronachFlame\\"), "{flame:?}");
    assert_eq!(cell(&flame, "Effect 1"), cell(&flame, "Name"));
    let valor = by_edid(&mut s, b"MGEF", "AbFXCallOfValorHeroEffect");
    assert_eq!(cell(&valor, "Model"), "Magic\\CallOfValorTargetFX01.nif");
    let pack = by_edid(&mut s, b"PACK", "AddvarPreExecutionPackage");
    assert_eq!(cell(&pack, "Owner"), "SolitudeOpening");
    let pack = by_edid(&mut s, b"PACK", "WinterholdHousecarlAttendJarl10x6");
    assert_eq!((cell(&pack, "Time").as_str(), cell(&pack, "Duration").as_str()), ("10:-1", "360"));
    let pack = by_edid(&mut s, b"PACK", "WinterholdHousecarlSleepLonghouse23x7");
    assert_eq!(cell(&pack, "Condition Data"), "(GetIsID Thonjolf == 1.00)");
    let pack = by_edid(&mut s, b"PACK", "MQ303OdahviingWaitToFlyAlias");
    assert_eq!(cell(&pack, "Condition Data"), "(GetStage MQ303 >= 40.00) AND (GetStage MQ303 < 60.00)");
    for (sig, id) in [(b"SPEL", 0x0001_2FCD), (b"SPEL", 0x0002_B96B), (b"NPC_", 0x0001_A696), (b"ALCH", 0x0003_EADE), (b"INGR", 0x0003_AD56), (b"MGEF", 0x0001_3CA9), (b"QUST", 0x0003_372B), (b"AMMO", 0x0001_397D)] {
        let c = s.rows(Sig(*sig)).iter().any(|r| r.form.0 == id).then(|| cells(&mut s, sig, id));
        println!("{} {id:08X}: {c:?}", Sig(*sig));
    }

    // Text Finder over the whole set.
    let t = Instant::now();
    let idx = s.text_index().unwrap();
    eprintln!("Text Finder: {} строк за {:?}", idx.entries.len(), t.elapsed());
    let hits = idx.find(&TextQuery::new("IronSword"));
    eprintln!("Text Finder: IronSword — {} строк", hits.len());
    assert!(hits.iter().any(|e| e.global == iron), "{}", hits.len());

    // Who uses it: Count (placed references, each in a cell) and Users (other forms).
    let t = Instant::now();
    s.index_uses();
    let c = s.use_count(iron).unwrap();
    eprintln!("индекс использований за {:?}; IronSword: Count {}, Users {}", t.elapsed(), c.count, c.users);
    let uses = s.uses(iron);
    assert_eq!(uses.len() as u32, c.count + c.users);
    assert!(c.count > 10 && c.users > 50, "{c:?}");
    assert!(uses.iter().filter(|u| openck_session::is_placed(u.sig)).all(|u| u.cell.is_some()));
    assert!(uses.iter().any(|u| u.sig == Sig(*b"LVLI")));
    // The Use Report (CK screenshot 2026-12-21): a user's Use Count is its own Count.
    for (edid, n) in [("QAWeaponContainer", 1), ("MQ101WardenChest", 1), ("FavorAmrenIronSword", 1), ("EnchIronSwordFear03", 0)] {
        let u = uses.iter().find(|u| s.editor_id(u.form) == edid).unwrap();
        assert_eq!(s.use_count(u.form).unwrap().count, n, "{edid}");
    }
    let places: Vec<_> = uses.iter().filter_map(|u| s.cell_place(u.cell?)).collect();
    assert!(places.iter().any(|c| c.world_edid == "Tamriel" && c.grid.is_some()), "{places:?}");
    assert!(places.iter().any(|c| c.world.is_none() && !c.edid.is_empty()));

    // Rename it: the override goes into the new non-localized plugin with the text inline.
    let mut f = s.open_form(iron).unwrap();
    let i = f
        .value
        .items
        .iter()
        .position(|it| matches!(it, Item::Sub { path, .. } if sub_def(f.value.def, path).is_some_and(|d| d.sig == *b"FULL")))
        .unwrap();
    let Item::Sub { value, .. } = &mut f.value.items[i] else { unreachable!() };
    *value = Value::Str(b"Test Sword".to_vec());
    let t = Instant::now();
    assert!(s.apply(&f).unwrap());
    eprintln!("правка с override {:?}", t.elapsed());
    let t = Instant::now();
    s.index_uses();
    eprintln!("использования после правки {:?}", t.elapsed());
    assert_eq!(s.use_count(iron), Some(c));
    let row = s.row(iron).unwrap();
    assert_eq!((row.name.as_str(), row.state), ("Test Sword", RowState::Override));
    let p = s.active;
    assert!(s.set.plugins[p].plugin.masters().iter().any(|m| m == "Skyrim.esm"));
    let report = openck_ops::check::check(&s.set, p, &openck_ops::check::Options::default());
    assert!(report.can_save(), "{:?}", report.issues);
    s.undo().unwrap();
    assert_eq!(s.row(iron).unwrap().state, RowState::Untouched);
}

/// Cell View on the game masters.
#[test]
fn cell_view() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-cells-test.esp".into()),
    })
    .unwrap();
    let t = Instant::now();
    s.build_world().unwrap();
    println!("мир за {:?}", t.elapsed());
    let t = Instant::now();
    let rooms = s.cell_rows(None);
    println!("{} интерьеров за {:?}", rooms.len(), t.elapsed());
    let mare = rooms.iter().find(|c| c.edid == "WhiterunBanneredMare").unwrap();
    println!("{mare:?}");
    assert!(!mare.name.is_empty() && !mare.location.is_empty());
    let t = Instant::now();
    let objects = s.object_rows(mare.form);
    println!("{} объектов за {:?}", objects.len(), t.elapsed());
    assert!(objects.iter().any(|o| matches!(o.kind, ObjectKind::NavMesh { triangles, .. } if triangles > 50)));
    assert!(objects.iter().any(|o| o.ownership.starts_with("Faction - ")));
    let t = Instant::now();
    let cells = s.cell_rows(Some(GlobalId(0x3C)));
    println!("{} ячеек Tamriel за {:?}", cells.len(), t.elapsed());
    assert!(cells.len() > 10_000);
    // Every cell of the interiors: the texts of the columns that are rare.
    let all: Vec<_> = rooms.iter().flat_map(|c| s.object_rows(c.form)).collect();
    let n = |f: &dyn Fn(&openck_session::ObjectRow) -> bool| all.iter().filter(|o| f(o)).count();
    let located = n(&|o| !["", "--", "(all)"].contains(&o.persist_location.as_str()));
    let typed = n(&|o| !["", "--"].contains(&o.loc_ref_type.as_str()));
    let leveled = n(&|o| !o.leveled_item.is_empty());
    println!("объектов {}, замков {}, Persist Location {located}, Loc Ref Type {typed}, LeveledItem {leveled}", all.len(), n(&|o| o.lock.is_some()));
    assert!(n(&|o| o.lock.is_some()) > 500 && located > 0 && typed > 0 && leveled > 0);
}

/// Models of forms for the preview: by the form, through its base, with alternate textures.
#[test]
fn models() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let game = data.parent().unwrap().to_path_buf();
    let active = Active::New("OpenCK-session-test.esp".into());
    let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active }).unwrap();
    let skyrim = |id| GlobalId(id);
    let sword = s.model_of(skyrim(0x12EB7)).unwrap();
    assert!(sword.path.eq_ignore_ascii_case("meshes/weapons/iron/longsword.nif") && sword.textures.is_empty(), "{sword:?}");
    // The world model of an armor, not the armature.
    assert_eq!(s.model_of(skyrim(0x12E49)).unwrap().path, "meshes/armor/iron/male/cuirasslightgnd.nif");
    // A reference shows its base; a cell and an actor have no model of their own.
    assert_eq!(s.model_of(skyrim(0x5F8C5)).unwrap().path, "meshes/dungeons/imperial/clutterkits/impfloormid01.nif");
    assert_eq!(s.model_of(skyrim(0x7)), None);

    for sig in [b"STAT", b"ARMO", b"ARMA", b"MISC", b"TREE", b"GRAS", b"ACTI", b"FURN", b"MGEF", b"LSCR"] {
        let (mut n, mut lost, mut alternate, mut example) = (0, 0, 0, None);
        for r in s.rows(Sig(*sig)).to_vec() {
            let Some(m) = s.model_of(r.form) else { continue };
            n += 1;
            if !s.fs.exists(&m.path) {
                lost += 1;
            }
            if !m.textures.is_empty() {
                alternate += 1;
                assert!(m.textures.iter().all(|t| t.slots.iter().any(|p| p.starts_with("textures/"))), "{m:?}");
                example.get_or_insert((r.form, m));
            }
        }
        eprintln!("{}: моделей {n}, файла нет у {lost}, с заменой текстур {alternate}, {example:?}", Sig(*sig));
        assert!(n > 0 && lost * 10 < n);
    }
}

/// The Render Window's scene of the game cells and a move there and back.
#[test]
fn skyrim_scene() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-scene-test.esp".into()),
    })
    .unwrap();
    s.build_world().unwrap();
    let w = s.world().unwrap();
    let tamriel = GlobalId(0x3C);
    let inn = w.cells.values().find(|c| c.edid == "WhiterunBanneredMare").unwrap().id;
    let outside = w.cell_at(tamriel, 5, -4).unwrap();
    let mut bases = std::collections::HashMap::new();
    let t = Instant::now();
    let c = s.scene_cell(inn, &mut bases).unwrap();
    eprintln!("таверна: {} ссылок, {} основ за {:?}", c.refs.len(), bases.len(), t.elapsed());
    assert!(c.refs.len() > 300 && c.land.is_none() && c.light.is_some());
    // Most references have a model that is in the archives.
    let models = |refs: &[openck_session::SceneRef], bases: &std::collections::HashMap<GlobalId, openck_session::SceneBase>| {
        refs.iter().filter(|r| r.base.and_then(|b| bases[&b].model.as_ref()).is_some_and(|m| s.fs.exists(&m.path))).count()
    };
    assert!(models(&c.refs, &bases) * 10 > c.refs.len() * 7, "{} из {}", models(&c.refs, &bases), c.refs.len());

    let t = Instant::now();
    let around = s.scene_cells(outside, 2);
    let cells: Vec<_> = around.iter().map(|&g| s.scene_cell(g, &mut bases).unwrap()).collect();
    eprintln!("25 ячеек: {} ссылок за {:?}", cells.iter().map(|c| c.refs.len()).sum::<usize>(), t.elapsed());
    assert_eq!((cells.len(), cells[0].form, cells[0].grid), (25, outside, Some((5, -4))));
    for c in &cells {
        let land = c.land.as_ref().unwrap();
        for l in land.quadrants.iter().flatten() {
            assert!(s.fs.exists(&l.textures[0]), "{:?}", l.textures);
        }
    }

    let r = cells[0].refs.iter().find(|r| !r.persistent).unwrap();
    let mut to = r.transform;
    to.pos[0] += 4096.0;
    let t = Instant::now();
    assert!(s.move_refs(&[(r.form, to)]).unwrap());
    eprintln!("перенос в соседнюю ячейку за {:?}", t.elapsed());
    assert_eq!(s.world().unwrap().refs[&r.form].cell, s.world().unwrap().cell_at(tamriel, 6, -4).unwrap());
    s.undo().unwrap();
    s.build_world().unwrap();
    assert_eq!(s.scene_ref(r.form, &mut bases).unwrap(), *r);
}

/// The game's flow maps: where they are looked for, what they hold, what is written back.
#[test]
fn water_flow() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-flow-test.esp".into()),
    })
    .unwrap();
    let w = s.build_world().unwrap();
    let cells: Vec<_> = w.cells.values().filter(|c| matches!(c.kind, openck_world::CellKind::Exterior { .. })).map(|c| c.id).collect();
    let (mut wet, mut flows, mut maps, mut unread, mut example) = (0, 0, 0, 0, None);
    for c in cells {
        let water = s.flow_water(c);
        let map = s.flow_map(c);
        wet += usize::from(water.is_some());
        maps += usize::from(map.is_some());
        let on = water.is_some_and(|w| w.flows);
        flows += usize::from(on);
        unread += usize::from(map.is_some() && !on);
        if on && let Some(m) = map {
            // The most different directions: a river that turns.
            let turn = m.direction(5, 5)[0] - m.direction(58, 58)[0] + m.direction(5, 58)[1] - m.direction(58, 5)[1];
            if example.as_ref().is_none_or(|(t, _)| *t < turn.abs()) {
                example = Some((turn.abs(), c));
            }
        }
    }
    eprintln!("ячеек с водой {wet}, с течением {flows}, карт {maps}, из них у воды без флага {unread}; пример {example:?}");
    assert!(s.warnings.iter().all(|w| !w.contains("Flow.")), "{:?}", s.warnings);
    assert!(maps > 500 && flows > 500);

    // The same file from the same points: the header, the picture, and the small levels up to rounding.
    let (mut same, mut n, mut worst) = (0, 0, 0);
    for x in -40..40 {
        for y in -40..40 {
            let Ok(Some(file)) = s.fs.read(&openck_world::flow::path("Skyrim.esm", x, y)) else { continue };
            let new = openck_session::FlowMap::parse(&file).unwrap().to_dds();
            assert_eq!((new.len(), &new[..128 + 64 * 64 * 4]), (file.len(), &file[..128 + 64 * 64 * 4]), "{x} {y}");
            n += 1;
            same += usize::from(new == file);
            worst = worst.max(new.iter().zip(&file).map(|(a, b)| a.abs_diff(*b)).max().unwrap());
        }
    }
    eprintln!("файлов {n}, байт в байт {same}, наибольшее расхождение малых уровней {worst}");
    assert!(n > 300);
}

/// The Heightmap Editor on Tamriel; nothing is written to Data.
#[test]
fn heightmap() {
    use openck_session::heightmap::{Dab, Erosion, MapOp, Noise, NoiseMode};
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-height-test.esp".into()),
    })
    .unwrap();
    s.build_world().unwrap();
    let t = Instant::now();
    let worlds = s.land_worlds().unwrap();
    eprintln!("{} миров за {:?}", worlds.len(), t.elapsed());
    let tamriel = worlds.iter().find(|w| w.form == GlobalId(0x3C)).unwrap();
    eprintln!("Tamriel: {} ячеек с ландшафтом, {:?}", tamriel.cells.len(), tamriel.bounds);
    let t = Instant::now();
    let mut m = s.height_map(tamriel.form, [-32, -32], 64).unwrap();
    let (low, high) = m.heights().iter().fold((f32::MAX, f32::MIN), |(l, h), z| (l.min(*z), h.max(*z)));
    eprintln!("карта за {:?}, высоты {low}…{high}", t.elapsed());
    // The game's own landscape needs no easing, and nothing has changed.
    let t = Instant::now();
    let eased = m.settle();
    eprintln!("проверка обрывов {:?}: {eased} точек", t.elapsed());
    assert_eq!((eased, m.is_changed()), (0, false));

    let all = (f32::NEG_INFINITY, f32::INFINITY);
    let old = m.clone();
    let t = Instant::now();
    m.dab(&Dab { center: [1024.0; 2], radius: 60.0, falloff: 1.0 }, MapOp::Raise(3000.0), all);
    eprintln!("кисть {:?}", t.elapsed());
    let t = Instant::now();
    let done = s.height_save(tamriel.form, &mut m).unwrap();
    eprintln!("запись {done:?} за {:?}", t.elapsed());
    assert!(done.lands >= 16 && done.cells == 0);
    let t = Instant::now();
    s.build_world().unwrap();
    let read = s.height_map(tamriel.form, [-32, -32], 64).unwrap();
    assert!(read.heights() == m.heights());
    s.undo().unwrap();
    s.build_world().unwrap();
    assert!(s.height_map(tamriel.form, [-32, -32], 64).unwrap().heights() == old.heights());
    eprintln!("перечитано и отменено за {:?}", t.elapsed());

    let n = Noise { frequency: 16.0, amplitude: 4000.0, base: 0.0, persistence: 0.5, octaves: 8, seed: 1, mode: NoiseMode::Replace };
    let t = Instant::now();
    m.generate(m.whole(), &n, all);
    eprintln!("шум на всей карте {:?}", t.elapsed());
    let t = Instant::now();
    let mut z = m.heights().to_vec();
    let e = Erosion { iterations: 3, rate: 50.0, sediment: 50.0, smoothing: 50.0 };
    e.run([m.side(); 2], &mut z, &Default::default(), &Default::default());
    eprintln!("три прохода эрозии {:?}", t.elapsed());

    // New land beyond the edge of the world: 16 × 16 cells.
    let mut m = s.height_map(tamriel.form, [100, 100], 16).unwrap();
    m.generate(m.whole(), &n, all);
    let t = Instant::now();
    let done = s.height_save(tamriel.form, &mut m).unwrap();
    eprintln!("новая земля {done:?} за {:?}", t.elapsed());
    assert_eq!((done.lands, done.cells), (256, 256));
}

/// Navmesh operations on the game's own navmeshes, written nowhere.
#[test]
fn skyrim_navmeshes() {
    use openck_session::{NavEdge, NavFlag};
    let Some(data) = openck_testdata::data_dir() else { return };
    let game = data.parent().unwrap().to_path_buf();
    let mut s = Session::open(&OpenOptions {
        game,
        plugins: vec!["Skyrim.esm".into()],
        active: Active::New("OpenCK-navmesh-test.esp".into()),
    })
    .unwrap();
    let t = Instant::now();
    let cells: Vec<(String, GlobalId)> = {
        let w = s.build_world().unwrap();
        let find = |n: &str| w.cells.values().find(|c| c.edid == n).map(|c| (n.to_string(), c.id)).unwrap_or_else(|| panic!("нет ячейки {n}"));
        ["WhiterunBanneredMare", "Riverwood"].map(find).to_vec()
    };
    eprintln!("индекс мира {:?}", t.elapsed());
    for (name, cell) in cells {
        let before = s.scene_navmeshes(cell);
        let live: usize = before.iter().map(|m| m.triangles.iter().filter(|t| t.live).count()).sum();
        eprintln!("{name}: навмешей {}, треугольников {live}", before.len());
        assert!(live > 100);
        // The game's cell is finished already: hardly anything is to be done.
        let t = Instant::now();
        let f = s.nav_finalize(cell).unwrap();
        eprintln!("  завершение {:?} за {:?}", f, t.elapsed());
        assert_eq!((f.value.unlinked, f.value.doors), (0, 0));
        // A vertex inside is moved, an edge turned, a flag set, a triangle deleted: each undone.
        s.build_world().unwrap();
        let before = s.scene_navmeshes(cell);
        let m = before.iter().max_by_key(|m| m.triangles.len()).unwrap().clone();
        let mut done = 0;
        let mut swaps = [0, 0];
        for (i, x) in m.triangles.iter().enumerate().filter(|(_, x)| x.live).step_by(m.triangles.len() / 8) {
            let t = Instant::now();
            s.build_world().unwrap();
            let v = usize::from(x.vertices[0]);
            let p = m.vertices[v];
            s.nav_move(&[(m.form, v, [p[0] + 0.5, p[1], p[2] + 4.0])]).unwrap();
            s.nav_flag(&[(m.form, i)], NavFlag::Preferred).unwrap();
            done += 2;
            if let Some(e) = x.edges.iter().position(|e| matches!(e, NavEdge::Inner(_))) {
                let r = s.nav_swap(m.form, i, e);
                swaps[usize::from(r.is_ok())] += 1;
                done += usize::from(r.is_ok());
            }
            s.build_world().unwrap();
            s.nav_delete(&[(m.form, i)], &[]).unwrap();
            done += 1;
            if i == 0 {
                eprintln!("  четыре правки за {:?}", t.elapsed());
            }
        }
        eprintln!("  правок {done}, поворотов ребра {} из {}", swaps[1], swaps[0] + swaps[1]);
        for _ in 0..done {
            s.undo().unwrap();
        }
        s.build_world().unwrap();
        assert!(s.scene_navmeshes(cell) == before, "{name}: отмена не вернула навмеши");
        let t = Instant::now();
        let had: usize = before.iter().flat_map(|m| &m.triangles).filter(|t| t.cover & 0xFFF != 0).count();
        let c = s.nav_cover(cell).unwrap();
        eprintln!("  укрытия: было {had}, стало {} за {:?}", c.value, t.elapsed());
    }
}

/// Every export of File → Export over the game's masters: lines have the CK's columns.
#[test]
fn exports() {
    use openck_session::{Export, Table, Texts};
    let Some(data) = openck_testdata::data_dir() else { return };
    let s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    let dir = std::env::temp_dir().join(format!("openck-exports-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tables = [
        (Table::QuestObjectives, 4),
        (Table::Names, 5),
        (Table::Topics, 4),
        (Table::GameSettings, 2),
        (Table::Descriptions, 4),
        (Table::FactionRanks, 5),
        (Table::ActorValues, 3),
        (Table::Ammo, 3),
        (Table::BodyParts, 0),
        (Table::Actors, 4),
    ];
    for (t, columns) in tables {
        let at = Instant::now();
        let path = dir.join("t.txt");
        let n = s.export(Export::Table(t), &path).unwrap();
        let text = std::fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&text);
        let first = text.lines().nth(n / 2).unwrap_or("");
        eprintln!("{t:?}: {n} строк за {:?}: {}", at.elapsed(), first.chars().take(140).collect::<String>());
        assert!(n > 10, "{t:?}");
        assert!(columns == 0 || text.lines().all(|l| l.split('\t').count() == columns), "{t:?}");
    }
    for t in [Texts::Books, Texts::Messages] {
        let n = s.export(Export::Texts(t), &dir).unwrap();
        eprintln!("{t:?}: {n} файлов");
        assert_eq!(std::fs::read_dir(dir.join(t.name())).unwrap().count(), n);
        assert!(n > 100);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Actor values that are only in the program of the CK.
const ACTOR_VALUES_OF_EXE: [u32; 14] = [0x3F5, 0x5E0, 0x5E1, 0x5E6, 0x5EA, 0x5EE, 0x5EF, 0x5FC, 0x60B, 0x62F, 0x63C, 0x644, 0x647, 0x648];

/// The same tables from the CK (`2026-12-31-export` in the folder of samples): the same lines, whatever their order.
#[test]
fn exports_of_the_ck() {
    use openck_session::{Export, Table};
    let (Some(data), Some(dir)) = (openck_testdata::data_dir(), openck_testdata::ck_sample("2026-12-31-export")) else { return };
    let game = data.parent().unwrap().to_path_buf();
    let s = Session::open(&OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active: Active::New("OpenCK-session-ck.esp".into()) }).unwrap();
    let mut wrong = Vec::new();
    for (t, name) in [(Table::ActorValues, "ActorValues"), (Table::Ammo, "Ammo"), (Table::BodyParts, "BodyPartData"), (Table::Actors, "Actors")] {
        let path = std::env::temp_dir().join(format!("openck-ck-{name}-{}.txt", std::process::id()));
        s.export(Export::Table(t), &path).unwrap();
        let lines = |p: &std::path::Path| {
            let b = std::fs::read(p).unwrap();
            let mut l: Vec<String> = String::from_utf8_lossy(&b).lines().map(String::from).collect();
            l.sort();
            l
        };
        let (ours, theirs) = (lines(&path), lines(&dir.join(format!("{name}.txt"))));
        std::fs::remove_file(&path).unwrap();
        let more: Vec<_> = ours.iter().filter(|x| theirs.binary_search(x).is_err()).collect();
        let less: Vec<_> = theirs.iter().filter(|x| ours.binary_search(x).is_err()).collect();
        eprintln!("{name}: ours {}, CK {}; only ours {}: {:?}; only CK {}: {:?}", ours.len(), theirs.len(), more.len(), &more[..more.len().min(12)], less.len(), &less[..less.len().min(20)]);
        // What only the CK has is in no plugin: these forms are in the program itself.
        let of_exe = |l: &&&String| ACTOR_VALUES_OF_EXE.iter().any(|x| l.starts_with(&format!("FormID: {x:08X}"))) || l.starts_with("FormID: 0000001C");
        if !more.is_empty() || !less.iter().all(|l| of_exe(&l)) {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The Papyrus Manager's list: compiled scripts from the archives, and who uses them.
#[test]
fn scripts() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    let t = Instant::now();
    let list = s.scripts();
    eprintln!("скриптов {} за {:?}", list.len(), t.elapsed());
    let quest = list.iter().find(|x| x.name.eq_ignore_ascii_case("quest")).unwrap();
    assert!(quest.compiled.is_some());
    assert!(list.len() > 5000);
    let t = Instant::now();
    let mut index = openck_session::ScriptUseIndex::new(&s);
    eprintln!("использований {} за {:?}", index.uses.values().map(Vec::len).sum::<usize>(), t.elapsed());
    let uses = index.uses.clone();
    let t = Instant::now();
    index.refresh(&s);
    eprintln!("после правки за {:?}", t.elapsed());
    assert_eq!(index.uses, uses);
    // Names read right are names of compiled scripts.
    let compiled: std::collections::HashSet<String> = list.iter().filter(|x| x.compiled.is_some()).map(|x| x.name.to_lowercase()).collect();
    let found = uses.keys().filter(|k| compiled.contains(*k)).count();
    eprintln!("имён {}, из них собраны {found}", uses.len());
    assert!(uses.len() > 2000 && found * 100 > uses.len() * 95);
}

/// The Region Editor over the game's masters: every region is taken apart, a write of an unedited one changes nothing
/// but the copy, and a moved area moves the XCLR.
#[test]
fn regions() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    let t = std::time::Instant::now();
    let rows = s.region_rows();
    eprintln!("регионов {}, список {:?}", rows.len(), t.elapsed());
    assert!(rows.len() > 200);
    let mut kinds = std::collections::BTreeMap::new();
    let mut orders = std::collections::BTreeMap::new();
    for r in &rows {
        let f = s.region_form(r.form).unwrap();
        f.data.iter().for_each(|d| *kinds.entry((d.kind, d.priority)).or_insert(0) += 1);
        let k: Vec<u32> = f.data.iter().map(|d| d.kind).collect();
        if !k.is_sorted() {
            *orders.entry(k.clone()).or_insert(0) += 1;
        }
        assert_eq!(k.iter().collect::<std::collections::BTreeSet<_>>().len(), k.len(), "{}", r.edid);
    }
    eprintln!("вид, приоритет → сколько: {kinds:?}; не по порядку видов: {orders:?}");
    for k in [2, 3, 7] {
        eprintln!("данные {k}: {:?}", rows.iter().find(|r| r.kinds.contains(&k)).map(|r| &r.edid));
    }
    s.build_world().unwrap();
    // A copy in a plugin without string files holds the map name as a text.
    let same = |a: &openck_session::RegionForm, b: &openck_session::RegionForm| {
        (&a.edid, a.color, a.border, a.world, &a.areas) == (&b.edid, b.color, b.border, b.world, &b.areas)
            && a.data.iter().map(|d| (d.kind, d.priority, d.overrides, &d.part)).eq(b.data.iter().map(|d| (d.kind, d.priority, d.overrides, &d.part)))
    };
    // The region with the most points.
    let big = rows.iter().max_by_key(|r| r.areas.iter().map(Vec::len).sum::<usize>()).unwrap();
    let f = s.region_form(big.form).unwrap();
    let t = std::time::Instant::now();
    let done = s.region_save(&f).unwrap();
    eprintln!("{}: запись без правки {:?}, {done:?}", big.edid, t.elapsed());
    assert_eq!((done.added, done.removed, done.created), (0, 0, 0));
    assert!(same(&s.region_form(big.form).unwrap(), &f));
    let name = |s: &Session| s.region_form(big.form).unwrap().data.iter().map(|d| d.part.clone()).collect::<Vec<_>>();
    assert_eq!(name(&s), f.data.iter().map(|d| d.part.clone()).collect::<Vec<_>>());
    let mut g = f.clone();
    for p in g.areas.iter_mut().filter_map(|a| a.points.as_mut()).flatten() {
        p[0] += 8192.0;
    }
    let t = std::time::Instant::now();
    let done = s.region_save(&g).unwrap();
    eprintln!("сдвиг на две ячейки {:?}, {done:?}", t.elapsed());
    assert!(done.added > 0 && done.removed > 0);
    s.undo().unwrap();
    assert!(same(&s.region_form(big.form).unwrap(), &f));
}

/// World LOD over the game's masters: the worlds, a check and the comparison with a remembered state.
#[test]
fn world_lod() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    let t = std::time::Instant::now();
    let worlds = s.lod_worlds();
    let tamriel = worlds.iter().find(|w| w.edid == "Tamriel").unwrap();
    eprintln!("миров {}, список {:?}, Tamriel {:?}", worlds.len(), t.elapsed(), tamriel.settings);
    assert!(tamriel.settings.is_some() && tamriel.files.terrain.len() > 1000);
    let t = std::time::Instant::now();
    let found = s.lod_check(tamriel).unwrap();
    eprintln!("проверка {:?}, найдено {}", t.elapsed(), found.len());
    let dir = std::env::temp_dir().join(format!("openck-lod-state-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(s.lod_changed(&dir).unwrap().is_none());
    let t = std::time::Instant::now();
    s.lod_remember(&dir).unwrap();
    assert_eq!(s.lod_changed(&dir).unwrap(), Some(Vec::new()));
    eprintln!("снимок и сравнение {:?}", t.elapsed());
    // The plugin of the test is not on the disk: a generator would not see it.
    assert!(s.lod_plugins(&dir).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

/// The Dialogue window's data on the game: the lists, the filter by speaker, new forms with undo. Nothing is saved.
#[test]
fn dialogue() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    let t = Instant::now();
    let talk = s.talk();
    let infos: usize = talk.topics.values().map(|t| t.infos.len()).sum();
    eprintln!("квестов {}, веток {}, тем {}, реплик {infos}: {:?}", talk.quests.len(), talk.branches.len(), talk.topics.len(), t.elapsed());
    assert!(talk.topics.len() > 10_000 && infos > 30_000);
    // The categories and the codes of the subtypes agree with the CK's table; the numbers of old topics do not.
    let mut odd = 0;
    for t in talk.topics.values().step_by(5) {
        let f = s.open_form(t.form).unwrap();
        let (name, cat, code) = openck_session::SUBTYPES[t.subtype as usize];
        assert_eq!((&f.bytes(b"SNAM").unwrap()[..], cat), (&code[..], t.category), "{} {name}", t.edid);
        odd += usize::from(f.bytes(b"DATA").unwrap()[2] as u16 != t.subtype);
    }
    eprintln!("старый номер подтипа у {odd} тем");
    let t = Instant::now();
    let mut conds = 0;
    for i in talk.topics.values().flat_map(|t| &t.infos).step_by(20) {
        let mut f = s.open_form(*i).unwrap();
        let c = f.conditions().unwrap();
        conds += c.len();
        f.set_conditions(&c).unwrap();
        assert!(!f.is_changed(), "{i}");
        s.talk_info(*i);
    }
    eprintln!("условий {conds}: {:?}", t.elapsed());
    let t = Instant::now();
    // Lydia.
    let lydia = s.talk_said_by(&talk, Some(GlobalId(0x000A_2C8E)), None);
    eprintln!("Лидия говорит {} реплик: {:?}", lydia.len(), t.elapsed());
    assert!(!lydia.is_empty() && lydia.len() < infos);

    // A new info between two of a master's topic, with a response.
    let topic = talk.topics.values().find(|t| t.infos.len() > 3).unwrap();
    let new = s.talk_new_info(topic.form, Some(topic.infos[1])).unwrap();
    let mut f = s.open_form(new).unwrap();
    let r = f.list_add("Responses").unwrap();
    f.set_text(&[&r[..], &[1]].concat(), b"Test".to_vec()).unwrap();
    s.apply(&f).unwrap();
    assert_eq!(s.talk_info(new).text, "Test");
    let again = s.talk_new_info(topic.form, Some(new)).unwrap();
    let first = s.talk_new_info(topic.form, None).unwrap();
    let mut want = topic.infos.clone();
    want.splice(2..2, [new, again]);
    want.insert(0, first);
    assert_eq!(s.talk().topics[&topic.form].infos, want);
    let q = talk.quests[0].form;
    let (b, t) = s.talk_new_branch(q, "OckBranch", "OckBranchTopic", 0).unwrap();
    let now = s.talk();
    assert_eq!((now.branches[&b].start, now.topics[&t].branch, now.topics[&t].quest), (Some(t), Some(b), Some(q)));
    while s.undo().unwrap().is_some() {}
    assert_eq!(s.talk().topics[&topic.form].infos, topic.infos);
}

/// Scripts of forms: every VMAD is read and written back, properties fit what the scripts declare; a script is attached,
/// filled and taken off again. Nothing is saved.
#[test]
fn attached_scripts() {
    use openck_session::PropKind;
    use openck_session::compile::vmad::{Object, Property, Script, Value, property_flag};
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    let (mut forms, mut props, mut lost, mut unfit, mut types) = (0, 0, 0, Vec::new(), 0);
    let mut known = std::collections::HashMap::new();
    for sig in [b"ACTI", b"ARMO", b"BOOK", b"CONT", b"DOOR", b"FURN", b"MGEF", b"MISC", b"NPC_", b"QUST", b"WEAP", b"INFO"] {
        for g in s.forms_of(Sig(*sig)).into_iter().step_by(3) {
            let mut f = s.open_form(g).unwrap();
            if f.bytes(b"VMAD").is_none() {
                continue;
            }
            let v = f.vmad().unwrap_or_else(|e| panic!("{}: {e}", s.describe(g)));
            f.set_vmad(&v).unwrap();
            assert!(!f.is_changed(), "{}", s.describe(g));
            forms += 1;
            for x in &v.scripts {
                let name = String::from_utf8_lossy(&x.name).to_lowercase();
                let (decl, whole) = known.entry(name.clone()).or_insert_with(|| s.script_props(&name));
                for p in &x.properties {
                    props += 1;
                    let n = String::from_utf8_lossy(&p.name);
                    match decl.iter().find(|d| d.name.eq_ignore_ascii_case(&n)) {
                        None => lost += usize::from(*whole),
                        Some(d) if !d.fits(&p.value) => unfit.push(format!("{} {name}.{n}", s.describe(g))),
                        Some(d) => {
                            // The form is of the types offered for the property.
                            let PropKind::Form(sigs) = &d.kind else { continue };
                            for o in p.value.objects().iter().filter(|o| o.form != 0 && !o.is_alias()) {
                                if let Some((_, r)) = s.set.winner(GlobalId(o.form))
                                    && !sigs.is_empty()
                                    && !sigs.contains(&r.sig())
                                {
                                    types += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!("форм {forms}, свойств {props}, нет в скрипте {lost}, другого типа {}, форма не того типа {types}", unfit.len());
    assert!(forms > 1000 && lost * 20 < props && unfit.len() * 200 < props && types * 200 < props, "{unfit:?}");

    let sword = GlobalId(0x12EB7);
    let mut f = s.open_form(sword).unwrap();
    assert!(f.vmad().unwrap().scripts.is_empty());
    let mut v = f.vmad().unwrap();
    let gold = s.form_named(&[Sig(*b"MISC")], "gold001").unwrap();
    assert_eq!(s.form_typed(&[], "0000000F"), Some(gold));
    let value = Value::Object(Object::form(gold.0));
    v.scripts.push(Script {
        name: b"defaultSetStageOnPickup".to_vec(),
        flags: 0,
        properties: vec![Property { name: b"Gold001".to_vec(), flags: property_flag::EDITED, value }],
    });
    f.set_vmad(&v).unwrap();
    assert!(s.apply(&f).unwrap());
    let mut f = s.open_form(sword).unwrap();
    assert_eq!(f.vmad().unwrap(), v);
    v.scripts.clear();
    f.set_vmad(&v).unwrap();
    s.apply(&f).unwrap();
    assert_eq!(s.open_form(sword).unwrap().bytes(b"VMAD"), None);
    s.undo().unwrap();
    s.undo().unwrap();
    assert!(s.open_form(sword).unwrap().vmad().unwrap().scripts.is_empty());
}

/// Actors are put together: a head for those the CK makes FaceGen for, a body for everybody, every model is in Data.
#[test]
fn actor_looks() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    let (mut n, mut heads, mut bare, mut slowest) = (0, 0, Vec::new(), std::time::Duration::ZERO);
    for g in s.forms_of(Sig(*b"NPC_")).into_iter().step_by(61) {
        let t = Instant::now();
        let l = s.actor_look(g, 1).unwrap();
        slowest = slowest.max(t.elapsed());
        assert_eq!(l.error, None, "{}", s.describe(g));
        n += 1;
        heads += l.head.len();
        if l.body.is_empty() {
            bare.push(s.describe(g));
        }
        for m in l.body.iter().chain(&l.head) {
            let made = l.files.iter().any(|f| f.0 == m.path);
            assert!(made || s.fs.exists(&m.path), "{}: {}", s.describe(g), m.path);
        }
    }
    eprintln!("{n} актёров, голов {heads}, самый долгий {slowest:?}; без тела: {bare:?}");
    assert!(n > 60 && heads > n / 3 && bare.len() * 10 < n);
    // Ulfric: his head, torso, hands and boots of his own outfit.
    let l = s.actor_look(GlobalId(0x1414D), 1).unwrap();
    eprintln!("{:#?}", l.body.iter().map(|m| (&m.path, &m.hidden, m.body.as_ref().map(|b| b.weight))).collect::<Vec<_>>());
    assert!(l.head.len() == 1 && l.body.len() > 2);
}

/// Every race and every outfit has a picture, and the models of weapons are in Data.
#[test]
fn race_and_outfit_looks() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    let (mut heads, mut slowest, mut wrong, mut bare) = (0, std::time::Duration::ZERO, Vec::new(), Vec::new());
    let races = s.forms_of(Sig(*b"RACE"));
    let outfits = s.forms_of(Sig(*b"OTFT"));
    for (g, race) in races.iter().map(|g| (*g, true)).chain(outfits.iter().step_by(7).map(|g| (*g, false))) {
        let t = Instant::now();
        let l = if race { s.race_look(g, false, 1) } else { s.outfit_look(g, true, 1) }.unwrap();
        slowest = slowest.max(t.elapsed());
        heads += usize::from(race && !l.head.is_empty());
        wrong.extend(l.error.iter().map(|e| format!("{}: {e}", s.describe(g))));
        if l.body.is_empty() {
            bare.push(s.describe(g));
        }
        for m in &l.body {
            if !l.files.iter().any(|f| f.0 == m.path) && !s.fs.exists(&m.path) {
                wrong.push(format!("{}: {}", s.describe(g), m.path));
            }
        }
    }
    eprintln!("рас {}, голов {heads}, нарядов {}, самый долгий {slowest:?}; без тела {bare:?}\n{wrong:#?}", races.len(), outfits.len());
    // The default skin of the bare ones is for another race: their actors have skins of their own.
    assert!(heads > 20 && wrong.len() < 5 && bare.len() * 5 < races.len());
    let (mut armed, mut quivers, mut all) = (0, 0, 0);
    for g in s.forms_of(Sig(*b"NPC_")).into_iter().step_by(97) {
        let l = s.actor_look(g, 1).unwrap();
        let hung = |b: &str| l.body.iter().any(|m| m.body.as_ref().is_some_and(|x| x.holder.starts_with(b)));
        all += 1;
        armed += usize::from(hung("Weapon"));
        quivers += usize::from(hung("QUIVER"));
        assert!(l.body.iter().all(|m| l.files.iter().any(|f| f.0 == m.path) || s.fs.exists(&m.path)), "{}", s.describe(g));
    }
    eprintln!("из {all} актёров с оружием {armed}, с колчаном {quivers}");
    assert!(armed > 5 && quivers > 0);
}

/// Every report over the game's masters: rows have all the columns, and those that must find something do.
#[test]
fn reports() {
    use openck_session::Report::*;
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-session-test.esp".into()),
    })
    .unwrap();
    s.build_world().unwrap();
    // WhiterunExterior12.
    let place = GlobalId(0x95BB);
    let cell = Some(place);
    let some = s.world().unwrap().refs_in(place)[..3].to_vec();
    for (what, least) in [
        (CocData, 500), (Components, 50_000), (CellPlacements, 10), (ChosenPlacements, 3), (Models, 0), (Textures, 0), (Cells, 0), (Interiors, 0), (ModelSizes, 10_000),
        (Archives, 10), (Condition, 1000), (Locks, 500), (LeveledActors, 1000), (Water, 0), (MapMarkers, 300), (Rooms, 0), (CellNavmeshes, 0),
        (NavAudit, 3000), (Relationships, 100), (NeutralDialogue, 1000), (VoiceTotals, 100), (VoiceList, 1000), (PlayerDialogue, 1000),
        (Aliases, 1000), (SceneLines, 1000),
    ] {
        let at = Instant::now();
        let t = s.report(what, cell, &some).unwrap();
        let row = t.rows.get(t.rows.len() / 2).map(|r| r.cells.join(" | ")).unwrap_or_default();
        eprintln!("{what:?}: {} строк за {:.1?}: {}", t.rows.len(), at.elapsed(), row.chars().take(170).collect::<String>());
        assert!(t.rows.len() >= least, "{what:?}");
        assert!(t.rows.iter().all(|r| r.cells.len() == t.columns.len()), "{what:?}");
    }
}

/// What the menu NavMesh does with cells, on cells of Tamriel without a navmesh: both ways of generation, the passes, the
/// check and the removal.
#[test]
fn generated_navmeshes() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions { game: data.parent().unwrap().to_path_buf(), plugins: vec!["Skyrim.esm".into()], active: Active::New("OpenCK-nav-test.esp".into()) }).unwrap();
    let tamriel = GlobalId(0x3C);
    let bare = s.nav_bare_cells(tamriel).unwrap();
    eprintln!("без навмеша {} ячеек", bare.len());
    assert!(bare.len() > 100);
    let have = s.nav_cells(Some(tamriel), false).unwrap();
    assert!(have.len() > 5000 && bare.iter().all(|c| !have.contains(c)), "{}", have.len());
    let mut made = 0;
    for (k, own) in [false, true, true].into_iter().enumerate() {
        let mut how = s.nav_settings();
        how.own = own;
        how.cut.height_map = (k == 2).then_some(64.0);
        let mut left = 2;
        for cell in bare.iter().skip(k * 40).step_by(bare.len() / 7).copied() {
            let t = Instant::now();
            let b = match s.nav_generate(cell, &how, true) {
                Ok(d) => d.value,
                Err(e) => {
                    eprintln!("  {cell}: {e}");
                    continue;
                }
            };
            assert!(s.is_auto(b.navmesh) && b.triangles > 0);
            s.nav_finalize(cell).unwrap();
            let (left_to_make, _) = s.nav_unfinished(cell).unwrap();
            eprintln!("{cell} own {own} {:?}: {} треугольников, {:?}", how.cut.height_map, b.triangles, t.elapsed());
            assert_eq!(left_to_make, 0);
            for pass in openck_session::NavPass::ALL {
                let v = pass.value().map_or(0.0, |v| v.0);
                match s.nav_refine(cell, pass, v) {
                    Ok(d) => eprintln!("    {pass:?}: {:?}", d.value),
                    Err(e) => panic!("{pass:?}: {e}"),
                }
            }
            s.nav_remove(cell, true).unwrap();
            assert!(s.scene_navmeshes(cell).is_empty());
            made += 1;
            left -= 1;
            if left == 0 {
                break;
            }
        }
    }
    assert!(made >= 5, "{made}");
}

/// The files of distant LOD as the Render Window asks for them.
#[test]
fn lod_around_whiterun() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions { game: data.parent().unwrap().to_path_buf(), plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-lod-test.esp".into()) }).unwrap();
    s.build_world().unwrap();
    let of = s.lod_of(GlobalId(0x3C)).unwrap();
    assert_eq!(of.world, "Tamriel");
    let blocks = s.lod_blocks(&of, [5, -3], 140_000.0);
    let land = blocks.iter().filter(|b| b.land.is_some()).count();
    let trees = s.lod_tree_blocks(&of, [5, -3], 75_000.0);
    eprintln!("{} участков, земля у {land}, деревья у {}", blocks.len(), trees.len());
    assert!(land > 50 && blocks.iter().any(|b| b.objects.is_some()) && trees.len() > 20);
    // The blocks do not overlap.
    let mut seen = BTreeSet::new();
    for b in &blocks {
        for (x, y) in (b.x..b.x + b.level).flat_map(|x| (b.y..b.y + b.level).map(move |y| (x, y))) {
            assert!(seen.insert((x, y)), "{x}, {y}");
        }
    }
    // Whiterun has no settings of its own and shows its parent's.
    let city = s.world().unwrap().worlds.values().find(|w| w.edid == "WhiterunWorld").unwrap().id;
    assert_eq!(s.lod_of(city).unwrap().world, "Tamriel");
}

/// Max height data is written where it is lost, and only where it differs.
#[test]
fn max_heights() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions { game: data.parent().unwrap().to_path_buf(), plugins: vec!["Skyrim.esm".into()], active: Active::New("OpenCK-height-test.esp".into()) }).unwrap();
    s.build_world().unwrap();
    let w = s.world().unwrap().worlds.values().find(|w| w.edid == "WhiterunWorld").unwrap().id;
    let cells = s.max_height_cells(w).unwrap();
    assert!(cells.len() > 20, "{}", cells.len());
    let mut written = 0;
    for c in cells.iter().take(60) {
        let d = s.max_heights(*c).unwrap();
        written += usize::from(s.set.record(s.active, *c).is_some());
        assert_eq!(d != (0, 0), s.set.record(s.active, *c).is_some());
        assert_eq!(s.max_heights(*c).unwrap(), (0, 0));
    }
    let n = s.max_heights_world(w).unwrap();
    eprintln!("{} ячеек, переписано {written}, мир: {n}", cells.len());
    let rec = s.set.record(s.active, w).unwrap();
    let sigs: Vec<String> = rec.fields().unwrap().iter().map(|f| f.sig.to_string()).collect();
    assert_eq!(sigs.iter().filter(|x| *x == "MHDT").count(), 1);
    assert_eq!(rec.fields().unwrap().iter().find(|f| f.sig.0 == *b"MHDT").unwrap().data.len(), 2444);
}

/// Body colours, model bounds and land normals: what the menus bring up to date.
#[test]
fn upkeep() {
    let Some(data) = openck_testdata::data_dir() else { return };
    if !data.join("Dwarfsphere.esp").exists() {
        return;
    }
    let mut s = Session::open(&OpenOptions { game: data.parent().unwrap().to_path_buf(), plugins: vec![], active: Active::Existing("Dwarfsphere.esp".into()) }).unwrap();
    s.build_world().unwrap();
    let tints = s.tint_targets();
    eprintln!("цвет тела не тот у {}", tints.len());
    assert!(tints.len() < 60);
    for g in &tints {
        assert!(s.update_tint(*g).unwrap() && !s.update_tint(*g).unwrap());
    }
    assert!(s.tint_targets().is_empty());
    let bounds = s.bound_targets();
    let (mut done, mut bad) = (0, 0);
    for g in &bounds {
        match s.update_bounds(*g) {
            Ok(d) => done += usize::from(d),
            Err(e) => {
                eprintln!("  {g}: {e}");
                bad += 1;
            }
        }
    }
    eprintln!("границ нет у {}, посчитано {done}, не вышло {bad}", bounds.len());
    assert!(done > 30 && bad < 5);
    // Land of the game: little changes, and nothing the second time.
    let lands: Vec<GlobalId> = (0..6).filter_map(|x| s.world().unwrap().cell_at(GlobalId(0x3C), x, -8)).collect();
    let mut changed = 0;
    for c in &lands {
        changed += s.update_normals(*c).unwrap();
        assert_eq!(s.update_normals(*c).unwrap(), 0);
    }
    let own = s.land_targets().unwrap();
    eprintln!("ландшафтов изменено {changed} у {} ячеек, теперь своих {}", lands.len(), own.len());
    assert!(lands.len() == 6 && own.len() <= changed);
    while s.undo().unwrap().is_some() {}
    let sorted = |mut v: Vec<GlobalId>| {
        v.sort();
        v
    };
    assert_eq!((s.tint_targets(), sorted(s.bound_targets())), (tints.clone(), sorted(bounds.into_iter().filter(|g| !tints.contains(g)).collect())), "copies of the NPCs are gone");
}

/// Interiors of the game copied whole: every tenth, for a dozen seconds.
#[test]
fn cell_copies() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut s = Session::open(&OpenOptions {
        game: data.parent().unwrap().to_path_buf(),
        plugins: vec!["Update.esm".into()],
        active: Active::New("OpenCK-copy-test.esp".into()),
    })
    .unwrap();
    s.build_world().unwrap();
    let cells: Vec<GlobalId> = s.cell_rows(None).into_iter().filter(|c| !c.deleted).map(|c| c.form).collect();
    let t = Instant::now();
    let (mut n, mut refs, mut navs, mut doubles) = (0, 0, 0, 0);
    let mut slow = std::time::Duration::ZERO;
    for cell in cells.into_iter().step_by(10) {
        // At least three, however busy the computer is.
        if n > 2 && t.elapsed().as_secs() > 12 {
            break;
        }
        let one = Instant::now();
        let copy = s.duplicate_cell(cell).unwrap_or_else(|e| panic!("{}: {e}", s.describe(cell)));
        slow = slow.max(one.elapsed());
        let w = s.world().unwrap();
        let live = |c: GlobalId| w.refs_in(c).into_iter().filter(|g| !w.refs[g].deleted).collect::<BTreeSet<_>>();
        let (old, new) = (live(cell), live(copy));
        assert_eq!(old.len(), new.len(), "{}", s.describe(cell));
        // Nothing in the copy points into the original.
        for r in new.iter().map(|g| &w.refs[g]) {
            assert!(r.linked.iter().all(|l| !old.contains(&l.target)), "{}", s.describe(cell));
        }
        let meshes = w.navmeshes_in(copy).to_vec();
        assert_eq!(meshes.len(), w.navmeshes_in(cell).iter().filter(|g| !w.navmeshes[g].deleted).count());
        navs += meshes.len();
        refs += new.len();
        n += 1;
        if n % 4 == 0 {
            doubles += s.delete_duplicates(copy).unwrap().iter().filter(|d| d.kept.is_none()).count();
        }
    }
    eprintln!("{n} ячеек, {refs} ссылок, {navs} навмешей за {:?}, самая долгая {slow:?}; дублей {doubles}", t.elapsed());
    assert!(n > 2);
}

/// Models with a behavior and no sequences: the animations of the behavior put their nodes where the models have them.
#[test]
fn levers() {
    use openck_mesh::nif::play::behavior;
    use openck_mesh::nif::{Nif, Play, Tree};
    let paths = openck_testdata::existing(&["Skyrim - Meshes0.bsa", "Skyrim - Meshes1.bsa"]);
    if paths.len() < 2 {
        return;
    }
    let game = openck_testdata::data_dir().unwrap().parent().unwrap().to_path_buf();
    let s = Session::open(&OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let (mut models, mut played, mut found, mut near, mut all, mut named, mut voiced) = (0, 0, 0, 0, 0, 0, 0);
    let mut away = Vec::new();
    for path in paths {
        let a = openck_data::bsa::Archive::open(&path).unwrap();
        for i in 0..a.files.len() {
            let full = String::from_utf8_lossy(&a.path_of(i)).to_lowercase();
            if !full.ends_with(".nif") || ["facegendata", "\\lod\\", "\\terrain\\"].iter().any(|x| full.contains(x)) {
                continue;
            }
            let Ok(nif) = Nif::parse(&a.read(i).unwrap()) else { continue };
            let Some(p) = behavior(&nif).filter(|_| Play::read(&nif).is_ok_and(|p| p.acts.is_empty())) else { continue };
            models += 1;
            let (Ok(p), Ok(tree)) = (s.model_project(&p), Tree::read(&nif)) else { continue };
            let Some(c) = p.animations.iter().find_map(|x| s.clip(&p, &x.1).ok().map(|c| (x, c))) else { continue };
            let table = s.clip_table(&p).unwrap();
            named += p.animations.len();
            voiced += p.animations.iter().map(|x| table.events_of(&x.1, 1.0)).filter(|x| x.iter().any(|e| e.0.starts_with("SoundPlay"))).count();
            played += 1;
            let rest = tree.posed(&Default::default());
            let pose = c.1.pose_in(0.0, &rest);
            all += pose.len();
            let gaps: Vec<f32> = pose.iter().filter_map(|(n, t)| {
                let r = rest.get(n)?;
                Some((0..3).map(|k| (r.translation[k] - t.translation[k]).abs()).fold(0.0, f32::max))
            }).collect();
            found += gaps.len();
            near += gaps.iter().filter(|g| **g < 1.0).count();
            if gaps.iter().any(|g| *g > 50.0) {
                away.push(format!("{full} {}", c.0.0));
            }
        }
    }
    eprintln!("моделей {models}, с анимациями {played}, анимаций {named}, со звуком {voiced}; костей {all}, узлов с их именем {found}, на своём месте {near}; далеко у {}: {:?}", away.len(), &away[..away.len().min(8)]);
    assert!(played > 200 && found * 10 > all * 8 && near * 10 > found * 6);
}

/// What the files of the Idle Manager understand, and in which of them the Unload Event of the objects of animations is.
#[test]
fn events_of_idles() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let game = data.parent().unwrap().to_path_buf();
    let mut s = Session::open(&OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let (files, t) = (s.idles().files(), std::time::Instant::now());
    let all: Vec<_> = files.iter().map(|f| (f, s.behavior_events(f).unwrap_or_else(|e| panic!("{f}: {e}")))).collect();
    let first = all.iter().find(|x| x.1.iter().any(|e| e == "AnimObjectUnequip")).map(|x| x.0);
    eprintln!("{} files, {:?}, AnimObjectUnequip in {first:?}", all.len(), t.elapsed());
    assert!(all.len() > 30 && all.iter().all(|x| !x.1.is_empty()));
    assert!(first.is_some_and(|f| f.to_lowercase().contains("character")));
}

/// Every race plays its animations on its own skeleton; Event Data and Update Events of the races of the game.
#[test]
fn animations() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let game = data.parent().unwrap().to_path_buf();
    let mut s = Session::open(&OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
    let (mut n, mut clips, mut tables, mut hits, mut warned) = (0, 0, 0, 0, 0);
    for race in s.forms_of(Sig(*b"RACE")) {
        let name = s.editor_id(race);
        let Ok(p) = s.project_of(race, false) else {
            eprintln!("{name}: {:?}", s.project_of(race, false).map(|p| p.path));
            continue;
        };
        n += 1;
        assert!(!p.animations.is_empty(), "{name}");
        // A few of each, spread over the list.
        for (file, path) in p.animations.iter().step_by(p.animations.len() / 3 + 1) {
            match s.clip(&p, path) {
                Ok(c) => {
                    clips += 1;
                    let pose = c.pose(c.animation.duration * 0.5);
                    assert!(!pose.is_empty() && pose.values().all(|t| t.translation.iter().all(|x| x.is_finite() && x.abs() < 5000.0)), "{name} {file}");
                }
                Err(e) => eprintln!("{name}: {e}"),
            }
        }
        let form = s.open_form(race).unwrap();
        let events: Vec<(String, f32)> = s.attack_events(race).unwrap().into_iter().map(|e| (e.0, 1.0)).collect();
        let t = s.event_data(race, &events, &[]).unwrap();
        tables += usize::from(!t.sets.is_empty());
        warned += t.warnings.len();
        hits += t.rows.iter().filter(|r| matches!(r, openck_session::EventRow::Clip { .. })).count();
        let mut again = form.clone();
        if form.list("Attacks").is_some() {
            let (came, gone) = s.update_attacks(&mut again).unwrap();
            if name == "NordRace" || came + gone > 6 { eprintln!("{name}: +{came} −{gone}"); }
            assert_eq!(s.update_attacks(&mut again).unwrap(), (0, 0), "{name}");
        }
    }
    eprintln!("рас {n}, анимаций {clips}, таблиц {tables}, ударов {hits}, предупреждений {warned}");
    assert!(n > 60 && clips > 150 && tables > 60 && hits > 300);
    // Bones of the skeleton the body hangs on are those the animation moves.
    let nord = GlobalId(0x0001_3746);
    let p = s.project_of(nord, false).unwrap();
    let (_, path) = p.animations.iter().find(|a| a.0.eq_ignore_ascii_case("mt_idle.hkx")).unwrap();
    let c = s.clip(&p, path).unwrap();
    let pose = c.pose(0.5);
    let head = pose[&b"npc head [head]"[..]].translation;
    eprintln!("голова {head:?}, {} с, метки {:?}", c.animation.duration, c.notes());
    assert!((100.0..130.0).contains(&head[2]) && head[0].abs() < 15.0);
    // Ulfric: the mouth opens.
    let m = s.face_morphs(GlobalId(0x0001_414D));
    let far = |w: &[(&str, f32)]| m.moved(w).values().flatten().flatten().fold(0f32, |a, x| a.max(x.abs()));
    eprintln!("рот {}, веко {}, гнев {}", far(&[("BigAah", 1.0)]), far(&[("BlinkLeft", 1.0)]), far(&[("MoodAnger", 1.0)]));
    for x in ["BigAah", "BlinkLeft", "MoodAnger", "CombatShout", "LookUp", "OohQ"] {
        assert!(far(&[(x, 1.0)]) > 0.1, "{x}");
    }
}

/// The cells and the actors of locations against the lists of the CK's window.
#[test]
fn locations_of_the_ck() {
    let (Some(data), Some(dir)) = (openck_testdata::data_dir(), openck_testdata::ck_sample("2027-01-01-windows")) else { return };
    let game = data.parent().unwrap().to_path_buf();
    let mut s = Session::open(&OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active: Active::New("OpenCK-locations-test.esp".into()) }).unwrap();
    s.build_world().unwrap();
    let ids: std::collections::HashMap<String, GlobalId> = s.forms_of(Sig(*b"LCTN")).into_iter().map(|g| (s.editor_id(g), g)).collect();
    let text = std::fs::read_to_string(dir.join("locations.txt")).unwrap();
    let mut bad = 0;
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let (name, kind) = (w.next().unwrap(), w.next().unwrap());
        let want: BTreeSet<GlobalId> = w.map(|x| GlobalId(u32::from_str_radix(x, 16).unwrap())).collect();
        let cells = s.cells_of_location(ids[name]);
        let got: BTreeSet<GlobalId> = if kind == "Cells" { cells.iter().map(|c| c.0).collect() } else { s.actors_of_location(ids[name]).iter().map(|a| a.0).collect() };
        let hex = |v: &BTreeSet<GlobalId>, w: &BTreeSet<GlobalId>| v.difference(w).map(|g| format!("{:08X}", g.0)).collect::<Vec<_>>();
        let (more, less) = (hex(&got, &want), hex(&want, &got));
        eprintln!("{name} {kind}: {} лишние {more:?} нет {less:?}", want.len());
        bad += more.len() + less.len();
    }
    assert_eq!(bad, 0);
}
