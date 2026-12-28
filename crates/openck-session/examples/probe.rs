//! Builds the plugin for checking in the CK and in the game what the tests cannot see (docs/ck/user-requests.md).
//! `cargo run --release -p openck-session --example probe -- <game folder> <out.esp>`: the plugin is saved into the Data
//! of that folder and copied to `out.esp`; give a folder of hard links, not the game itself.

use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::*;
use openck_world::Transform;
use openck_world::region::{Area, Weather, data_kind};

const NAME: &str = "OpenCK_Probe.esp";
const TAMRIEL: GlobalId = GlobalId(0x3C);
/// XTestGrantInt5: an interior with seven references and no navmesh; its COC marker.
const ROOM: GlobalId = GlobalId(0xF7631);
const MARKER: GlobalId = GlobalId(0xF7634);
/// WRIntFloorMid01, 256 × 256.
const FLOOR: GlobalId = GlobalId(0x5D17C);
/// The floor stands aside from what the cell has.
const AT: [f32; 3] = [6000.0, 0.0, 0.0];

type Any<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn at(x: f32, y: f32, z: f32) -> Transform {
    Transform { pos: [AT[0] + x, AT[1] + y, AT[2] + z], rot: [0.0; 3], scale: 1.0 }
}

fn by_name(s: &mut Session, sig: &[u8; 4], edid: &str) -> Any<GlobalId> {
    Ok(s.rows(Sig(*sig)).iter().find(|r| r.edid == edid).ok_or(edid)?.form)
}

fn main() -> Any<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [game, out] = &args[..] else { return Err("probe <game folder> <out.esp>".into()) };
    let _ = std::fs::remove_file(std::path::Path::new(game).join("Data").join(NAME));
    let mut s = Session::open(&OpenOptions { game: game.into(), plugins: vec!["Update.esm".into()], active: Active::New(NAME.into()) })?;
    interior(&mut s)?;
    exterior(&mut s)?;
    let saved = s.save(false)?;
    println!("{:#?}", saved.report);
    if !saved.written {
        return Err("не записан".into());
    }
    std::fs::copy(&saved.path, out)?;
    Ok(())
}

fn interior(s: &mut Session) -> Any<()> {
    let mut floor = Vec::new();
    // Two halls of 3 × 3 pieces, side by side along X.
    for x in 0..6 {
        for y in 0..3 {
            floor.push(s.place_ref(FLOOR, ROOM, at(x as f32 * 256.0, y as f32 * 256.0, 0.0))?);
        }
    }
    s.move_refs(&[(MARKER, at(-60.0, 256.0, 8.0))])?;
    let lights: Vec<_> = s.rows(Sig(*b"LIGH")).iter().filter(|r| r.edid.starts_with("DefaultWhite") || r.edid.starts_with("DefaultWarm")).map(|r| (r.edid.clone(), r.form)).collect();
    let light = lights.first().ok_or("нет лампы")?;
    println!("lamp {}", light.0);
    let light = light.1;
    for x in [256.0, 1024.0] {
        s.place_ref(light, ROOM, at(x, 256.0, 200.0))?;
    }

    let hall = |s: &mut Session, x| s.place_primitive(PrimitiveKind::Room, Shape::Box, [384.0, 384.0, 300.0], ROOM, at(x, 256.0, 200.0));
    let (a, b) = (hall(s, 256.0)?, hall(s, 1024.0)?);
    let portal = s.place_portal(&[a, b], ROOM, [64.0; 3])?;
    let blank = by_name(s, b"ACTI", "defaultBlankTrigger")?;
    let trigger = s.place_primitive(PrimitiveKind::Trigger(blank), Shape::Box, [64.0; 3], ROOM, at(256.0, 256.0, 64.0))?;
    // An unseen wall before the marker, and a hole in the navmesh of the second hall.
    let wall = s.place_primitive(PrimitiveKind::Collision, Shape::Box, [16.0, 100.0, 100.0], ROOM, at(60.0, 256.0, 100.0))?;
    let cut = s.place_primitive(PrimitiveKind::NavCut, Shape::Box, [128.0, 128.0, 64.0], ROOM, at(1024.0, 256.0, 32.0))?;

    let how = s.nav_settings();
    let nav = s.nav_generate_on(ROOM, &floor, &how)?;
    println!("navmesh {:?}", nav.value);
    println!("final {:?}", s.nav_finalize(ROOM)?.value);
    let show: Vec<_> = s.scene_navmeshes(ROOM).iter().map(|n| (n.form, n.triangles.len())).collect();
    println!("navmeshes {show:?}, rooms {a} {b}, portal {portal}, trigger {trigger}, wall {wall}, cut {cut}");
    let animals = [(by_name(s, b"NPC_", "EncChicken")?, 0.0), (by_name(s, b"NPC_", "EncGoatDomestic")?, 900.0)];
    for (npc, x) in animals {
        for i in 0..3 {
            s.place_ref(npc, ROOM, at(x + 180.0 * i as f32, 420.0, 8.0))?;
        }
    }

    // Four barrels of food become mead.
    let (food, mead) = (by_name(s, b"CONT", "BarrelFood01")?, by_name(s, b"CONT", "MeadBarrel02")?);
    for i in 0..4 {
        s.place_ref(food, ROOM, at(100.0 + 110.0 * i as f32, -60.0, 6.0))?;
    }
    println!("replaced {}", s.replace_bases(&[(food, mead)], &Scope::Cell(ROOM))?);

    // As the palette puts them: turned and sized at random.
    let bucket = by_name(s, b"MISC", "Bucket02a")?;
    let mut item = PaletteItem { object: Some(bucket), scale: Spread { value: 1.25, around: 0.5 }, ..Default::default() };
    item.turn[2] = Spread { value: 0.0, around: std::f32::consts::PI };
    for i in 0..6 {
        let k = i as f32 / 2.5 - 1.0;
        let p = at(820.0 + 90.0 * i as f32, -60.0, 6.0).pos;
        s.place_ref(bucket, ROOM, item.stand(p, [0.0, 0.0, 1.0], [0.0, k, 0.0, 0.0, 0.0, -k]))?;
    }
    Ok(())
}

fn exterior(s: &mut Session) -> Any<()> {
    // The bottom of the sea south of WinterWarExterior04 (42, 15) rises out of the water.
    // As high as the steps to the cells around allow.
    let mut last = None;
    for up in (0..=60).rev().map(|i| i as f32 * 8.0) {
        let m = CellMove { world: TAMRIEL, from: [(42, 13); 2], to: (42, 14), up, refs: true, land: true };
        match s.move_cells(&m) {
            Ok(n) => {
                println!("moved {n:?} up {up}");
                last = None;
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    if let Some(e) = last {
        return Err(e.into());
    }

    let mut r = RegionForm::new(Some(TAMRIEL), "OpenCKProbeRegion".into(), [255, 0, 255]);
    let (w, e, b, t) = (41.0 * 4096.0 + 200.0, 43.0 * 4096.0 - 200.0, 14.0 * 4096.0 + 200.0, 16.0 * 4096.0 - 200.0);
    r.areas.push(Area { falloff: 1024, points: Some(vec![[w, b], [w, t], [e, t], [e, b]]) });
    let rain = by_name(s, b"WTHR", "SkyrimStormRain")?;
    let grass = by_name(s, b"GRAS", "TundraGrass01")?;
    let mut d = RegionData::new(data_kind::WEATHER);
    (d.priority, d.overrides) = (100, true);
    d.part = RegionPart::Weather(Some(vec![Weather { weather: rain.0, chance: 100, global: 0 }]));
    r.enable(d);
    let mut d = RegionData::new(data_kind::GRASS);
    d.part = RegionPart::Grass(Some(vec![region::Grass { grass: grass.0, texture: 0 }]));
    r.enable(d);
    let done = s.region_save(&r)?;
    println!("region {done:?}, cells {}", s.region_cells(done.form)?.len());
    Ok(())
}
