//! Who can say a response: INFO voice types by conditions, quest aliases and scenes.
//!
//! The CK shows a list of voice types for a response and expects files by it. How exactly it computes it
//! is unknown ⚠. Here is an approximation checked against the test set's files (docs/formats/audio-lip.md):
//! every NPC of the set (with templates applied) is a speaker candidate, conditions that depend on the speaker
//! are evaluated on its data, the rest are "maybe".

use std::collections::{BTreeSet, HashMap};

use openck_conditions::{Comparison, Condition, Op, flag, groups, run_on};
use openck_esp::{Field, FormId, Sig};
use openck_plugins::{GlobalId, PluginSet};

/// The player's base form: it does not say INFO responses.
const PLAYER: GlobalId = GlobalId(0x7);
/// Template flags in ACBS ⚠ (per the xEdit schema): which NPC data is taken from the template.
const USE_TRAITS: u16 = 0x01;
const USE_STATS: u16 = 0x02;
const USE_FACTIONS: u16 = 0x04;
/// We do not go deeper along templates and external aliases: the data has cycles.
const MAX_DEPTH: usize = 16;
/// How many variants of one NPC (through templates from LVLN) we take.
const MAX_VARIANTS: usize = 64;

/// Voice type: the "Allow Default Dialog" flag in DNAM ⚠.
pub const VOICE_ALLOW_DEFAULT: u8 = 0x01;

/// One possible speaker: an NPC with data after templates are applied.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Candidate {
    pub npc: GlobalId,
    pub voice: Option<GlobalId>,
    pub race: Option<GlobalId>,
    pub female: bool,
    pub class: Option<GlobalId>,
    /// Faction and rank.
    pub factions: Vec<(GlobalId, i8)>,
}

/// A voice type of the set.
#[derive(Clone, Debug)]
pub struct VoiceType {
    pub id: GlobalId,
    pub edid: String,
    pub flags: u8,
}

/// What fills a quest alias.
#[derive(Clone, Debug, Default)]
struct Alias {
    /// The quest record's plugin (condition FormIDs are its).
    plugin: usize,
    /// A unique actor, a forced reference or a created object; `None` means not set.
    npcs: Option<Vec<GlobalId>>,
    /// The alias's VTCK: allowed voice types.
    voices: Option<Vec<GlobalId>>,
    /// Reference search conditions.
    conds: Vec<Condition>,
    preds: Vec<Vec<Pred>>,
    /// An external alias: quest and index.
    external: Option<(GlobalId, u32)>,
}

#[derive(Clone, Debug, Default)]
struct Quest {
    plugin: usize,
    /// The quest's dialogue conditions (CTDA before the first NEXT).
    dialogue: Vec<Condition>,
    dialogue_preds: Vec<Vec<Pred>>,
    aliases: HashMap<u32, Alias>,
}

/// Raw NPC_ data without templates.
#[derive(Clone, Debug)]
struct Npc {
    template: Option<GlobalId>,
    template_flags: u16,
    voice: Option<GlobalId>,
    race: Option<GlobalId>,
    female: bool,
    class: Option<GlobalId>,
    factions: Vec<(GlobalId, i8)>,
}

/// What came out for an INFO.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InfoVoices {
    /// Speakers' voice types.
    pub voices: BTreeSet<GlobalId>,
    /// Conditions, scenes or Speaker excluded at least one candidate. `false` means any NPC can say the response: the
    /// list of
    /// voice types then says nothing about the needed files.
    pub restricted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tri {
    No,
    Yes,
    Maybe,
}

/// What a condition checks on the speaker.
#[derive(Clone, Debug)]
enum Test {
    Id(GlobalId),
    Voice(Vec<GlobalId>),
    Race(GlobalId),
    Female(bool),
    Class(GlobalId),
    InFaction(GlobalId),
    Alias(GlobalId, u32),
    /// A quest alias that will become known after building.
    AliasOf(u32),
    /// Not about the speaker, or not supported.
    Unknown,
}

#[derive(Clone, Debug)]
struct Pred {
    test: Test,
    op: Op,
    value: f32,
}

/// Set data for computing speakers.
pub struct Speakers<'a> {
    set: &'a PluginSet,
    pub candidates: Vec<Candidate>,
    pub voice_types: HashMap<GlobalId, VoiceType>,
    lists: HashMap<GlobalId, Vec<GlobalId>>,
    quests: HashMap<GlobalId, Quest>,
    /// Scene response topic → candidates that can play actors with this topic; `None` means
    /// anyone.
    scene_pool: HashMap<GlobalId, Option<Vec<usize>>>,
    by_npc: HashMap<GlobalId, Vec<usize>>,
}

fn field<'f>(fs: &'f [Field], sig: &[u8; 4]) -> Option<&'f Field> {
    fs.iter().find(|f| f.sig == Sig::new(sig))
}

fn u32_of(f: &Field) -> Option<u32> {
    Some(u32::from_le_bytes(f.data.get(..4)?.try_into().ok()?))
}

fn edid(fs: &[Field]) -> Option<String> {
    let f = field(fs, b"EDID")?;
    let d = f.data.strip_suffix(b"\0").unwrap_or(&f.data);
    Some(String::from_utf8_lossy(d).into_owned())
}

impl<'a> Speakers<'a> {
    /// Build from the winning record versions of the set.
    pub fn build(set: &'a PluginSet) -> Speakers<'a> {
        let mut npcs: HashMap<GlobalId, Npc> = HashMap::new();
        let mut leveled: HashMap<GlobalId, Vec<GlobalId>> = HashMap::new();
        let mut races: HashMap<GlobalId, [Option<GlobalId>; 2]> = HashMap::new();
        let mut voice_types = HashMap::new();
        let mut lists = HashMap::new();
        let mut quests = HashMap::new();
        let mut scenes: Vec<(usize, Vec<Field>)> = Vec::new();
        let sigs: [&[u8; 4]; 9] = [
            b"NPC_", b"LVLN", b"RACE", b"VTYP", b"FLST", b"QUST", b"SCEN", b"TACT", b"ACTI",
        ];
        // Talking activators: the voice type in VNAM.
        let mut talking: Vec<Candidate> = Vec::new();
        for g in set.forms() {
            let Some((p, rec)) = set.winner(g) else {
                continue;
            };
            if !sigs.iter().any(|s| rec.sig() == Sig::new(s)) {
                continue;
            }
            let Ok(fs) = rec.fields() else { continue };
            let gl = |id: u32| (id != 0).then(|| set.to_global(p, FormId(id)));
            let form = |sig: &[u8; 4]| field(&fs, sig).and_then(u32_of).and_then(gl);
            match rec.sig().as_bytes() {
                b"NPC_" => {
                    let acbs = field(&fs, b"ACBS").map(|f| &f.data[..]).unwrap_or(&[]);
                    let factions = fs
                        .iter()
                        .filter(|f| f.sig == Sig::new(b"SNAM") && f.data.len() >= 5)
                        .filter_map(|f| Some((gl(u32_of(f)?)?, f.data[4] as i8)))
                        .collect();
                    npcs.insert(
                        g,
                        Npc {
                            template: form(b"TPLT"),
                            template_flags: acbs
                                .get(18..20)
                                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                                .unwrap_or(0),
                            voice: form(b"VTCK"),
                            race: form(b"RNAM"),
                            female: acbs.first().is_some_and(|b| b & 1 != 0),
                            class: form(b"CNAM"),
                            factions,
                        },
                    );
                }
                b"LVLN" => {
                    let v = fs
                        .iter()
                        .filter(|f| f.sig == Sig::new(b"LVLO") && f.data.len() >= 8)
                        .filter_map(|f| gl(u32::from_le_bytes(f.data[4..8].try_into().unwrap())))
                        .collect();
                    leveled.insert(g, v);
                }
                b"RACE" => {
                    if let Some(f) = field(&fs, b"VTCK").filter(|f| f.data.len() >= 8) {
                        let m = u32::from_le_bytes(f.data[..4].try_into().unwrap());
                        let w = u32::from_le_bytes(f.data[4..8].try_into().unwrap());
                        races.insert(g, [gl(m), gl(w)]);
                    }
                }
                b"VTYP" => {
                    voice_types.insert(
                        g,
                        VoiceType {
                            id: g,
                            edid: edid(&fs).unwrap_or_default(),
                            flags: field(&fs, b"DNAM")
                                .and_then(|f| f.data.first().copied())
                                .unwrap_or(0),
                        },
                    );
                }
                b"FLST" => {
                    let v = fs
                        .iter()
                        .filter(|f| f.sig == Sig::new(b"LNAM"))
                        .filter_map(|f| gl(u32_of(f)?))
                        .collect();
                    lists.insert(g, v);
                }
                b"QUST" => {
                    quests.insert(g, read_quest(set, p, &fs));
                }
                b"SCEN" => scenes.push((p, fs)),
                b"TACT" | b"ACTI" => {
                    if let Some(v) = form(b"VNAM") {
                        talking.push(Candidate {
                            npc: g,
                            voice: Some(v),
                            race: None,
                            female: false,
                            class: None,
                            factions: Vec::new(),
                        });
                    }
                }
                _ => {}
            }
        }
        // Forced references and created objects of aliases → base NPCs (or talking
        // activators).
        let talking_ids: std::collections::HashSet<GlobalId> =
            talking.iter().map(|c| c.npc).collect();
        let base = |g: GlobalId| -> GlobalId {
            let Some((p, r)) = set.winner(g) else {
                return g;
            };
            if r.sig() != Sig::new(b"ACHR") && r.sig() != Sig::new(b"REFR") {
                return g;
            }
            r.fields()
                .ok()
                .and_then(|f| field(&f, b"NAME").and_then(u32_of))
                .map_or(g, |b| set.to_global(p, FormId(b)))
        };
        let flatten = |g: GlobalId| -> Vec<GlobalId> {
            let mut out = Vec::new();
            let mut stack = vec![(g, 0)];
            while let Some((g, d)) = stack.pop() {
                let g = base(g);
                if npcs.contains_key(&g) || talking_ids.contains(&g) {
                    out.push(g);
                } else if let Some(l) = leveled.get(&g)
                    && d < MAX_DEPTH
                {
                    stack.extend(l.iter().map(|&x| (x, d + 1)));
                }
            }
            out
        };
        for q in quests.values_mut() {
            for a in q.aliases.values_mut() {
                if let Some(v) = a.npcs.take() {
                    a.npcs = Some(v.into_iter().flat_map(flatten).collect());
                }
            }
        }

        let mut scene_topics: HashMap<GlobalId, Vec<(GlobalId, u32)>> = HashMap::new();
        for (p, fs) in &scenes {
            // The last one: a PNAM of an action, before it, is a package.
            let Some(quest) = fs
                .iter()
                .rfind(|f| f.sig.0 == *b"PNAM")
                .and_then(u32_of)
                .filter(|&x| x != 0)
                .map(|x| set.to_global(*p, FormId(x)))
            else {
                continue;
            };
            let mut ty: Option<u16> = None;
            let mut actor = None;
            for f in fs {
                match f.sig.as_bytes() {
                    b"ANAM" if f.data.len() == 2 => {
                        ty = Some(u16::from_le_bytes([f.data[0], f.data[1]]));
                        actor = None;
                    }
                    b"ANAM" => ty = None,
                    b"ALID" if ty.is_some() => actor = u32_of(f),
                    b"DATA" if ty == Some(0) => {
                        if let (Some(t), Some(a)) = (u32_of(f).filter(|&x| x != 0), actor) {
                            scene_topics
                                .entry(set.to_global(*p, FormId(t)))
                                .or_default()
                                .push((quest, a));
                        }
                    }
                    _ => {}
                }
            }
        }

        // Candidates: all NPCs except the player, with templates.
        let mut memo: HashMap<GlobalId, Vec<Candidate>> = HashMap::new();
        let mut ids: Vec<GlobalId> = npcs.keys().copied().filter(|&g| g != PLAYER).collect();
        ids.sort();
        let mut candidates = Vec::new();
        let mut by_npc: HashMap<GlobalId, Vec<usize>> = HashMap::new();
        for g in ids {
            for mut c in resolve(g, &npcs, &leveled, &mut memo, 0) {
                c.npc = g;
                if c.voice.is_none()
                    && let Some(r) = c.race.and_then(|r| races.get(&r))
                {
                    c.voice = r[c.female as usize];
                }
                by_npc.entry(g).or_default().push(candidates.len());
                candidates.push(c);
            }
        }
        // VTCK not pointing to a voice type (a broken reference): no voice.
        for c in &mut candidates {
            if c.voice.is_some_and(|v| !voice_types.contains_key(&v)) {
                c.voice = None;
            }
        }
        // An ACTI's VNAM is usually the activation sound, not a voice type.
        talking.retain(|c| c.voice.is_some_and(|v| voice_types.contains_key(&v)));
        talking.sort_by_key(|c| c.npc);
        for c in talking {
            by_npc.entry(c.npc).or_default().push(candidates.len());
            candidates.push(c);
        }
        let mut sp = Speakers {
            set,
            candidates,
            voice_types,
            lists,
            quests: HashMap::new(),
            scene_pool: HashMap::new(),
            by_npc,
        };
        // Conditions come after form lists: GetIsVoiceType expands FLST.
        for q in quests.values_mut() {
            q.dialogue_preds = sp.compile_list(q.plugin, None, &q.dialogue);
        }
        let ids: Vec<GlobalId> = quests.keys().copied().collect();
        for qid in ids {
            let q = quests.get_mut(&qid).unwrap();
            for a in q.aliases.values_mut() {
                a.preds = sp.compile_list(a.plugin, Some(qid), &a.conds);
                // The alias's VTCK is a voice type or an FLST of types.
                if let Some(v) = a.voices.take() {
                    a.voices = Some(v.into_iter().flat_map(|g| sp.voice_list(g)).collect());
                }
            }
            for p in q.dialogue_preds.iter_mut().flatten() {
                if let Test::AliasOf(a) = p.test {
                    p.test = Test::Alias(qid, a);
                }
            }
        }
        sp.quests = quests;
        // Who can play a scene actor: by alias, once per (quest, alias) pair.
        let mut by_alias: HashMap<(GlobalId, u32), Option<Vec<usize>>> = HashMap::new();
        for (topic, actors) in scene_topics {
            let mut pool: Option<Vec<usize>> = Some(Vec::new());
            for qa in actors {
                let one = by_alias.entry(qa).or_insert_with(|| {
                    let v: Vec<usize> = (0..sp.candidates.len())
                        .filter(|&i| sp.alias(qa.0, qa.1, &sp.candidates[i], 0) != Tri::No)
                        .collect();
                    (v.len() < sp.candidates.len()).then_some(v)
                });
                match (one, &mut pool) {
                    (None, _) => pool = None,
                    (Some(v), Some(acc)) => acc.extend(v.iter().copied()),
                    (Some(_), None) => {}
                }
            }
            if let Some(v) = &mut pool {
                v.sort_unstable();
                v.dedup();
            }
            sp.scene_pool.insert(topic, pool);
        }
        sp
    }

    /// A voice type or a form list (FLST) → voice types.
    fn voice_list(&self, g: GlobalId) -> Vec<GlobalId> {
        match self.lists.get(&g) {
            Some(l) => l.clone(),
            None => vec![g],
        }
    }

    fn compile(&self, p: usize, quest: Option<GlobalId>, c: &Condition) -> Pred {
        let value = match c.comparison() {
            Comparison::Float(v) => Some(v),
            Comparison::Global(_) => None,
        };
        let g = |k: usize| self.set.to_global(p, FormId(c.params[k]));
        let test = if c.run_on != run_on::SUBJECT || c.has(flag::SWAP) || value.is_none() {
            Test::Unknown
        } else {
            match c.function_def().map(|f| f.name) {
                Some("GetIsID") => Test::Id(g(0)),
                Some("GetIsVoiceType") => Test::Voice(self.voice_list(g(0))),
                Some("GetIsRace") => Test::Race(g(0)),
                Some("GetIsSex") => Test::Female(c.params[0] == 1),
                Some("GetIsClass") => Test::Class(g(0)),
                Some("GetInFaction") => Test::InFaction(g(0)),
                // Ranks in response conditions are almost always set by a script: we do not judge by the data.
                Some("GetFactionRank") => Test::Unknown,
                Some("GetIsAliasRef") => match quest {
                    Some(q) => Test::Alias(q, c.params[0]),
                    None => Test::AliasOf(c.params[0]),
                },
                _ => Test::Unknown,
            }
        };
        Pred {
            test,
            op: c.op,
            value: value.unwrap_or(0.0),
        }
    }

    fn compile_list(&self, p: usize, quest: Option<GlobalId>, cs: &[Condition]) -> Vec<Vec<Pred>> {
        groups(cs)
            .into_iter()
            .map(|r| cs[r].iter().map(|c| self.compile(p, quest, c)).collect())
            .collect()
    }

    fn test(&self, pr: &Pred, c: &Candidate, depth: usize) -> Tri {
        let b = |x: bool| x as i32 as f32;
        let v = match &pr.test {
            Test::Unknown | Test::AliasOf(_) => return Tri::Maybe,
            Test::Id(g) => b(c.npc == *g),
            Test::Voice(l) => match c.voice {
                Some(v) => b(l.contains(&v)),
                None => return Tri::Maybe,
            },
            Test::Race(g) => match c.race {
                Some(r) => b(r == *g),
                // A talking activator has no race; the CK does not offer it under a race condition.
                None => 0.0,
            },
            Test::Female(f) => b(c.female == *f),
            Test::Class(g) => match c.class {
                Some(x) => b(x == *g),
                None => return Tri::Maybe,
            },
            // Rank −1 is also a member: Elda has JobInnkeeperFaction with rank −1, and the archive has innkeeper
            // response files for
            // her voice.
            Test::InFaction(g) => b(c.factions.iter().any(|f| f.0 == *g)),
            Test::Alias(q, a) => match self.alias(*q, *a, c, depth) {
                Tri::Yes => 1.0,
                Tri::No => 0.0,
                Tri::Maybe => return Tri::Maybe,
            },
        };
        let ok = match pr.op {
            Op::Eq => v == pr.value,
            Op::Ne => v != pr.value,
            Op::Gt => v > pr.value,
            Op::Ge => v >= pr.value,
            Op::Lt => v < pr.value,
            Op::Le => v <= pr.value,
            Op::Invalid(_) => return Tri::Maybe,
        };
        if ok { Tri::Yes } else { Tri::No }
    }

    /// OR groups joined by AND.
    fn eval(&self, gs: &[Vec<Pred>], c: &Candidate, depth: usize) -> Tri {
        let mut all = Tri::Yes;
        for g in gs {
            let mut any = Tri::No;
            for pr in g {
                match self.test(pr, c, depth) {
                    Tri::Yes => {
                        any = Tri::Yes;
                        break;
                    }
                    Tri::Maybe => any = Tri::Maybe,
                    Tri::No => {}
                }
            }
            match any {
                Tri::No => return Tri::No,
                Tri::Maybe => all = Tri::Maybe,
                Tri::Yes => {}
            }
        }
        all
    }

    /// Whether a candidate can fill an alias.
    fn alias(&self, q: GlobalId, a: u32, c: &Candidate, depth: usize) -> Tri {
        if depth > MAX_DEPTH {
            return Tri::Maybe;
        }
        let Some(al) = self.quests.get(&q).and_then(|x| x.aliases.get(&a)) else {
            return Tri::Maybe;
        };
        if let Some((eq, ea)) = al.external {
            return self.alias(eq, ea, c, depth + 1);
        }
        if let Some(v) = &al.voices
            && !v.is_empty()
            && !c.voice.is_some_and(|x| v.contains(&x))
        {
            return Tri::No;
        }
        if self.eval(&al.preds, c, depth + 1) == Tri::No {
            return Tri::No;
        }
        match &al.npcs {
            Some(n) if n.contains(&c.npc) => Tri::Yes,
            Some(n) if !n.is_empty() => Tri::No,
            _ => Tri::Maybe,
        }
    }

    /// A response's voice types. `p` is the INFO record's plugin (its condition FormIDs), `quest` is the topic's quest.
    pub fn info(
        &self,
        p: usize,
        info: &[Field],
        quest: Option<GlobalId>,
        topic: GlobalId,
    ) -> InfoVoices {
        self.info_with(p, info, quest, topic, &mut |_| ())
    }

    /// The same; `who` gets every candidate that can say the response.
    pub fn info_with(
        &self,
        p: usize,
        info: &[Field],
        quest: Option<GlobalId>,
        topic: GlobalId,
        who: &mut dyn FnMut(&Candidate),
    ) -> InfoVoices {
        let own = openck_conditions::lists(info)
            .map(|ls| {
                ls.into_iter()
                    .flat_map(|l| l.conditions)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut gs = self.compile_list(p, quest, &own);
        if let Some(qd) = quest.and_then(|q| self.quests.get(&q)) {
            gs.extend(qd.dialogue_preds.iter().cloned());
        }
        // Speaker (ANAM) is a specific NPC ⚠.
        let speaker = field(info, b"ANAM")
            .and_then(u32_of)
            .filter(|&x| x != 0)
            .map(|x| self.set.to_global(p, FormId(x)));
        // `GetIsID(X) == 1` names the speaker directly: scene actors no longer matter.
        let named = gs.iter().any(|g| {
            !g.is_empty() && g.iter().all(|p| matches!(p.test, Test::Id(_)) && p.op == Op::Eq && p.value == 1.0)
        });
        let scene = self.scene_pool.get(&topic).and_then(|x| x.as_ref()).filter(|_| !named);
        let pool: Vec<usize> = match (speaker, scene) {
            (Some(s), sc) => self
                .by_npc
                .get(&s)
                .into_iter()
                .flatten()
                .copied()
                .filter(|i| sc.is_none_or(|v| v.binary_search(i).is_ok()))
                .collect(),
            (None, Some(v)) => v.clone(),
            (None, None) => (0..self.candidates.len()).collect(),
        };
        let mut out = InfoVoices::default();
        // The CK drops an unverifiable condition from an OR group: the others do the filtering (`HasMagicEffect … OR
        // GetIsVoiceType …` gives only the voice types from the list). A group without verifiable conditions excludes
        // no one.
        for g in &mut gs {
            g.retain(|p| !matches!(p.test, Test::Unknown | Test::AliasOf(_)));
        }
        gs.retain(|g| !g.is_empty());
        // Without verifiable conditions, a scene and Speaker, and also when a voice type is negated, the CK offers only
        // types
        // with the Allow Default Dialog flag: the others are for those the response names directly.
        let negated = |p: &Pred| {
            let is = |v: f32| match p.op {
                Op::Eq => v == p.value,
                Op::Ne => v != p.value,
                Op::Gt => v > p.value,
                Op::Ge => v >= p.value,
                Op::Lt => v < p.value,
                Op::Le => v <= p.value,
                Op::Invalid(_) => true,
            };
            matches!(p.test, Test::Voice(_)) && is(0.0) && !is(1.0)
        };
        let open = gs.is_empty() && speaker.is_none() && scene.is_none();
        let default_only = open || gs.iter().any(|g| g.iter().any(negated));
        let mut passed = 0;
        for c in pool.into_iter().map(|i| &self.candidates[i]) {
            if self.eval(&gs, c, 0) == Tri::No {
                continue;
            }
            passed += 1;
            who(c);
            if let Some(v) = c.voice
                && (!default_only || self.voice_types.get(&v).is_some_and(|t| t.flags & VOICE_ALLOW_DEFAULT != 0))
            {
                out.voices.insert(v);
            }
        }
        // Negations like `GetIsVoiceType(X) == 0` exclude only a few: such a response is in effect for
        // everyone, and the archives have its files only for those who actually say it.
        out.restricted = passed * 2 <= self.candidates.len();
        out
    }
}

fn read_quest(set: &PluginSet, p: usize, fs: &[Field]) -> Quest {
    let gl = |id: u32| (id != 0).then(|| set.to_global(p, FormId(id)));
    let mut q = Quest {
        plugin: p,
        ..Default::default()
    };
    let mut after_next = false;
    // The current alias: its index and whether it is a reference alias (ALST); location aliases (ALLS) have no
    // speakers.
    let mut cur: Option<(u32, bool)> = None;
    let mut ext_quest = None;
    for f in fs {
        let s = f.sig.as_bytes();
        match s {
            b"NEXT" => after_next = true,
            b"ALST" | b"ALLS" => {
                cur = u32_of(f).map(|a| (a, s == b"ALST"));
                if let Some((a, true)) = cur {
                    q.aliases.insert(
                        a,
                        Alias {
                            plugin: p,
                            ..Default::default()
                        },
                    );
                }
                ext_quest = None;
            }
            b"ALED" => cur = None,
            b"CTDA" => {
                let Ok(c) = Condition::decode(&f.data) else {
                    continue;
                };
                match cur {
                    Some((a, true)) => q.aliases.get_mut(&a).unwrap().conds.push(c),
                    Some(_) => {}
                    None if !after_next => q.dialogue.push(c),
                    None => {}
                }
            }
            _ => {
                let Some((a, true)) = cur else { continue };
                let al = q.aliases.get_mut(&a).unwrap();
                let v = u32_of(f).and_then(gl);
                match s {
                    b"ALUA" | b"ALFR" | b"ALCO" => {
                        if let Some(v) = v {
                            al.npcs.get_or_insert_with(Vec::new).push(v);
                        }
                    }
                    b"VTCK" => {
                        if let Some(v) = v {
                            al.voices.get_or_insert_with(Vec::new).push(v);
                        }
                    }
                    b"ALEQ" => ext_quest = v,
                    b"ALEA" => {
                        if let (Some(eq), Some(ea)) = (ext_quest, u32_of(f)) {
                            al.external = Some((eq, ea));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    q
}

/// An NPC with all its template variants.
fn resolve(
    g: GlobalId,
    npcs: &HashMap<GlobalId, Npc>,
    leveled: &HashMap<GlobalId, Vec<GlobalId>>,
    memo: &mut HashMap<GlobalId, Vec<Candidate>>,
    depth: usize,
) -> Vec<Candidate> {
    if let Some(v) = memo.get(&g) {
        return v.clone();
    }
    let mut out: Vec<Candidate> = Vec::new();
    if depth > MAX_DEPTH {
        return out;
    }
    if let Some(n) = npcs.get(&g) {
        let own = Candidate {
            npc: g,
            voice: n.voice,
            race: n.race,
            female: n.female,
            class: n.class,
            factions: n.factions.clone(),
        };
        let uses = n.template_flags & (USE_TRAITS | USE_STATS | USE_FACTIONS);
        let from = match n.template {
            Some(t) if uses != 0 => resolve(t, npcs, leveled, memo, depth + 1),
            _ => Vec::new(),
        };
        if from.is_empty() {
            out.push(own.clone());
        }
        for t in from {
            let mut c = own.clone();
            if uses & USE_TRAITS != 0 {
                c.voice = t.voice;
                c.race = t.race;
                c.female = t.female;
            }
            if uses & USE_STATS != 0 {
                c.class = t.class;
            }
            if uses & USE_FACTIONS != 0 {
                c.factions = t.factions;
            }
            if !out.contains(&c) {
                out.push(c);
            }
        }
    } else if let Some(l) = leveled.get(&g) {
        for &x in l {
            for c in resolve(x, npcs, leveled, memo, depth + 1) {
                if !out.contains(&c) {
                    out.push(c);
                }
            }
        }
    }
    out.truncate(MAX_VARIANTS);
    memo.insert(g, out.clone());
    out
}
