//! Builds a plugin with navmeshes and landscape edited in every way for checking in the CK (docs/ck/ck-overview.md): its
//! log tells what is wrong with the links of navmeshes.
//! `cargo run --release -p openck-session --example world_probe -- <game folder> <out.esp>`: the plugin is saved into the
//! Data of that folder and copied to `out.esp`; give a folder of hard links, not the game itself.

use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::*;
use openck_world::Transform;

const NAME: &str = "OpenCK_World.esp";
const TAMRIEL: GlobalId = GlobalId(0x3C);
/// WRIntFloorMid01, 256 × 256.
const FLOOR: GlobalId = GlobalId(0x5D17C);
/// SHouseIntDoor02Load.
const DOOR: GlobalId = GlobalId(0x36165);
/// RobbersGorge01, and its navmesh with a door and a transition.
const GORGE_MESH: GlobalId = GlobalId(0xEE381);

type Any<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn at(x: f32, y: f32, z: f32, turn: f32) -> Transform {
    Transform { pos: [x, y, z], rot: [0.0, 0.0, turn], scale: 1.0 }
}

fn show(s: &Session, what: &str, cell: GlobalId) {
    for m in s.scene_navmeshes(cell) {
        let n = |f: &dyn Fn(&NavTriangle) -> bool| m.triangles.iter().filter(|t| f(t)).count();
        let links = m.triangles.iter().filter(|t| t.live).flat_map(|t| t.edges).filter(|e| matches!(e, NavEdge::Portal | NavEdge::Ledge { .. })).count();
        println!("{what} {cell} {}: {} triangles, {} deleted, {links} links, {} at doors, {} with cover", m.form, m.triangles.len(), n(&|t| !t.live), n(&|t| t.door()), n(&|t| t.live && t.cover & 0xFFF != 0));
    }
}

fn main() -> Any<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [game, out] = &args[..] else { return Err("world_probe <game folder> <out.esp>".into()) };
    let _ = std::fs::remove_file(std::path::Path::new(game).join("Data").join(NAME));
    let mut s = Session::open(&OpenOptions { game: game.into(), plugins: vec!["Update.esm".into()], active: Active::New(NAME.into()) })?;
    let mut cells = rooms(&mut s)?;
    cells.push(gorge(&mut s)?);
    cells.extend(wilds(&mut s)?);
    land(&mut s)?;
    let saved = s.save(false)?;
    println!("{:#?}", saved.report);
    if !saved.written {
        return Err("not written".into());
    }
    println!("cut-off pieces {}", saved.navmeshes);
    s.build_world()?;
    cells.iter().for_each(|c| show(&s, "saved", *c));
    std::fs::copy(&saved.path, out)?;
    Ok(())
}

/// Two new interiors with a door between them: a navmesh of Recast, and one of objects; in the first a floor apart.
fn rooms(s: &mut Session) -> Any<Vec<GlobalId>> {
    let mut rooms = Vec::new();
    let mut doors = Vec::new();
    for name in ["OpenCKRoomA", "OpenCKRoomB"] {
        let room = s.create(Sig(*b"CELL"), name)?;
        let mut floor = Vec::new();
        for i in 0..12 {
            floor.push(s.place_ref(FLOOR, room, at((i % 4) as f32 * 256.0, (i / 4) as f32 * 256.0, 0.0, 0.0))?);
        }
        if name.ends_with('A') {
            // A floor apart and a step higher.
            for i in 0..4 {
                floor.push(s.place_ref(FLOOR, room, at(1600.0 + (i % 2) as f32 * 256.0, (i / 2) as f32 * 256.0, 160.0, 0.0))?);
            }
        }
        doors.push(s.place_ref(DOOR, room, at(384.0, -96.0, 0.0, 0.0))?);
        rooms.push((room, floor));
    }
    let mut f = s.open_form(doors[0])?;
    s.lead_to(&mut f, Some(doors[1]))?;
    s.apply(&f)?;
    for (i, (room, floor)) in rooms.iter().enumerate() {
        let how = s.nav_settings();
        let made = if i == 0 { s.nav_generate(*room, &how, false)?.value } else { s.nav_generate_on(*room, floor, &how)?.value };
        println!("{made:?}, final {:?}, cover {}", s.nav_finalize(*room)?.value, s.nav_cover(*room)?.value);
    }
    // A hole with a vertex moved, a turned edge, flags.
    let m = s.scene_navmeshes(rooms[1].0).remove(0);
    s.nav_flag(&[(m.form, 0)], NavFlag::Preferred)?;
    s.nav_delete(&[(m.form, m.triangles.len() / 2)], &[])?;
    Ok(rooms.into_iter().map(|r| r.0).collect())
}

/// Triangles of a master's navmesh deleted so that it falls into two: the numbers of the others stay (ADR-0008).
fn gorge(s: &mut Session) -> Any<GlobalId> {
    s.build_world()?;
    let cell = s.world().ok_or("no world")?.navmeshes[&GORGE_MESH].cell;
    let gone: Vec<_> = [4, 33, 34, 35, 36, 37, 38].map(|t| (GORGE_MESH, t)).into();
    println!("gorge: {} triangles cut off", s.nav_delete(&gone, &[])?.unreached);
    Ok(cell)
}

/// An exterior navmesh cut along its middle, finalized.
fn wilds(s: &mut Session) -> Any<Vec<GlobalId>> {
    s.build_world()?;
    let mut out = Vec::new();
    for (x, y) in [(5, -3), (-20, 4), (10, 12)] {
        let Some(cell) = s.world().ok_or("no world")?.cell_at(TAMRIEL, x, y) else { continue };
        let Some(m) = s.scene_navmeshes(cell).into_iter().max_by_key(|m| m.triangles.len()) else { continue };
        let middle = (x as f32 + 0.5) * 4096.0;
        let over = |t: &NavTriangle| {
            let side = t.vertices.map(|v| m.vertices[usize::from(v)][0] < middle);
            side.contains(&true) && side.contains(&false)
        };
        let gone: Vec<_> = (0..m.triangles.len()).filter(|t| m.triangles[*t].live && over(&m.triangles[*t])).map(|t| (m.form, t)).collect();
        show(s, "before", cell);
        let cut = s.nav_delete(&gone, &[])?.unreached;
        println!("({x}, {y}): {} deleted, {cut} cut off, final {:?}", gone.len(), s.nav_finalize(cell)?.value);
        out.push(cell);
    }
    Ok(out)
}

/// A hill where four cells meet, and a landscape for a cell without one.
fn land(s: &mut Session) -> Any<()> {
    s.build_world()?;
    let world = s.rows(Sig(*b"WRLD")).iter().find(|r| r.edid == "CWTestHold").ok_or("CWTestHold")?.form;
    let w = s.world().ok_or("no world")?;
    let (hill, bare) = (w.cell_at(TAMRIEL, 20, 20).ok_or("(20, 20)")?, w.cell_at(world, 5, 0).ok_or("(5, 0)")?);
    let p = [20.0 * 4096.0, 20.0 * 4096.0];
    let mut k = s.land_begin(hill, LandTool::Raise)?;
    s.land_draw(&mut k, Brush { radius: 1200.0, falloff: 1.0 }, p, p, 400.0)?;
    println!("hill {}", s.land_commit(k)?);
    s.create_land(bare)?;
    Ok(())
}
