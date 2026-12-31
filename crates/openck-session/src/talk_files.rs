//! The dialogue buttons of the quest window: Export Quest Dialogue, Export Scene Dialogue, Calculate voice assets and
//! Lines of dialog (docs/ck/export.md#кнопки-квеста). The tables are those of the CK, one row for each response and
//! voice type that can say it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use openck_dialogue::quest::export::topic_order;
use openck_dialogue::voice::{Speakers, VOICE_DIR, file_stem, shown_stem};
use openck_esp::{Field, FormId, RecordFlags, Sig};
use openck_lang::tr;
use openck_plugins::{GlobalId, Slot};

use crate::dialogue::{SUBTYPES, link, subtype_of};
use crate::folders::{find, u32_at};
use crate::{Result, Session, other};

const QUEST_HEAD: &str = "LINE ID\tSPEAKER\tNPCID\tGetIsID\tRACE\tVOICE TYPE\tQUEST\tBRANCH\tCATEGORY\tTYPE\tSUBTYPE\tTOPIC\tTOPICINFO\tRESPONSE INDEX\tFILENAME\tFULL PATH\tFILE FOUND\tMODIFIED SINCE FILE CREATION\tTOPIC TEXT\tPROMPT\tRESPONSE TEXT\tEMOTION\tPOSTPROCESS\tSCRIPT NOTES\n";
const SCENE_HEAD: &str = "LINE ID\tQUEST\tSCENE\tALIAS\tVOICE TYPE\tFILENAME\tRESPONSE TEXT\tSUPPORTING DIALOGUE\tEMOTION\tSCRIPT NOTES\tHEADTRACK TARGET\tSCENE PHASE\n";

/// The names of the categories in the columns CATEGORY and TYPE.
const CATEGORY: [&str; 8] = ["Topic", "Favor Dialogue", "Scene", "Combat", "Favors", "Detection", "Service", "Miscellaneous"];
const TYPE: [&str; 8] = ["PlayerDialogue", "FavorDialogue", "SceneDialogue", "Combat", "Favors", "Detection", "Service", "Miscellaneous"];
const EMOTIONS: [&str; 8] = ["Neutral", "Anger", "Disgust", "Fear", "Sad", "Happy", "Surprise", "Puzzled"];
const GET_IS_ID: u16 = 72;
/// LINE ID: the CK writes it for every response.
const NO_LINE: &str = "FFFFFFFF";

/// A response of an info by one of those who can say it.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceLine {
    /// The Editor ID of the voice type.
    pub voice: String,
    pub number: u8,
    pub text: String,
    /// The file from the game folder; where it should be if there is none.
    pub file: String,
    pub there: bool,
}

/// A response of an info.
struct Said {
    emotion: String,
    number: u8,
    text: String,
    notes: String,
}

pub(crate) struct Topic {
    pub form: GlobalId,
    pub edid: String,
    pub text: String,
    pub branch: Option<GlobalId>,
    pub category: usize,
    subtype: u16,
    pub infos: Vec<GlobalId>,
}

struct Info {
    form: GlobalId,
    plugin: usize,
    fields: Vec<Field>,
}

/// A dialogue action of a scene.
#[derive(Default)]
struct Action {
    alias: i32,
    headtrack: i32,
    start: u32,
    topic: Option<GlobalId>,
}

/// Who can say an info: voice types, each with the speaker if the info names one.
type Voices = BTreeMap<GlobalId, Option<GlobalId>>;

/// A tab or a line end in a text would break the table; the CK writes them as they are.
fn flat(s: &str) -> String {
    s.replace("\r\n", " ").replace(['\r', '\n', '\t'], " ")
}

fn or_dashes(s: String) -> String {
    if s.is_empty() { "--".into() } else { s }
}

impl Session {
    pub(crate) fn topics_for(&self, only: impl Fn(GlobalId, Option<GlobalId>) -> bool) -> Vec<Topic> {
        let (order, mut infos) = topic_order(&self.set);
        let mut out = Vec::new();
        for g in order {
            let Some((p, r)) = self.set.winner(g).filter(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)) else { continue };
            let f = r.fields().unwrap_or_default();
            if !only(g, link(self, p, &f, b"QNAM")) {
                continue;
            }
            let data = find(&f, b"DATA").map(|x| x.data.to_vec()).unwrap_or_default();
            let (edid, text) = self.names_of(p, r);
            let mut list = infos.remove(&g).unwrap_or_default();
            list.retain(|i| self.set.winner(*i).is_some_and(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)));
            let (branch, category) = (link(self, p, &f, b"BNAM"), usize::from(data.get(1).copied().unwrap_or(0)).min(7));
            out.push(Topic { form: g, edid, text, branch, category, subtype: subtype_of(&f, &data), infos: list });
        }
        out
    }

    fn info(&self, form: GlobalId) -> Option<Info> {
        let (plugin, r) = self.set.winner(form)?;
        Some(Info { form, plugin, fields: r.fields().ok()? })
    }

    fn said(&self, i: &Info) -> Vec<Said> {
        let mut out: Vec<Said> = Vec::new();
        for x in &i.fields {
            match (&x.sig.0, out.last_mut()) {
                (b"TRDT", _) => {
                    let n = |at| u32_at(&x.data, at).unwrap_or(0);
                    let emotion = format!("{} {}", EMOTIONS.get(n(0) as usize).unwrap_or(&"?"), n(4) as i32);
                    out.push(Said { emotion, number: x.data.get(12).copied().unwrap_or(0), text: String::new(), notes: String::new() });
                }
                (b"NAM1", Some(r)) => r.text = flat(&self.field_text(i.plugin, Sig(*b"INFO"), x)),
                (b"NAM2", Some(r)) => r.notes = flat(&self.encoding.decode(&x.data)),
                _ => {}
            }
        }
        out
    }

    /// The text of a response by its number in the info.
    pub(crate) fn response_text(&self, info: GlobalId, number: u8) -> Option<String> {
        let i = self.info(info)?;
        self.said(&i).into_iter().find(|r| r.number == number).map(|r| r.text).filter(|t| !t.trim().is_empty())
    }

    fn voices_of(&self, sp: &Speakers, i: &Info, quest: GlobalId, topic: GlobalId) -> Voices {
        let mut by: HashMap<GlobalId, GlobalId> = HashMap::new();
        let all = sp.info_with(i.plugin, &i.fields, Some(quest), topic, &mut |c| {
            if let Some(v) = c.voice {
                by.entry(v).or_insert(c.npc);
            }
        });
        let named = names_speaker(&i.fields) || find(&i.fields, b"ANAM").and_then(|x| u32_at(&x.data, 0)).is_some_and(|x| x != 0);
        all.voices.into_iter().map(|v| (v, by.get(&v).copied().filter(|_| named))).collect()
    }

    /// The name of the voice file of a response without its folder and extension.
    fn stem_of(&self, quest: &str, topic: &str, info: GlobalId, number: u8) -> String {
        file_stem(quest, topic, Slot::of_global(info.0).1, number)
    }

    /// The responses of a quest: the field Lines of dialog.
    pub fn quest_lines(&self, quest: GlobalId) -> usize {
        let topics = self.topics_for(|_, q| q == Some(quest));
        topics.iter().flat_map(|t| &t.infos).filter_map(|i| self.info(*i)).map(|i| i.fields.iter().filter(|x| x.sig.0 == *b"TRDT").count()).sum()
    }

    /// Calculate voice assets: the responses of a quest by all the voice types that can say them.
    pub fn voice_assets(&self, quest: GlobalId) -> usize {
        self.each_voiced(quest, |i, _, voices| voices.len() * i.fields.iter().filter(|x| x.sig.0 == *b"TRDT").count()).into_iter().sum()
    }

    /// The voice files of an info: those that are there first. The files of a shared info are of its own topic and quest.
    pub fn voice_lines(&self, info: GlobalId) -> Vec<VoiceLine> {
        let place = |g: GlobalId| Some((self.info(g)?, self.topic_of(g)?, self.quest_of_info(g)?));
        let Some((i, topic, quest)) = place(info) else { return Vec::new() };
        let voices = self.voices_of(&Speakers::build(&self.set), &i, quest, topic);
        let (i, topic, quest) = link(self, i.plugin, &i.fields, b"DNAM").and_then(place).unwrap_or((i, topic, quest));
        let (quest, topic) = (self.editor_id(quest), self.editor_id(topic));
        let home = &self.set.plugins[self.set.chain(i.form)[0]].entry.name;
        let mut out = Vec::new();
        for r in self.said(&i) {
            let stem = self.stem_of(&quest, &topic, i.form, r.number);
            for v in voices.keys() {
                let voice = self.editor_id(*v);
                let (file, there, _) = self.voice_file(home, &voice, &stem, i.form);
                out.push(VoiceLine { voice, number: r.number, text: r.text.clone(), file, there });
            }
        }
        out.sort_by_key(|l| !l.there);
        out
    }

    /// Every info of a quest with those who can say it, in the order of topics; infos are shared among threads.
    fn each_voiced<T: Send>(&self, quest: GlobalId, f: impl Fn(&Info, &Topic, Voices) -> T + Sync) -> Vec<T> {
        let topics = self.topics_for(|_, q| q == Some(quest));
        let sp = Speakers::build(&self.set);
        let all: Vec<(&Topic, GlobalId)> = topics.iter().flat_map(|t| t.infos.iter().map(move |i| (t, *i))).collect();
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        let part = |(t, g): &(&Topic, GlobalId)| {
            let i = self.info(*g)?;
            let v = self.voices_of(&sp, &i, quest, t.form);
            Some(f(&i, t, v))
        };
        let part = &part;
        std::thread::scope(|scope| {
            let hs: Vec<_> = all.chunks(all.len().div_ceil(n).max(1)).map(|c| scope.spawn(move || c.iter().filter_map(part).collect::<Vec<T>>())).collect();
            hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
        })
    }

    /// Export Quest Dialogue; the number of rows.
    pub fn export_quest_dialogue(&self, quest: GlobalId, path: &std::path::Path) -> Result<usize> {
        let name = self.editor_id(quest);
        /// Whether the topic is out of branches, its category and its branch.
        type Group = (bool, usize, Option<GlobalId>);
        type Rows = (Group, GlobalId, Vec<(GlobalId, String)>);
        let rows: Vec<Rows> = self.each_voiced(quest, |i, t, voices| {
            let group = (t.branch.is_none(), t.category, t.branch);
            // What an info takes from a shared one is not its own.
            if link(self, i.plugin, &i.fields, b"DNAM").is_some() {
                return (group, t.form, Vec::new());
            }
            let said = self.said(i);
            let home = &self.set.plugins[self.set.chain(i.form)[0]].entry.name;
            let speaker = link(self, i.plugin, &i.fields, b"ANAM").map_or(String::new(), |g| self.editor_id(g));
            let prompt = find(&i.fields, b"RNAM").map_or(String::new(), |x| flat(&self.field_text(i.plugin, Sig(*b"INFO"), x)));
            let get = if names_speaker(&i.fields) { "GetIsID == 1" } else { "--" };
            // Requires post-processing.
            let post = find(&i.fields, b"ENAM").and_then(|x| x.data.get(1)).is_some_and(|b| b & 1 << 4 != 0);
            let branch = t.branch.map_or("(none)".into(), |b| self.editor_id(b));
            let mut out = Vec::new();
            // The actor is named only by the field Speaker, not by a condition.
            let race = link(self, i.plugin, &i.fields, b"ANAM").map_or(String::new(), |n| self.race_of(n));
            for v in voices.into_keys() {
                let voice = self.editor_id(v);
                for (n, r) in said.iter().enumerate() {
                    let stem = self.stem_of(&name, &t.edid, i.form, r.number);
                    let (file, there, late) = self.voice_file(home, &voice, &stem, i.form);
                    let shown = shown_stem(&name, &t.edid, Slot::of_global(i.form.0).1, r.number);
                    let ext = if there { file.rsplit('.').next().unwrap_or_default() } else { "xwm" };
                    let cells = [
                        NO_LINE.into(),
                        or_dashes(speaker.clone()),
                        or_dashes(speaker.clone()),
                        get.into(),
                        or_dashes(race.clone()),
                        voice.clone(),
                        name.clone(),
                        branch.clone(),
                        CATEGORY[t.category].into(),
                        TYPE[t.category].into(),
                        SUBTYPES.get(usize::from(t.subtype)).map_or("?", |x| x.0).into(),
                        t.edid.clone(),
                        format!("FormID {:08X}", i.form.0),
                        (n + 1).to_string(),
                        shown.clone(),
                        format!("Data\\Sound\\Voice\\{home}\\{voice}\\{shown}.{ext}"),
                        if there { "File Found" } else { "File Not Found" }.into(),
                        late,
                        flat(&t.text),
                        prompt.clone(),
                        r.text.clone(),
                        r.emotion.clone(),
                        if post { "Y" } else { "" }.into(),
                        r.notes.clone(),
                        // The rows of the CK end with a tab, the head does not.
                        String::new(),
                    ];
                    out.push((v, cells.join("\t")));
                }
            }
            (group, t.form, out)
        });
        // The CK takes the topics of branches, those of a branch from the last to the first, then the others by category; in a
        // topic it goes over voice types, and for each over the infos. The branches themselves go by a hash table there, here
        // by FormID.
        let mut topics: Vec<(Group, GlobalId)> = Vec::new();
        for (group, topic, _) in &rows {
            if topics.last() != Some(&(*group, *topic)) {
                topics.push((*group, *topic));
            }
        }
        topics.sort_by_key(|t| t.0);
        topics.chunk_by_mut(|a, b| a.0 == b.0).filter(|c| !c[0].0.0).for_each(<[_]>::reverse);
        let place: HashMap<GlobalId, usize> = topics.iter().enumerate().map(|(n, t)| (t.1, n)).collect();
        let mut rows: Vec<(usize, GlobalId, String)> = rows.into_iter().flat_map(|(_, t, all)| all.into_iter().map(move |(v, row)| (t, v, row))).map(|(t, v, row)| (place[&t], v, row)).collect();
        rows.sort_by_key(|r| (r.0, r.1));
        let rows: Vec<String> = rows.into_iter().map(|r| r.2).collect();
        self.write_table(path, QUEST_HEAD, &rows)
    }

    fn race_of(&self, npc: GlobalId) -> String {
        let of = |(p, r): (usize, &openck_esp::Record)| link(self, p, &r.fields().ok()?, b"RNAM");
        self.set.winner(npc).and_then(of).map_or(String::new(), |g| self.editor_id(g))
    }

    /// The path of a voice file, whether it is there, and a note if the info is newer than a loose file.
    fn voice_file(&self, plugin: &str, voice: &str, stem: &str, info: GlobalId) -> (String, bool, String) {
        let at = |ext: &str| format!("{VOICE_DIR}{plugin}\\{voice}\\{stem}.{ext}");
        let found = openck_dialogue::voice::EXTENSIONS.iter().map(|e| at(e)).find(|p| self.fs.exists(p));
        let there = found.is_some();
        let path = found.unwrap_or_else(|| at("wav"));
        let late = self.fs.loose_path(&path).and_then(|p| std::fs::metadata(p).ok()?.modified().ok()).and_then(|t| {
            let (y, m, d) = date(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() / 86400);
            let x = self.set.winner(info)?.1.header.vc_stamp;
            let (fy, fm, fd) = (2000 + u32::from(x >> 9), u32::from(x >> 5 & 15), u32::from(x & 31));
            (x != 0 && (y, m, d) < (fy, fm, fd)).then(|| format!("Modified: Audio file {m}/{d}/{y}; form {fm}/{fd}/{fy}"))
        });
        (format!("Data\\{path}"), there, late.unwrap_or_default())
    }

    fn write_table<T: AsRef<str>>(&self, path: &std::path::Path, head: &str, rows: &[T]) -> Result<usize> {
        let mut out = head.as_bytes().to_vec();
        for r in rows {
            let r = r.as_ref();
            // A name of a file or a form is ASCII; a text came from this very encoding.
            out.extend(self.encoding.encode(r).unwrap_or_else(|_| r.as_bytes().to_vec()));
            out.extend(b"\r\n");
        }
        std::fs::write(path, out)?;
        Ok(rows.len())
    }

    fn actions_of(&self, scene: GlobalId) -> Vec<Action> {
        let Some((p, r)) = self.set.winner(scene) else { return Vec::new() };
        let mut out = Vec::new();
        // The action being read, whether it is of dialogue and whether its first SNAM was met: the phase it starts at.
        let mut cur: Option<(Action, bool, bool)> = None;
        for x in r.fields().unwrap_or_default() {
            let n = u32_at(&x.data, 0).unwrap_or(0);
            match (&x.sig.0, &mut cur) {
                (b"ANAM", None) if x.data.len() >= 2 => cur = Some((Action { headtrack: -1, ..Action::default() }, x.data[..2] == [0, 0], false)),
                (b"ANAM", Some(_)) if x.data.is_empty() => out.extend(cur.take().filter(|a| a.1).map(|a| a.0)),
                (b"ALID", Some(a)) => a.0.alias = n as i32,
                (b"HTID", Some(a)) => a.0.headtrack = n as i32,
                (b"SNAM", Some(a)) if !a.2 => (a.0.start, a.2) = (n, true),
                (b"DATA", Some(a)) if n != 0 => a.0.topic = Some(self.set.to_global(p, FormId(n))),
                _ => {}
            }
        }
        out
    }

    /// The dialogue of the scenes of a quest: scene, action, info, who can say it.
    #[expect(clippy::type_complexity)]
    fn scene_talk(&mut self, quest: GlobalId) -> Vec<(GlobalId, Action, String, Vec<(GlobalId, Voices)>)> {
        let scenes = self.scenes_of(quest);
        let all: Vec<(GlobalId, Action)> = scenes.iter().flat_map(|x| self.actions_of(x.0).into_iter().map(move |a| (x.0, a))).collect();
        let want: BTreeSet<GlobalId> = all.iter().filter_map(|x| x.1.topic).collect();
        let topics: HashMap<GlobalId, Topic> = self.topics_for(|g, _| want.contains(&g)).into_iter().map(|t| (t.form, t)).collect();
        let sp = Speakers::build(&self.set);
        all.into_iter()
            .filter_map(|(g, a)| {
                let t = topics.get(&a.topic?)?;
                let said = t.infos.iter().filter_map(|i| Some((*i, self.voices_of(&sp, &self.info(*i)?, quest, t.form)))).collect();
                Some((g, a, t.edid.clone(), said))
            })
            .collect()
    }

    /// The voice types that say something in the scenes of a quest.
    pub fn scene_voices(&mut self, quest: GlobalId) -> Vec<(GlobalId, String)> {
        let all: BTreeSet<GlobalId> = self.scene_talk(quest).into_iter().flat_map(|x| x.3).flat_map(|x| x.1.into_keys()).collect();
        let mut out: Vec<_> = all.into_iter().map(|v| (v, self.editor_id(v))).collect();
        out.sort_by_cached_key(|x| x.1.to_lowercase());
        out
    }

    /// Export Scene Dialogue: a file `SceneDialogue_<quest><voice>.txt` in `folder` for each of the voice types. What
    /// others say in the same scenes goes to the column SUPPORTING DIALOGUE. The number of rows.
    pub fn export_scene_dialogue(&mut self, quest: GlobalId, voices: &[GlobalId], folder: &std::path::Path) -> Result<usize> {
        let talk = self.scene_talk(quest);
        let name = self.editor_id(quest);
        let aliases: HashMap<i32, String> = self.open_form(quest).map(|f| self.aliases_of(&f)).unwrap_or_default().into_iter().map(|a| (a.id, a.name)).collect();
        let alias = |id: i32| aliases.get(&id).cloned().unwrap_or_default();
        let mut total = 0;
        for &voice in voices {
            let heard: BTreeSet<GlobalId> = talk.iter().filter(|x| x.3.iter().any(|i| i.1.contains_key(&voice))).map(|x| x.0).collect();
            let mut rows = Vec::new();
            for (scene, a, topic, infos) in talk.iter().filter(|x| heard.contains(&x.0)) {
                for (g, who) in infos {
                    let Some(own) = self.info(*g) else { continue };
                    // The responses, and with them the names of files, may be those of a shared info.
                    let shared = link(self, own.plugin, &own.fields, b"DNAM").and_then(|d| self.info(d));
                    let (stem_quest, stem_topic) = match &shared {
                        Some(d) => self.place_of(d.form),
                        None => (name.clone(), topic.clone()),
                    };
                    let i = shared.unwrap_or(own);
                    let mine = who.contains_key(&voice);
                    let by: Vec<GlobalId> = if mine { vec![voice] } else { who.keys().copied().collect() };
                    for v in by {
                        for r in self.said(&i) {
                            let (text, other) = if mine { (r.text, String::new()) } else { (String::new(), r.text) };
                            let cells = [
                                NO_LINE.into(),
                                name.clone(),
                                self.editor_id(*scene),
                                alias(a.alias),
                                self.editor_id(v),
                                shown_stem(&stem_quest, &stem_topic, Slot::of_global(i.form.0).1, r.number),
                                text,
                                other,
                                r.emotion,
                                r.notes,
                                alias(a.headtrack),
                                a.start.to_string(),
                            ];
                            rows.push(cells.join("\t"));
                        }
                    }
                }
            }
            total += self.write_table(&folder.join(format!("SceneDialogue_{name}{}.txt", self.editor_id(voice))), SCENE_HEAD, &rows)?;
        }
        Ok(total)
    }

    /// The editor IDs of the quest and of the topic an info lies in.
    fn place_of(&self, info: GlobalId) -> (String, String) {
        let topic = self.set.winner(info).and_then(|(p, _)| openck_edit::forms::parent(&self.set, p, info)).map(|x| x.1);
        (self.quest_of_info(info).map_or(String::new(), |q| self.editor_id(q)), topic.map_or(String::new(), |t| self.editor_id(t)))
    }

    /// The scripts of a quest that have a source, those of its infos, scenes and packages too: what Recompile All
    /// Papyrus Scripts compiles.
    pub fn quest_scripts(&mut self, quest: GlobalId) -> Vec<String> {
        let mut forms = vec![quest];
        forms.extend(self.topics_for(|_, q| q == Some(quest)).into_iter().flat_map(|t| t.infos));
        forms.extend(self.scenes_of(quest).into_iter().map(|x| x.0));
        for g in self.forms_of(Sig(*b"PACK")) {
            if self.set.winner(g).is_some_and(|(p, r)| r.fields().is_ok_and(|f| link(self, p, &f, b"QNAM") == Some(quest))) {
                forms.push(g);
            }
        }
        let known: HashMap<String, String> = self.scripts().into_iter().filter(|x| x.source.is_some()).map(|x| (x.name.to_lowercase(), x.name)).collect();
        let mut out = BTreeSet::new();
        for (name, users) in self.script_uses() {
            if let Some(n) = known.get(&name).filter(|_| users.iter().any(|g| forms.contains(g))) {
                out.insert(n.clone());
            }
        }
        out.into_iter().collect()
    }

    // ---- Dialogue Views ----

    /// The dialogue views of a quest with their editor IDs.
    pub fn views_of(&mut self, quest: GlobalId) -> Vec<(GlobalId, String)> {
        let mut out = Vec::new();
        for g in self.forms_of(Sig(*b"DLVW")) {
            let Some((p, r)) = self.set.winner(g).filter(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)) else { continue };
            if link(self, p, &r.fields().unwrap_or_default(), b"QNAM") == Some(quest) {
                out.push((g, self.editor_id(g)));
            }
        }
        out.sort_by_cached_key(|x| x.1.to_lowercase());
        out
    }

    /// The branches and topics a view was given.
    pub fn view_parts(&self, view: GlobalId) -> (Vec<GlobalId>, Vec<GlobalId>) {
        let Some((p, r)) = self.set.winner(view) else { return Default::default() };
        let f = r.fields().unwrap_or_default();
        let all = |sig: &[u8; 4]| f.iter().filter(|x| x.sig.0 == *sig).filter_map(|x| u32_at(&x.data, 0)).filter(|x| *x != 0).map(|x| self.set.to_global(p, FormId(x))).collect();
        (all(b"BNAM"), all(b"TNAM"))
    }

    /// The topics the infos of a topic lead to.
    pub fn next_topics(&self, infos: &[GlobalId]) -> Vec<GlobalId> {
        let mut out = Vec::new();
        for i in infos.iter().filter_map(|i| self.info(*i)) {
            for x in i.fields.iter().filter(|x| x.sig.0 == *b"TCLT") {
                let g = u32_at(&x.data, 0).filter(|x| *x != 0).map(|x| self.set.to_global(i.plugin, FormId(x)));
                out.extend(g.filter(|g| !out.contains(g)));
            }
        }
        out
    }

    pub fn view_add(&mut self, quest: GlobalId, edid: &str) -> Result<GlobalId> {
        self.placing(&tr!("New Dialogue View {edid}", "Новый вид диалогов {edid}"), |s| {
            // The CK always has the first master under 00 and looks for the picture by the number the view has there.
            if s.active > 0 && s.set.plugins[s.active].masters.is_empty() {
                s.ensure_masters([0])?;
            }
            let g = s.talk_form(b"DLVW", edid)?;
            let mut f = s.open_form(g)?;
            crate::batch::set(&mut f, b"QNAM", Some(&quest.0.to_le_bytes()))?;
            for (sig, n) in [(b"ENAM", 4), (b"DNAM", 1)] {
                crate::batch::set(&mut f, sig, Some(&vec![0; n]))?;
            }
            s.apply_items(&f)?;
            Ok(g)
        })
    }

    /// Only a view of the active plugin itself.
    pub fn view_delete(&mut self, view: GlobalId) -> Result<()> {
        if self.set.winner(view).is_none_or(|(_, r)| r.sig().0 != *b"DLVW") {
            return other(tr!("{view} is not a dialogue view", "{view} — не вид диалогов"));
        }
        self.own_only(&[view])?;
        self.delete(view).map(drop)
    }
}

/// Whether the info asks for the very speaker.
fn names_speaker(f: &[Field]) -> bool {
    openck_conditions::lists(f).is_ok_and(|l| l.iter().flat_map(|l| &l.conditions).any(|c| c.function == GET_IS_ID && c.value != 0))
}

/// Year, month and day of a day counted from 1970.
fn date(days: u64) -> (u32, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    ((yoe + era * 400 + i64::from(m <= 2)) as u32, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Active, OpenOptions};

    #[test]
    fn days() {
        assert_eq!((date(0), date(19_782), date(20_809)), ((1970, 1, 1), (2024, 2, 29), (2026, 12, 22)));
    }

    /// The files of an info: that of a voice which has it, before those that have not.
    #[test]
    fn files_of_an_info() {
        use openck_esp::{Plugin, Record, RecordHeader};
        let root = std::env::temp_dir().join(format!("openck-session-voice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let rec = |sig: &[u8; 4], id: u32, f: Vec<(&[u8; 4], Vec<u8>)>| Record::new(RecordHeader::new(Sig(*sig), FormId(id)), f.into_iter().map(|(s, d)| Field::new(Sig(*s), d)).collect());
        let zs = |t: &str| [t.as_bytes(), &[0]].concat();
        let four = |x: u32| x.to_le_bytes().to_vec();
        let mut p = Plugin { header: crate::open::new_header(), entries: Vec::new() };
        p.header.header.flags.set(RecordFlags::ESM, true);
        p.insert_record(rec(b"QUST", 0x810, vec![(b"EDID", zs("Quest"))])).unwrap();
        // Two voices that everybody may have.
        for (id, name) in [(0x811, "MaleOne"), (0x812, "MaleTwo")] {
            p.insert_record(rec(b"VTYP", id, vec![(b"EDID", zs(name)), (b"DNAM", vec![1])])).unwrap();
            p.insert_record(rec(b"NPC_", id + 0x10, vec![(b"EDID", zs("Man")), (b"VTCK", four(id))])).unwrap();
        }
        p.insert_record(rec(b"DIAL", 0x820, vec![(b"EDID", zs("Topic")), (b"QNAM", four(0x810)), (b"DATA", vec![0; 4]), (b"SNAM", b"CUST".to_vec())])).unwrap();
        let line = [&[0; 12][..], &[1], &[0; 11]].concat();
        p.insert_info(FormId(0x820), rec(b"INFO", 0x830, vec![(b"ENAM", vec![0; 4]), (b"PNAM", four(0)), (b"TRDT", line), (b"NAM1", zs("Hello"))]), None).unwrap();
        let voice = root.join("Data").join("Sound").join("Voice").join("A.esm").join("MaleTwo");
        std::fs::create_dir_all(&voice).unwrap();
        std::fs::write(voice.join("Quest_Topic_00000830_1.wav"), b"RIFF").unwrap();
        std::fs::write(root.join("Data").join("A.esm"), p.to_bytes()).unwrap();
        let s = Session::open(&OpenOptions { game: root.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();
        let v = s.voice_lines(GlobalId(0x830));
        let seen: Vec<(&str, u8, &str, bool)> = v.iter().map(|l| (&l.voice[..], l.number, &l.text[..], l.there)).collect();
        assert_eq!(seen, [("MaleTwo", 1, "Hello", true), ("MaleOne", 1, "Hello", false)]);
        assert!(v[0].file.to_lowercase().ends_with(r"voice\a.esm\maletwo\quest_topic_00000830_1.wav"), "{}", v[0].file);
        assert!(s.voice_lines(GlobalId(0x810)).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A quest of the game with scenes and dialogue goes to files whose rows have all the columns.
    #[test]
    fn files_of_a_quest() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-talk-test.esp".into()) }).unwrap();
        let q = s.forms_of(Sig(*b"QUST")).into_iter().find(|g| s.editor_id(*g) == "MQ101").unwrap();
        let dir = std::env::temp_dir().join(format!("openck-talk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = std::time::Instant::now();
        let (lines, assets) = (s.quest_lines(q), s.voice_assets(q));
        let n = s.export_quest_dialogue(q, &dir.join("quest.txt")).unwrap();
        eprintln!("MQ101: реплик {lines}, файлов голоса {assets}, строк {n}, {:?}", start.elapsed());
        assert!(lines > 100 && n > 100 && assets >= n);
        let table = |p: &str| -> Vec<Vec<String>> {
            let b = std::fs::read(dir.join(p)).unwrap();
            s.encoding.decode(&b).lines().map(|l| l.split('\t').map(String::from).collect()).collect()
        };
        let t = table("quest.txt");
        assert!(t.len() == n + 1 && t[0].len() == 24 && t[1..].iter().all(|r| r.len() == 25), "{:?}", t[1..].iter().find(|r| r.len() != 25));
        // An info without conditions on the speaker may be said by many who have no file: a response is counted once.
        let all: BTreeSet<&String> = t[1..].iter().map(|r| &r[14]).collect();
        let found: BTreeSet<&String> = t.iter().filter(|r| r[16] == "File Found").map(|r| &r[14]).collect();
        eprintln!("файл найден у {} реплик из {}", found.len(), all.len());
        assert!(found.len() * 10 > all.len() * 9);

        let start = std::time::Instant::now();
        let voices = s.scene_voices(q);
        eprintln!("голоса сцен {:?}", start.elapsed());
        assert!(!voices.is_empty());
        let v = voices[0].clone();
        let n = s.export_scene_dialogue(q, &[v.0], &dir).unwrap();
        let t: Vec<Vec<String>> = {
            let b = std::fs::read(dir.join(format!("SceneDialogue_MQ101{}.txt", v.1))).unwrap();
            s.encoding.decode(&b).lines().map(|l| l.split('\t').map(String::from).collect()).collect()
        };
        assert!(n > 0 && t.len() == n + 1 && t.iter().all(|r| r.len() == 12));
        assert!(t[1..].iter().any(|r| r[4] == v.1 && !r[6].is_empty() && !r[3].is_empty()));
        assert!(t[1..].iter().all(|r| (r[4] == v.1) == r[7].is_empty() || r[6].is_empty()));
        std::fs::remove_dir_all(&dir).unwrap();

        eprintln!("экспорт сцен {:?}", start.elapsed());
        assert!(s.quest_scripts(q).iter().all(|x| !x.is_empty()));
        eprintln!("скрипты {:?}", start.elapsed());
        let g = s.view_add(q, "TestView").unwrap();
        assert!(s.views_of(q).iter().any(|x| x.0 == g));
        s.view_delete(g).unwrap();
        assert!(!s.views_of(q).iter().any(|x| x.0 == g));
        eprintln!("виды {:?}", start.elapsed());
        let (mut seen, mut drawn) = (0, 0);
        for g in s.forms_of(Sig(*b"DLVW")) {
            seen += 1;
            drawn += usize::from(s.view_picture(g).is_some_and(|v| !v.nodes.is_empty()));
        }
        eprintln!("видов {seen}, с картинкой {drawn}");
        // Without a file the topics are laid out by their links.
        let g = s.forms_of(Sig(*b"DLVW")).into_iter().find(|g| s.view_picture(*g).is_none() && !s.view_parts(*g).0.is_empty());
        if let Some(g) = g {
            let q = s.open_form(g).unwrap().link(b"QNAM").unwrap();
            let (nodes, links) = crate::view_nodes(&s, q, g);
            assert!(!nodes.is_empty() && links.iter().all(|l| l.0 < nodes.len() && l.2 < nodes.len()));
        }
    }
}
