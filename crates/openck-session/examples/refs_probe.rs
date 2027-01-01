//! Builds a small plugin with filled forms and references for checking in the CK that it reads what OpenCK writes
//! (docs/ck/user-requests.md): a door, a water, a light, and copies of a few forms with changed numbers.
//! `cargo run --release -p openck-session --example refs_probe -- <game folder> <out.esp>`: the plugin is saved into the
//! Data of that folder and copied to `out.esp`; give a folder of hard links, not the game itself.

use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::*;
use openck_world::Transform;

const NAME: &str = "OpenCK_Refs.esp";
/// XTestGrantInt5: an interior with seven references.
const ROOM: GlobalId = GlobalId(0xF7631);
const FLOOR: GlobalId = GlobalId(0x5D17C);
/// Water1024Creek.
const WATER: GlobalId = GlobalId(0x15428);

type Any<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn at(x: f32, y: f32, z: f32) -> Transform {
    Transform { pos: [6000.0 + x, y, z], rot: [0.0; 3], scale: 1.0 }
}

fn by_name(s: &mut Session, sig: &[u8; 4], edid: &str) -> Any<GlobalId> {
    Ok(s.rows(Sig(*sig)).iter().find(|r| r.edid == edid).ok_or_else(|| format!("нет {edid}"))?.form)
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Edit a form and put it into the plugin.
fn edit(s: &mut Session, g: GlobalId, f: impl FnOnce(&mut Session, &mut Form) -> Result<()>) -> Any<()> {
    let mut form = s.open_form(g)?;
    f(s, &mut form)?;
    if !s.apply(&form)? {
        return Err(format!("{g}: ничего не изменилось").into());
    }
    Ok(())
}

/// A new form with everything the form `from` has, but for the name and the numbers `f` changes.
fn copy(s: &mut Session, sig: &[u8; 4], from: &str, to: &str, f: impl FnOnce(&mut Form) -> Result<()>) -> Any<GlobalId> {
    let old = by_name(s, sig, from)?;
    let old = s.open_form(old)?;
    let g = s.create(Sig(*sig), to)?;
    edit(s, g, |_, form| {
        form.value = old.value.clone();
        form.set_bytes(b"EDID", Some(&[to.as_bytes(), b"\0"].concat()))?;
        let full = form.path(b"FULL").expect("FULL");
        form.set_text(&full, format!("{to} name").into_bytes())?;
        f(form)
    })?;
    Ok(g)
}

/// Put `data` into the subrecord at byte `at`.
fn patch(form: &mut Form, sig: &[u8; 4], at: usize, data: &[u8]) -> Result<()> {
    let mut d = form.bytes(sig).expect("подзапись есть");
    d[at..at + data.len()].copy_from_slice(data);
    form.set_bytes(sig, Some(&d))
}

fn main() -> Any<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [game, out] = &args[..] else { return Err("refs_probe <game folder> <out.esp>".into()) };
    let _ = std::fs::remove_file(std::path::Path::new(game).join("Data").join(NAME));
    let mut s = Session::open(&OpenOptions { game: game.into(), plugins: vec!["Update.esm".into()], active: Active::New(NAME.into()) })?;

    for x in 0..4 {
        for y in 0..2 {
            s.place_ref(FLOOR, ROOM, at(x as f32 * 256.0, y as f32 * 256.0, 0.0))?;
        }
    }

    // Two doors that lead to each other, one of them locked.
    let key = by_name(&mut s, b"KEYM", "WhiterunJailKey")?;
    let base = by_name(&mut s, b"DOOR", "FarmhouseDoor01")?;
    let a = s.place_ref(base, ROOM, at(0.0, 256.0, 0.0))?;
    let b = s.place_ref(base, ROOM, at(768.0, 256.0, 0.0))?;
    edit(&mut s, a, |s, f| {
        s.lead_to(f, Some(b))?;
        let mut lock = vec![0; 20];
        lock[0] = 50;
        lock[4..8].copy_from_slice(&key.0.to_le_bytes());
        f.set_bytes(b"XLOC", Some(&lock))
    })?;
    // The other side is led back by the same step.
    assert_eq!(s.open_form(b)?.teleport().and_then(|t| t.door), Some(a));

    // Water that flows, and what it reflects.
    let water = s.place_ref(WATER, ROOM, at(384.0, 128.0, 20.0))?;
    edit(&mut s, water, |_, f| {
        f.set_bytes(b"XWCN", Some(&3_u32.to_le_bytes()))?;
        f.set_bytes(b"XWCU", Some(&floats(&[0.5, -0.25, 0.0, 0.0, 0.0, 0.0, 0.75, 0.0, 0.0, 0.0, 0.0, 0.0])))
    })?;
    s.hold(water, Hold::Reflection, b, true)?;

    // A lamp with numbers of its own that lights the water.
    let lamp = s.rows(Sig(*b"LIGH")).iter().find(|r| r.edid.starts_with("DefaultWhite")).ok_or("нет лампы")?.form;
    let lamp = s.place_ref(lamp, ROOM, at(384.0, 200.0, 180.0))?;
    edit(&mut s, lamp, |_, f| {
        f.set_bytes(b"XRDS", Some(&floats(&[100.0])))?;
        f.set_bytes(b"XLIG", Some(&floats(&[10.0, 0.5, 0.0, 2.0, 0.0])))
    })?;
    s.hold(water, Hold::Light, lamp, true)?;

    // What no file of the game has: a teleport place of another reference, the time left of a torch, primitives of each shape,
    // one of them changed afterwards.
    edit(&mut s, b, |_, f| f.set_link(b"XRTM", Some(lamp)))?;
    let torch = by_name(&mut s, b"LIGH", "Torch01")?;
    let torch = s.place_ref(torch, ROOM, at(128.0, 200.0, 40.0))?;
    edit(&mut s, torch, |_, f| f.set_bytes(b"XTIM", Some(&floats(&[77.5]))))?;
    let trigger = by_name(&mut s, b"ACTI", "defaultBlankTrigger")?;
    for (i, shape) in [Shape::Box, Shape::Sphere, Shape::Box].into_iter().enumerate() {
        let t = s.place_primitive(PrimitiveKind::Trigger(trigger), shape, [40.0, 50.0, 60.0], ROOM, at(i as f32 * 200.0, 400.0, 60.0))?;
        if i == 2 {
            edit(&mut s, t, |_, f| patch(f, b"XPRM", 28, &(Shape::Sphere as u32).to_le_bytes()))?;
        }
    }
    // Places for the shots: `ck-drive/shots.py` turns them into PMIS and the like.
    for i in 0..8 {
        s.place_ref(FLOOR, ROOM, at(i as f32 * 64.0, -200.0, 0.0))?;
    }

    copy(&mut s, b"WEAP", "IronSword", "OpenCKSword", |f| patch(f, b"DATA", 0, &[&777_u32.to_le_bytes()[..], &floats(&[12.5]), &33_u16.to_le_bytes()].concat()))?;
    copy(&mut s, b"ARMO", "ArmorIronCuirass", "OpenCKCuirass", |f| patch(f, b"DNAM", 0, &4500_u32.to_le_bytes()))?;
    copy(&mut s, b"ALCH", "RestoreHealth01", "OpenCKPotion", |f| patch(f, b"DATA", 0, &floats(&[1.5])))?;
    copy(&mut s, b"SPEL", "Flames", "OpenCKFlames", |_| Ok(()))?;
    copy(&mut s, b"CONT", "BarrelFood01", "OpenCKBarrel", |f| patch(f, b"DATA", 1, &floats(&[25.0])))?;
    copy(&mut s, b"NPC_", "Lydia", "OpenCKLydia", |_| Ok(())).or_else(|_| copy(&mut s, b"NPC_", "HousecarlWhiterun", "OpenCKLydia", |_| Ok(())))?;

    let saved = s.save(false)?;
    println!("{:#?}", saved.report);
    if !saved.written {
        return Err("не записан".into());
    }
    std::fs::copy(&saved.path, out)?;
    Ok(())
}
