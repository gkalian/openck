//! What moves the particles of the game's models, and where paths are: `particle_stats <archive.bsa>…`.
use std::collections::BTreeMap;

use openck_data::bsa::Archive;
use openck_mesh::nif::animation::{Interpolator, Part, Target, part};
use openck_mesh::nif::particles::{Action, Shape, systems};
use openck_mesh::nif::Nif;
use openck_mesh::nif::blocks::Ref;

fn main() {
    let mut n: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for path in std::env::args().skip(1) {
        let a = Archive::open(&path).unwrap();
        for i in 0..a.files.len() {
            let full = String::from_utf8_lossy(&a.path_of(i)).to_lowercase();
            if !full.ends_with(".nif") || full.contains("facegendata") || full.contains("\\lod\\") || full.contains("\\terrain\\") {
                continue;
            }
            let Ok(nif) = Nif::parse(&a.read(i).unwrap()) else { continue };
            let has = |t: &str| nif.blocks.iter().any(|b| b.type_name == t);
            if !nif.blocks.iter().any(|b| b.type_name.ends_with("ParticleSystem") || b.type_name == "NiPathInterpolator") {
                continue;
            }
            let mut add = |k: String| {
                let e = n.entry(k).or_insert_with(|| (0, full.clone()));
                e.0 += 1;
            };
            let kind = if has("NiControllerSequence") { "with sequences" } else { "without" };
            add(format!("model {kind}"));
            let at = |r: Ref| usize::try_from(r).ok().and_then(|i| nif.blocks.get(i));
            let get = |r: Ref| at(r).and_then(|b| part(b).ok()?);
            let of = |r: Ref| get(r).and_then(|p| if let Part::Interpolator(i) = p { Some(i) } else { None });
            let short = |i: &Option<Interpolator>| match i {
                Some(Interpolator::Blend) => "blend",
                Some(Interpolator::Path { .. }) => "PATH",
                Some(_) => "keys",
                None => "none",
            };
            for b in &nif.blocks {
                match part(b) {
                    Ok(Some(Part::Interpolator(Interpolator::Path { flags, axis, bank_direction, max_bank, smoothing, path, percent }))) => {
                        add(format!("path flags {flags:#x} axis {axis} bank {bank_direction} {max_bank} smooth {smoothing} data {} percent {}", path >= 0, percent >= 0));
                    }
                    Ok(Some(Part::Sequence(s))) => {
                        for c in &s.blocks {
                            let kind = String::from_utf8_lossy(nif.string(c.kind).unwrap_or_default()).into_owned();
                            let i = of(c.interpolator);
                            if kind.contains("PSys") || matches!(i, Some(Interpolator::Path { .. })) {
                                add(format!("track {kind} {}", short(&i)));
                            }
                        }
                    }
                    Ok(Some(Part::Controller(c))) => {
                        let i = of(c.interpolator);
                        if matches!(i, Some(Interpolator::Path { .. })) {
                            add(format!("free {} PATH", b.type_name));
                        }
                    }
                    _ => {}
                }
            }
            for s in systems(&nif).unwrap() {
                add(format!("system {} world {} hidden {}", nif.blocks[s.block].type_name, s.system.world_space, s.hidden));
                let shader = at(s.system.shader).map_or("none", |b| &b.type_name);
                add(format!("shader {shader}"));
                let mut next = s.system.controller;
                for _ in 0..40 {
                    let Some(Part::Controller(c)) = get(next) else { break };
                    add(format!("own {} {} cycle {}", at(next).unwrap().type_name, short(&of(c.interpolator)), c.flags >> 1 & 3));
                    next = c.next;
                    if let Target::Particles { modifier, .. } = c.what {
                        let found = s.modifiers.iter().any(|m| nif.string(m.name) == nif.string(modifier));
                        if !found {
                            add("own: no such modifier".into());
                        }
                    }
                }
                if let Some(d) = &s.data {
                    add(format!("frames {}", d.frames.len()));
                    add(format!("aspect flags {:#x} aspect1 {}", d.aspect_flags, d.aspect == 1.0));
                }
                for m in &s.modifiers {
                    let text = match &m.action {
                        Action::Emit(e) => match &e.shape {
                            Shape::Box { .. } => "emit box".into(),
                            Shape::Cylinder { .. } => "emit cylinder".into(),
                            Shape::Sphere { .. } => "emit sphere".into(),
                            Shape::Mesh { velocity, emission, .. } => format!("emit mesh velocity {velocity} from {emission}"),
                        },
                        Action::Gravity { force, world_aligned, .. } => format!("gravity {force} aligned {world_aligned}"),
                        a => format!("{a:?}").split([' ', '(', '{']).next().unwrap_or_default().to_string(),
                    };
                    add(format!("modifier {text} active {}", m.active));
                }
            }
        }
    }
    for (k, (c, first)) in n {
        println!("{c:6} {k}   [{first}]");
    }
}
