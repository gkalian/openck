//! Particles, sky and water of all game models: blocks parse to the last byte, references lead where they should. The
//! meaning of fields is checked independently: a modifier knows its system, order, shares and times are within
//! reasonable bounds.

use std::collections::BTreeMap;

use openck_data::bsa::Archive;
use openck_mesh::nif::particles::{Action, Effect, effect, systems};
use openck_mesh::nif::{BS_VERSION_SSE, Nif};

#[test]
fn all_models() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let mut parsed: BTreeMap<String, usize> = BTreeMap::new();
    let mut errors: BTreeMap<String, String> = BTreeMap::new();
    let (mut n, mut placed, mut data_ok, mut links, mut target, mut mods) = (0, 0, 0, 0, 0, 0);
    let (mut sane, mut emitters, mut colors, mut color_ok, mut owned) = (0, 0, 0, 0, 0);
    let mut sky: BTreeMap<u32, usize> = BTreeMap::new();
    for name in ["Skyrim - Meshes0.bsa", "Skyrim - Meshes1.bsa", "Dwarfsphere.bsa", "legacyorsinium.bsa"] {
        let Ok(a) = Archive::open(data.join(name)) else { continue };
        for i in 0..a.files.len() {
            let path = String::from_utf8_lossy(&a.path_of(i)).into_owned();
            if !path.ends_with(".nif") {
                continue;
            }
            let Ok(f) = Nif::parse(&a.read(i).unwrap()) else { continue };
            if f.header.bs_version != BS_VERSION_SSE {
                continue;
            }
            n += 1;
            for b in &f.blocks {
                match effect(b) {
                    Ok(None) => {}
                    Err(e) => drop(errors.insert(b.type_name.clone(), format!("{path}: {e}"))),
                    Ok(Some(e)) => {
                        *parsed.entry(b.type_name.clone()).or_default() += 1;
                        if let Effect::Sky(s) = e {
                            *sky.entry(s.kind).or_default() += 1;
                        }
                    }
                }
            }
            for s in systems(&f).unwrap_or_default() {
                placed += 1;
                data_ok += usize::from(s.data.is_some());
                let kind = |r: i32| usize::try_from(r).ok().and_then(|i| f.blocks.get(i)).map_or("", |b| &b.type_name[..]);
                links += usize::from(kind(s.system.shader).ends_with("ShaderProperty") || s.system.shader == -1);
                owned += usize::from(s.modifiers.len() == s.system.modifiers.len());
                for m in &s.modifiers {
                    mods += 1;
                    target += usize::from(m.target == s.block as i32);
                    match &m.action {
                        Action::Emit(e) => {
                            emitters += 1;
                            let ok = |v: f32, lo: f32, hi: f32| v.is_finite() && v >= lo && v <= hi;
                            sane += usize::from(
                                ok(e.life[0], 0.0, 600.0)
                                    && ok(e.radius[0], 0.0, 5000.0)
                                    && ok(e.declination[0], -10.0, 10.0)
                                    && ok(e.color[3], 0.0, 1.0),
                            );
                        }
                        Action::Color { colors: c, fade, .. } => {
                            colors += 1;
                            let unit = |x: &f32| (0.0..=1.0).contains(x);
                            color_ok += usize::from(c.iter().all(|c| unit(&c[3])) && fade.iter().all(unit));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    for (t, n) in &parsed {
        eprintln!("  {t} {n}");
    }
    eprintln!("моделей {n}, систем на месте {placed}: с данными {data_ok}, шейдер верный {links}, все модификаторы прочитаны {owned}");
    eprintln!("модификаторов {mods}, знают свою систему {target}; излучателей {emitters}, правдоподобны {sane}; цветов {colors}, верны {color_ok}; небо {sky:?}");
    errors.iter().for_each(|e| eprintln!("  ОШИБКА {e:?}"));
    assert!(errors.is_empty());
    assert!(placed > 1500 && data_ok == placed && links == placed);
    assert!(target * 100 >= mods * 99 && sane * 100 >= emitters * 97 && color_ok * 100 >= colors * 95);
}
