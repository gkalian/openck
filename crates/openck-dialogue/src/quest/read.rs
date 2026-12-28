//! Reading records into [`Dialogue`].

use openck_esp::{Field, FormId, GroupType, Record, RecordFlags, Sig};
use openck_plugins::{GlobalId, PluginSet};

use crate::quest::{
    Action, ActionKind, Alias, AliasLink, Branch, Dialogue, DialogueView, Info, Objective, Package, Quest, Result,
    Scene, Stage, Topic,
};

pub(crate) fn u32_at(d: &[u8], at: usize) -> u32 {
    d.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn u16_at(d: &[u8], at: usize) -> u16 {
    d.get(at..at + 2)
        .map_or(0, |b| u16::from_le_bytes(b.try_into().unwrap()))
}

pub(crate) fn text(d: &[u8]) -> String {
    String::from_utf8_lossy(d.split(|c| *c == 0).next().unwrap_or(d)).into_owned()
}

/// A subrecord FormID in global form; 0 means no reference.
struct Ids<'a>(&'a PluginSet, usize);

impl Ids<'_> {
    fn at(&self, d: &[u8], at: usize) -> Option<GlobalId> {
        match u32_at(d, at) {
            0 => None,
            x => Some(self.0.to_global(self.1, FormId(x))),
        }
    }
}

const TYPES: [&[u8; 4]; 7] = [b"QUST", b"DLBR", b"DIAL", b"INFO", b"SCEN", b"DLVW", b"PACK"];

impl Dialogue {
    /// Read the set. Deleted records are not included.
    pub fn build(set: &PluginSet) -> Result<Dialogue> {
        let mut out = Dialogue::default();
        let mut parents: Vec<(GlobalId, GlobalId)> = Vec::new();
        for (p, l) in set.plugins.iter().enumerate() {
            let mut err = None;
            l.plugin.visit(|groups, r| {
                if err.is_some() || !TYPES.contains(&&r.sig().0) {
                    return;
                }
                let g = set.to_global(p, r.form_id());
                // A record is read once: where it won.
                if set.winner(g).is_none_or(|(q, _)| q != p) {
                    return;
                }
                if r.header.flags.has(RecordFlags::DELETED) {
                    return;
                }
                if r.sig().0 == *b"INFO"
                    && let Some(t) = groups.last().filter(|x| x.group_type == GroupType::TopicChildren)
                {
                    parents.push((g, set.to_global(p, t.label_form_id())));
                }
                if let Err(e) = out.add(&Ids(set, p), g, r) {
                    err = Some(e);
                }
            });
            if let Some(e) = err {
                return Err(e);
            }
        }
        for (info, topic) in parents {
            if let Some(i) = out.infos.get_mut(&info) {
                i.topic = Some(topic);
            }
            if let Some(t) = out.topics.get_mut(&topic) {
                t.infos.push(info);
            }
        }
        Ok(out)
    }

    fn add(&mut self, ids: &Ids, g: GlobalId, r: &Record) -> Result<()> {
        let f = r.fields()?;
        match &r.sig().0 {
            b"QUST" => drop(self.quests.insert(g, quest(ids, &f))),
            b"DLBR" => drop(self.branches.insert(g, branch(ids, &f))),
            b"DIAL" => drop(self.topics.insert(g, topic(ids, &f))),
            b"INFO" => drop(self.infos.insert(g, info(ids, &f))),
            b"SCEN" => drop(self.scenes.insert(g, scene(ids, &f))),
            b"DLVW" => drop(self.views.insert(g, view(ids, &f))),
            _ => drop(self.packages.insert(g, package(ids, &f))),
        }
        Ok(())
    }
}

pub(crate) fn find(f: &[Field], sig: &[u8; 4]) -> Option<Field> {
    f.iter().find(|x| x.sig.0 == *sig).cloned()
}

fn edid(f: &[Field]) -> String {
    find(f, b"EDID").map(|x| text(&x.data)).unwrap_or_default()
}

fn link(ids: &Ids, f: &[Field], sig: &[u8; 4]) -> Option<GlobalId> {
    find(f, sig).and_then(|x| ids.at(&x.data, 0))
}

fn quest(ids: &Ids, f: &[Field]) -> Quest {
    let mut q = Quest {
        edid: edid(f),
        flags: find(f, b"DNAM").map_or(0, |x| u16_at(&x.data, 0)),
        ..Quest::default()
    };
    let mut external = None;
    for x in f {
        let d = &x.data;
        match &x.sig.0 {
            b"INDX" => q.stages.push(Stage {
                index: u16_at(d, 0),
                flags: d.get(2).copied().unwrap_or(0),
                entries: 0,
            }),
            b"QSDT" => {
                if let Some(s) = q.stages.last_mut() {
                    s.entries += 1;
                }
            }
            b"QOBJ" => q.objectives.push(Objective {
                index: u16_at(d, 0),
                targets: Vec::new(),
            }),
            b"QSTA" => {
                if let Some(o) = q.objectives.last_mut() {
                    o.targets.push(u32_at(d, 0) as i32);
                }
            }
            b"ALST" | b"ALLS" => {
                external = None;
                q.aliases.push(Alias {
                    id: u32_at(d, 0) as i32,
                    location: x.sig.0 == *b"ALLS",
                    ..Alias::default()
                })
            }
            sub => {
                let Some(a) = q.aliases.last_mut() else { continue };
                match sub {
                    b"ALID" => a.name = text(d),
                    b"ALEQ" => external = ids.at(d, 0),
                    b"ALEA" => {
                        if let Some(q) = external.take() {
                            a.links.push(AliasLink::External(q, u32_at(d, 0) as i32));
                        }
                    }
                    // The location reference of another alias closest to the alias.
                    b"ALFA" | b"ALNA" => a.links.push(AliasLink::Own(u32_at(d, 0) as i32)),
                    b"ALCA" => a.links.push(AliasLink::Own(i32::from(u16_at(d, 0) as i16))),
                    _ => {}
                }
            }
        }
    }
    q
}

fn branch(ids: &Ids, f: &[Field]) -> Branch {
    Branch {
        edid: edid(f),
        quest: link(ids, f, b"QNAM"),
        start: link(ids, f, b"SNAM"),
        flags: find(f, b"DNAM").map_or(0, |x| u32_at(&x.data, 0)),
    }
}

fn topic(ids: &Ids, f: &[Field]) -> Topic {
    Topic {
        edid: edid(f),
        quest: link(ids, f, b"QNAM"),
        branch: link(ids, f, b"BNAM"),
        subtype: find(f, b"SNAM").map(|x| text(&x.data)).unwrap_or_default(),
        infos: Vec::new(),
    }
}

fn all(ids: &Ids, f: &[Field], sig: &[u8; 4]) -> Vec<GlobalId> {
    f.iter()
        .filter(|x| x.sig.0 == *sig)
        .filter_map(|x| ids.at(&x.data, 0))
        .collect()
}

fn info(ids: &Ids, f: &[Field]) -> Info {
    Info {
        topic: None,
        links: all(ids, f, b"TCLT"),
        shared: link(ids, f, b"DNAM"),
        responses: f.iter().filter(|x| x.sig.0 == *b"TRDT").count(),
    }
}

fn scene(ids: &Ids, f: &[Field]) -> Scene {
    let mut s = Scene {
        edid: edid(f),
        ..Scene::default()
    };
    let mut markers = 0;
    let mut action: Option<(Action, bool)> = None;
    for x in f {
        let d = &x.data;
        match (&x.sig.0, &mut action) {
            (b"HNAM", None) => markers += 1,
            (b"ANAM", cur @ None) if d.len() >= 2 => {
                let kind = match u16_at(d, 0) {
                    0 => ActionKind::Dialogue,
                    1 => ActionKind::Package,
                    2 => ActionKind::Timer,
                    n => ActionKind::Other(n),
                };
                *cur = Some((
                    Action {
                        kind,
                        ..Action::default()
                    },
                    false,
                ));
            }
            (b"ANAM", cur @ Some(_)) if d.is_empty() => s.actions.push(cur.take().unwrap().0),
            (b"ALID", None) => s.actors.push(u32_at(d, 0) as i32),
            (b"ALID", Some((a, _))) => a.alias = u32_at(d, 0) as i32,
            (b"INAM", Some((a, _))) => a.index = u32_at(d, 0),
            // An action's first SNAM is the start phase, the second (for a timer) is seconds.
            (b"SNAM", Some((a, seen))) if !*seen => {
                a.start = u32_at(d, 0);
                *seen = true;
            }
            (b"ENAM", Some((a, _))) => a.end = u32_at(d, 0),
            (b"DATA", Some((a, _))) => a.topic = ids.at(d, 0),
            (b"PNAM", Some((a, _))) => a.packages.extend(ids.at(d, 0)),
            (b"PNAM", None) => s.quest = ids.at(d, 0),
            _ => {}
        }
    }
    // Each phase is opened and closed by an HNAM marker.
    s.phases = markers / 2;
    s
}

fn view(ids: &Ids, f: &[Field]) -> DialogueView {
    DialogueView {
        edid: edid(f),
        quest: link(ids, f, b"QNAM"),
        branches: all(ids, f, b"BNAM"),
        topics: all(ids, f, b"TNAM"),
    }
}

fn package(ids: &Ids, f: &[Field]) -> Package {
    let mut p = Package {
        edid: edid(f),
        owner: link(ids, f, b"QNAM"),
        ..Package::default()
    };
    let Some(at) = f.iter().position(|x| x.sig.0 == *b"PKCU") else {
        return p;
    };
    let d = &f[at].data;
    p.declared = u32_at(d, 0);
    p.template = ids.at(d, 4);
    p.version = u32_at(d, 8);
    // Values first (ANAM: type and data), then UNAM numbers in the same order; XNAM closes.
    let mut types = Vec::new();
    let mut numbers = Vec::new();
    for x in &f[at + 1..] {
        match x.sig {
            Sig([b'X', b'N', b'A', b'M']) => break,
            Sig([b'A', b'N', b'A', b'M']) => types.push(text(&x.data)),
            Sig([b'U', b'N', b'A', b'M']) => numbers.push(x.data.first().copied().unwrap_or(0)),
            _ => {}
        }
    }
    p.inputs = numbers
        .into_iter()
        .zip(types.into_iter().chain(std::iter::repeat(String::new())))
        .collect();
    p
}
