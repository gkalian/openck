//! Member files that must be moved after merging.
//!
//! - Named by plugin and FormID: voice `sound\voice\<plugin>\…\<…>_<FormID>_<response>.fuz`,
//!   FaceGen `…\facegeom\<plugin>\<FormID>.nif` and `…\facetint\<plugin>\<FormID>.dds` go into the
//!   result's folder, with the FormID by the new number.
//! - The contents of the members' archives (`<plugin>.bsa`, `<plugin> - Textures.bsa`): the game loads an archive
//!   by the plugin name, and after merging nobody will load it. Paths do not change.
//! - What we do not move ourselves, but must be checked: SEQ, scripts with the plugin name in strings
//!   (`GetFormFromFile`), ini, other paths with the plugin name.

use std::collections::BTreeMap;
use std::path::Path;

use openck_data::{DataFs, Source};
use openck_lang::{pick, tr};
use openck_papyrus::pex::Pex;
use openck_plugins::PluginSet;

use crate::merge::{Merged, Result};

/// What kind of file it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Voice,
    FaceGeom,
    FaceTint,
    /// From a member's archive, the same path.
    Archive,
}

/// Where to get the bytes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    /// A path in Data: the source the game sees (loose files override archives).
    Data(String),
    /// File `file` of archive `archive` (index in [`DataFs::archives`]).
    Archive { archive: usize, file: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub kind: Kind,
    pub from: From,
    /// Path in the result's Data (lowercase).
    pub to: String,
    /// The FormID in the name changed.
    pub renamed: bool,
}

/// What must be checked by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub path: String,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// By destination path.
    pub moves: BTreeMap<String, Move>,
    pub notes: Vec<Note>,
    /// Files named by FormID whose form the member does not have: moved with their old name.
    pub orphans: Vec<String>,
}

const FACEGEOM: &str = "meshes\\actors\\character\\facegendata\\facegeom\\";
const FACETINT: &str = "textures\\actors\\character\\facegendata\\facetint\\";

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// Build the move plan.
pub fn plan(set: &PluginSet, fs: &DataFs, m: &Merged) -> Plan {
    let mut plan = Plan::default();
    let to_name = m.name.to_ascii_lowercase();
    for &p in &m.members {
        let name = set.plugins[p].entry.name.to_ascii_lowercase();
        let light = set.plugins[p].entry.light;
        let new_obj = |o: u32| {
            let o = if light { o & 0xFFF } else { o & 0x00FF_FFFF };
            m.new_object(p, o)
        };

        // FaceGen: the file name is the FormID.
        for (prefix, kind) in [(FACEGEOM, Kind::FaceGeom), (FACETINT, Kind::FaceTint)] {
            let dir = format!("{prefix}{name}\\");
            let paths: Vec<String> = fs
                .paths_under(&dir)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .collect();
            for path in paths {
                let file = &path[dir.len()..];
                let (s, ext) = file.rsplit_once('.').unwrap_or((file, ""));
                let id = (s.len() == 8)
                    .then(|| u32::from_str_radix(s, 16).ok())
                    .flatten();
                let (new_file, renamed) = match id.map(|i| (i, new_obj(i))) {
                    Some((i, Some(n))) => (format!("{n:08x}.{ext}"), n != i & 0x00FF_FFFF),
                    _ => {
                        plan.orphans.push(path.clone());
                        (file.to_string(), false)
                    }
                };
                let to = format!("{prefix}{to_name}\\{new_file}");
                plan.moves.insert(
                    to.clone(),
                    Move {
                        kind,
                        from: From::Data(path),
                        to,
                        renamed,
                    },
                );
            }
        }

        // Voice: the response FormID is in the name.
        let dir = format!("{}{name}\\", openck_dialogue::voice::VOICE_DIR);
        let paths: Vec<String> = fs
            .paths_under(&dir)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect();
        for path in paths {
            let Some(v) = openck_dialogue::voice::path::parse(&path) else {
                continue;
            };
            let (stem_new, renamed) = match (&v.prefix, v.info, v.response) {
                (Some(prefix), Some(i), Some(r)) => match new_obj(i) {
                    Some(n) => (format!("{prefix}_{n:08x}_{r}"), n != i),
                    None => {
                        plan.orphans.push(path.clone());
                        (v.stem.clone(), false)
                    }
                },
                _ => {
                    plan.orphans.push(path.clone());
                    (v.stem.clone(), false)
                }
            };
            let to = openck_dialogue::voice::voice_path(&to_name, &v.voice_type, &stem_new, &v.ext);
            plan.moves.insert(
                to.clone(),
                Move {
                    kind: Kind::Voice,
                    from: From::Data(path),
                    to,
                    renamed,
                },
            );
        }

        // Member archives: everything else, same path.
        let st = stem(&name);
        let archives = [format!("{st}.bsa"), format!("{st} - textures.bsa")];
        for (ai, a) in fs.archives.iter().enumerate() {
            if !archives.iter().any(|n| n.eq_ignore_ascii_case(&a.name)) {
                continue;
            }
            for fi in 0..a.archive.files.len() {
                let path = String::from_utf8_lossy(&a.archive.path_of(fi)).to_ascii_lowercase();
                let named = path.starts_with(&format!("{FACEGEOM}{name}\\"))
                    || path.starts_with(&format!("{FACETINT}{name}\\"))
                    || path.starts_with(&format!("{}{name}\\", openck_dialogue::voice::VOICE_DIR));
                if named || plan.moves.contains_key(&path) {
                    continue;
                }
                // The file is overridden by a loose file or another archive: the game does not see this one.
                if fs.source(&path)
                    != Some(Source::Archive {
                        archive: ai as u32,
                        file: fi as u32,
                    })
                {
                    plan.notes.push(Note {
                        path: path.clone(),
                        text: tr!(
                            "in {} it is overridden by another source, the version of the archive is taken",
                                "в {} перекрыт другим источником, переносим версию архива",
                            a.name
                        ),
                    });
                }
                plan.moves.insert(
                    path.clone(),
                    Move {
                        kind: Kind::Archive,
                        from: From::Archive {
                            archive: ai,
                            file: fi,
                        },
                        to: path,
                        renamed: false,
                    },
                );
            }
        }

        // What to check by hand.
        for (path, text) in [
            (
                // The game looks for SEQ by the name up to the first dot (openck_dialogue::seq::path).
                format!("seq\\{}.seq", name.split('.').next().unwrap_or(&name)),
                pick("the SEQ of the source plugin is not copied: the SEQ of the result is written anew (`openck merge`, `openck seq`)",
                    "SEQ участника не переносится: SEQ результата пишется заново (`openck merge`, `openck seq`)"),
            ),
            (
                format!("{st}.ini"),
                pick("ini of the plugin: rename it after the result", "ini плагина: переименовать под результат"),
            ),
        ] {
            if fs.exists(&path) {
                plan.notes.push(Note {
                    path,
                    text: text.into(),
                });
            }
        }
        let seg = format!("\\{name}\\");
        let mut other: Vec<String> = fs
            .paths()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .filter(|s| s.contains(&seg) || s.starts_with(&format!("{name}\\")))
            .filter(|s| {
                !s.starts_with(FACEGEOM)
                    && !s.starts_with(FACETINT)
                    && !s.starts_with(openck_dialogue::voice::VOICE_DIR)
            })
            .collect();
        other.sort();
        for path in other {
            plan.notes.push(Note {
                path,
                text: tr!("the path has the folder {name}: check whether the file is looked up by the plugin name",
                    "в пути папка {name}: проверить, не ищется ли файл по имени плагина"),
            });
        }
    }
    scripts(set, fs, m, &mut plan);
    plan
}

/// Scripts whose strings contain a member name (`GetFormFromFile(0x…, "Member.esp")`,
/// `Game.IsPluginInstalled`): they must be changed to the result's name and the new numbers.
fn scripts(set: &PluginSet, fs: &DataFs, m: &Merged, plan: &mut Plan) {
    let names: Vec<String> = m
        .members
        .iter()
        .map(|&p| set.plugins[p].entry.name.to_ascii_lowercase())
        .collect();
    let paths: Vec<String> = fs
        .paths_under("scripts\\")
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .filter(|p| p.ends_with(".pex"))
        .collect();
    for path in paths {
        let Ok(Some(b)) = fs.read(&path) else {
            continue;
        };
        let Ok(pex) = Pex::decode(&b) else { continue };
        for s in &pex.strings {
            let s = String::from_utf8_lossy(s).to_ascii_lowercase();
            if let Some(n) = names.iter().find(|n| **n == s) {
                plan.notes.push(Note {
                    path: path.clone(),
                    text: tr!("string '{n}' in a script (GetFormFromFile and the like): replace it with {} and new FormIDs",
                        "строка «{n}» в скрипте (GetFormFromFile и т. п.): заменить на {} и новые FormID", m.name),
                });
                break;
            }
        }
    }
}

/// Write the plan's files into `out` (a mod folder: paths relative to Data). Returns the number of files and
/// bytes.
pub fn write(fs: &DataFs, plan: &Plan, out: &Path) -> Result<(usize, u64)> {
    let (mut n, mut bytes) = (0, 0u64);
    for mv in plan.moves.values() {
        let data = match &mv.from {
            From::Data(p) => match fs.read(p)? {
                Some(d) => d,
                None => continue,
            },
            From::Archive { archive, file } => fs.archives[*archive].archive.read(*file)?,
        };
        let dest = out.join(mv.to.replace('\\', std::path::MAIN_SEPARATOR_STR));
        if let Some(d) = dest.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&dest, &data)?;
        n += 1;
        bytes += data.len() as u64;
    }
    Ok((n, bytes))
}
