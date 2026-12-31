//! Builds a plugin with a region for checking in the CK (docs/formats/regions.md): two cells of Tamriel, a row of the Objects
//! tab with a different number in every field, a row under it, a row of its own, and grass.
//! `cargo run --release -p openck-session --example region_probe -- <game folder> <out.esp>`: the plugin is saved into the
//! Data of that folder and copied to the file.

use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::*;
use openck_world::region::{self, Area, data_kind};

const NAME: &str = "OpenCK_Region.esp";
const TAMRIEL: GlobalId = GlobalId(0x3C);

type Any<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn by_name(s: &mut Session, sig: &[u8; 4], edid: &str) -> Any<GlobalId> {
    Ok(s.rows(Sig(*sig)).iter().find(|r| r.edid == edid).ok_or(edid)?.form)
}

fn main() -> Any<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [game, out] = &args[..] else { return Err("region_probe <game folder> <out.esp>".into()) };
    let _ = std::fs::remove_file(std::path::Path::new(game).join("Data").join(NAME));
    let mut s = Session::open(&OpenOptions { game: game.into(), plugins: vec!["Skyrim.esm".into()], active: Active::New(NAME.into()) })?;
    let mut r = RegionForm::new(Some(TAMRIEL), "OpenCKRegion".into(), [255, 0, 255]);
    let (w, e, b, t) = (41.0 * 4096.0 + 200.0, 43.0 * 4096.0 - 200.0, 14.0 * 4096.0 + 200.0, 15.0 * 4096.0 - 200.0);
    r.areas.push(Area { falloff: 1024, points: Some(vec![[w, b], [w, t], [e, t], [e, b]]) });
    let names = ["RockM01", "RockS01", "RockL01"];
    let mut rows = Vec::new();
    for (i, n) in names.iter().enumerate() {
        let mut o = region_object(by_name(&mut s, b"STAT", n)?);
        o.density = [40.0, 60.0, 20.0][i];
        o.radius = [300, 70, 900][i];
        rows.push(o);
    }
    let o = &mut rows[0];
    (o.clustering, o.slope, o.parent_radius) = (12, [3, 77], 34);
    (o.height, o.sink, o.size, o.angle) = ([-15000.0, 21000.0], [13.0, 5.0], 0.25, [11, 22, 180]);
    let o = &mut rows[1];
    (o.parent, o.parent_radius) = (0, 250);
    let mut d = RegionData::new(data_kind::OBJECTS);
    (d.priority, d.overrides) = (61, true);
    d.part = RegionPart::Objects(Some(rows));
    r.enable(d);
    let mut d = RegionData::new(data_kind::GRASS);
    let texture = s.forms_of(Sig(*b"LTEX"))[0];
    d.part = RegionPart::Grass(Some(vec![region::Grass { grass: by_name(&mut s, b"GRAS", "TundraGrass01")?.0, texture: texture.0 }]));
    r.enable(d);
    let done = s.region_save(&r)?;
    println!("region {done:?}, cells {}", s.region_cells(done.form)?.len());
    let saved = s.save(false)?;
    if !saved.written {
        return Err(format!("{:#?}", saved.report).into());
    }
    std::fs::copy(&saved.path, out)?;
    println!("texture {texture}; {} objects of ours", s.region_generate(done.form, 1)?.len());
    Ok(())
}
