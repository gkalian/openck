//! Which voice files the set's responses need and which are missing from Data.

use std::collections::{BTreeSet, HashMap, HashSet};

use openck_data::DataFs;
use openck_esp::{Field, FormId, GroupType, Sig};
use openck_plugins::{GlobalId, PluginSet};

use crate::voice::path::{EXTENSIONS, VOICE_DIR, parse, stem_prefix, voice_path};
use crate::voice::speakers::Speakers;

/// A response (INFO) that needs files.
#[derive(Clone, Debug)]
pub struct Line {
    pub info: GlobalId,
    /// The plugin where the INFO is defined: its files are in this plugin's folder.
    pub owner: usize,
    /// The FormID in the file name: the low 24 bits of the local FormID.
    pub name_id: u32,
    pub quest: String,
    pub topic: String,
    /// The start of the file name, `<quest>_<topic>`.
    pub prefix: String,
    /// Numbers of the responses that need a file (a response with its own sound in TRDT does not ⚠).
    pub responses: Vec<u8>,
    pub voices: BTreeSet<GlobalId>,
    /// Speakers are restricted by conditions, a scene or Speaker; otherwise no missing-file report is built for the
    /// response.
    pub restricted: bool,
    /// INFOs that take this one's responses through DNAM (Shared Info); their speakers are its speakers too.
    pub shared_by: Vec<GlobalId>,
}

/// A missing file: response, response number, voice type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub line: usize,
    pub response: u8,
    pub voice: GlobalId,
    /// The expected `.fuz` path.
    pub path: String,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub lines: Vec<Line>,
    pub missing: Vec<Missing>,
    /// Files under `sound\voice\<set plugin>\` that no response needs.
    pub extra: Vec<String>,
    /// `.xwm`/`.wav` without a `.lip` next to it.
    pub no_lip: Vec<String>,
}

fn field<'f>(fs: &'f [Field], sig: &[u8; 4]) -> Option<&'f Field> {
    fs.iter().find(|f| f.sig == Sig::new(sig))
}

fn u32_of(f: &Field) -> Option<u32> {
    Some(u32::from_le_bytes(f.data.get(..4)?.try_into().ok()?))
}

fn edid(fs: &[Field]) -> String {
    field(fs, b"EDID")
        .map(|f| {
            let d = f.data.strip_suffix(b"\0").unwrap_or(&f.data);
            String::from_utf8_lossy(d).into_owned()
        })
        .unwrap_or_default()
}

/// Raw INFO data before speakers are computed.
struct Raw {
    info: GlobalId,
    owner: usize,
    name_id: u32,
    topic_id: GlobalId,
    quest_id: Option<GlobalId>,
    quest: String,
    topic: String,
    responses: Vec<u8>,
    shared: Option<GlobalId>,
}

impl Report {
    /// A report on INFOs defined in plugins `only` (all plugins of the set if `None`).
    pub fn build(set: &PluginSet, fs: &DataFs, sp: &Speakers, only: Option<&[usize]>) -> Report {
        let wanted = |p: usize| only.is_none_or(|o| o.contains(&p));
        let mut raws: Vec<Raw> = Vec::new();
        for (p, l) in set.plugins.iter().enumerate() {
            if !wanted(p) {
                continue;
            }
            l.plugin.visit(|groups, rec| {
                if rec.sig() != Sig::new(b"INFO")
                    || rec.form_id().master_index() as usize != l.masters.len()
                {
                    return;
                }
                let Some(g) = groups
                    .iter()
                    .rev()
                    .find(|g| g.group_type == GroupType::TopicChildren)
                else {
                    return;
                };
                let info = set.to_global(p, rec.form_id());
                let topic_id = set.to_global(p, g.label_form_id());
                let (wp, wrec) = set.winner(info).unwrap_or((p, rec));
                let Ok(fields) = wrec.fields() else { return };
                let (quest_id, quest, topic) = match set.winner(topic_id) {
                    Some((dp, d)) => {
                        let df = d.fields().unwrap_or_default();
                        let q = field(&df, b"QNAM")
                            .and_then(u32_of)
                            .filter(|&x| x != 0)
                            .map(|x| set.to_global(dp, FormId(x)));
                        let qn = q
                            .and_then(|q| set.winner(q))
                            .and_then(|(_, r)| r.fields().ok())
                            .map(|f| edid(&f))
                            .unwrap_or_default();
                        (q, qn, edid(&df))
                    }
                    None => (None, String::new(), String::new()),
                };
                let responses = fields
                    .iter()
                    .filter(|f| f.sig == Sig::new(b"TRDT") && f.data.len() >= 20)
                    .filter(|f| f.data[16..20] == [0; 4])
                    .map(|f| f.data[12])
                    .collect();
                let shared = field(&fields, b"DNAM")
                    .and_then(u32_of)
                    .filter(|&x| x != 0)
                    .map(|x| set.to_global(wp, FormId(x)));
                raws.push(Raw {
                    info,
                    owner: p,
                    name_id: rec.form_id().object_id(),
                    topic_id,
                    quest_id,
                    quest,
                    topic,
                    responses,
                    shared,
                });
            });
        }

        // Speakers in parallel: for each response all NPCs of the set are tried.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let chunk = raws.len().div_ceil(threads).max(1);
        let voices: Vec<crate::voice::InfoVoices> = std::thread::scope(|s| {
            let hs: Vec<_> = raws
                .chunks(chunk)
                .map(|part| {
                    s.spawn(move || {
                        part.iter()
                            .map(|r| {
                                let (wp, wrec) = set.winner(r.info).unwrap();
                                let f = wrec.fields().unwrap_or_default();
                                sp.info(wp, &f, r.quest_id, r.topic_id)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
        });

        let mut lines: Vec<Line> = Vec::with_capacity(raws.len());
        let mut at: HashMap<GlobalId, usize> = HashMap::new();
        for (r, v) in raws.iter().zip(&voices) {
            at.insert(r.info, lines.len());
            lines.push(Line {
                info: r.info,
                owner: r.owner,
                name_id: r.name_id,
                quest: r.quest.clone(),
                topic: r.topic.clone(),
                prefix: stem_prefix(&r.quest, &r.topic),
                responses: if r.shared.is_some() {
                    Vec::new()
                } else {
                    r.responses.clone()
                },
                voices: v.voices.clone(),
                restricted: v.restricted,
                shared_by: Vec::new(),
            });
        }
        // Shared Info: the target's responses are spoken by those who pass the conditions of both the referring INFO
        // and the
        // target. The target usually has no conditions, so its speakers are those of the referring one (BardSongs have
        // a
        // condition on the singers' faction, and only the singers have files).
        let mut from: HashMap<usize, (BTreeSet<GlobalId>, bool)> = HashMap::new();
        for (r, v) in raws.iter().zip(&voices) {
            let Some(t) = r.shared.and_then(|t| at.get(&t).copied()) else {
                continue;
            };
            lines[t].shared_by.push(r.info);
            let e = from.entry(t).or_insert_with(|| (BTreeSet::new(), true));
            e.0.extend(v.voices.iter().copied());
            e.1 &= v.restricted;
        }
        for (t, (vs, restricted)) in from {
            let line = &mut lines[t];
            line.voices = if line.restricted {
                line.voices.intersection(&vs).copied().collect()
            } else {
                vs
            };
            line.restricted |= restricted;
        }

        let names: Vec<String> = set
            .plugins
            .iter()
            .map(|l| l.entry.name.to_ascii_lowercase())
            .collect();
        let vt = |g: &GlobalId| {
            sp.voice_types
                .get(g)
                .map(|v| v.edid.to_ascii_lowercase())
                .unwrap_or_else(|| g.to_string())
        };
        let mut missing = Vec::new();
        // (plugin, name without extension) → response; for extra files.
        let mut stems: HashMap<(usize, String), usize> = HashMap::new();
        for (i, l) in lines.iter().enumerate() {
            for &r in &l.responses {
                let stem = format!("{}_{:08x}_{r}", l.prefix, l.name_id);
                stems.insert((l.owner, stem.clone()), i);
                if !l.restricted {
                    continue;
                }
                for v in &l.voices {
                    let vn = vt(v);
                    let found = EXTENSIONS
                        .iter()
                        .any(|e| fs.exists(&voice_path(&names[l.owner], &vn, &stem, e)));
                    if !found {
                        missing.push(Missing {
                            line: i,
                            response: r,
                            voice: *v,
                            path: voice_path(&names[l.owner], &vn, &stem, "fuz"),
                        });
                    }
                }
            }
        }

        let owners: HashMap<&str, usize> = names
            .iter()
            .enumerate()
            .filter(|(p, _)| wanted(*p))
            .map(|(p, n)| (n.as_str(), p))
            .collect();
        let voice_names: HashMap<String, GlobalId> = sp
            .voice_types
            .values()
            .map(|v| (v.edid.to_ascii_lowercase(), v.id))
            .collect();
        let all: HashSet<&[u8]> = fs.paths_under(VOICE_DIR).collect();
        let mut extra = Vec::new();
        let mut no_lip = Vec::new();
        for path in fs.paths_under(VOICE_DIR) {
            let s = String::from_utf8_lossy(path);
            let Some(vp) = parse(&s) else { continue };
            let Some(&p) = owners.get(vp.plugin.as_str()) else {
                continue;
            };
            if vp.ext == "lip" {
                continue;
            }
            if vp.ext == "xwm" || vp.ext == "wav" {
                let lip = format!("{}lip", &s[..s.len() - vp.ext.len()]);
                if !all.contains(lip.as_bytes()) {
                    no_lip.push(s.to_string());
                }
            }
            let ok = stems.get(&(p, vp.stem.clone())).is_some_and(|&i| {
                let l = &lines[i];
                !l.restricted
                    || voice_names
                        .get(&vp.voice_type)
                        .is_some_and(|v| l.voices.contains(v))
            });
            if !ok {
                extra.push(s.to_string());
            }
        }
        extra.sort();
        no_lip.sort();
        Report {
            lines,
            missing,
            extra,
            no_lip,
        }
    }
}
