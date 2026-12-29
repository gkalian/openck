//! The Dialogue window's side of the plugin (docs/ck/dialogue.md): quests, branches, topics and infos as the lists show
//! them, and new branches, topics and infos. Fields of a form are edited through [`Form`] and [`Session::apply`].

use std::collections::{BTreeMap, BTreeSet, HashMap};

use openck_conditions::{Comparison, Condition, run_on};
use openck_dialogue::quest::export::topic_order;
use openck_dialogue::voice::Speakers;
use openck_edit::forms::{Names, Place, create};
use openck_esp::{Field, FormId, GroupType, RecordFlags, Sig};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;

use crate::batch::set;
use crate::folders::{find, u32_at};
use crate::fragment::QuestAlias;
use crate::{Result, RowState, Session, other};

/// The categories of topics, by their number in DATA; the tabs of the window.
pub const CATEGORIES: [&str; 8] =
    ["Player Dialogue", "Favor Dialogue", "Scenes", "Combat", "Favors", "Detection", "Service", "Miscellaneous"];

/// The subtypes by their number in DATA, from the CK's table: name, category, SNAM.
pub const SUBTYPES: [(&str, u8, &[u8; 4]); 103] = [
    ("Custom", 0, b"CUST"),
    ("ForceGreet", 0, b"PFGT"),
    ("Rumors", 0, b"RUMO"),
    ("Custom", 1, b"FVDL"),
    ("Intimidate", 1, b"INTI"),
    ("Flatter", 1, b"FLAT"),
    ("Bribe", 1, b"BRIB"),
    ("AskGift", 1, b"ASKG"),
    ("Gift", 1, b"GIFF"),
    ("AskFavor", 1, b"ASKF"),
    ("Favor", 1, b"FAVO"),
    ("ShowRelationships", 1, b"SHRE"),
    ("Follow", 1, b"FOLL"),
    ("Reject", 1, b"FRJT"),
    ("Custom", 2, b"SCEN"),
    ("Show", 4, b"SHOW"),
    ("Agree", 4, b"AGRE"),
    ("Refuse", 4, b"REFU"),
    ("ExitFavorState", 4, b"FEXT"),
    ("MoralRefusal", 4, b"MREF"),
    ("FlyingMountLand", 4, b"FMLX"),
    ("FlyingMountCancelLand", 4, b"FMXL"),
    ("FlyingMountAcceptTarget", 4, b"FMAT"),
    ("FlyingMountRejectTarget", 4, b"FMRT"),
    ("FlyingMountNoTarget", 4, b"FMNT"),
    ("FlyingMountDestinationReached", 4, b"FMDR"),
    ("Attack", 3, b"ATCK"),
    ("PowerAttack", 3, b"POAT"),
    ("Bash", 3, b"BASH"),
    ("Hit", 3, b"HIT_"),
    ("Flee", 3, b"FLEE"),
    ("BleedOut", 3, b"BLED"),
    ("AvoidThreat", 3, b"AVTH"),
    ("Death", 3, b"DETH"),
    ("GroupStrategy", 3, b"GRST"),
    ("Block", 3, b"BLOC"),
    ("Taunt", 3, b"TAUT"),
    ("AllyKilled", 3, b"ALKL"),
    ("Steal", 3, b"STEA"),
    ("Yield", 3, b"YIEL"),
    ("AcceptYield", 3, b"ACYI"),
    ("PickpocketCombat", 3, b"PICC"),
    ("Assault", 3, b"ASSA"),
    ("Murder", 3, b"MURD"),
    ("AssaultNC", 3, b"ASNC"),
    ("MurderNC", 3, b"MUNC"),
    ("PickpocketNC", 3, b"PICN"),
    ("StealFromNC", 3, b"STFN"),
    ("TrespassAgainstNC", 3, b"TRAN"),
    ("Trespass", 3, b"TRES"),
    ("WereTransformCrime", 3, b"WTCR"),
    ("VoicePowerStartShort", 3, b"VPSS"),
    ("VoicePowerStartLong", 3, b"VPSL"),
    ("VoicePowerEndShort", 3, b"VPES"),
    ("VoicePowerEndLong", 3, b"VPEL"),
    ("AlertIdle", 5, b"ALIL"),
    ("LostIdle", 5, b"LOIL"),
    ("NormalToAlert", 5, b"NOTA"),
    ("AlertToCombat", 5, b"ALTC"),
    ("NormalToCombat", 5, b"NOTC"),
    ("AlertToNormal", 5, b"ALTN"),
    ("CombatToNormal", 5, b"COTN"),
    ("CombatToLost", 5, b"COLO"),
    ("LostToNormal", 5, b"LOTN"),
    ("LostToCombat", 5, b"LOTC"),
    ("DetectFriendDie", 5, b"DFDA"),
    ("ServiceRefusal", 6, b"SERU"),
    ("Repair", 6, b"REPA"),
    ("Travel", 6, b"TRAV"),
    ("Training", 6, b"TRAI"),
    ("BarterExit", 6, b"BAEX"),
    ("RepairExit", 6, b"REEX"),
    ("Recharge", 6, b"RECH"),
    ("RechargeExit", 6, b"RCEX"),
    ("TrainingExit", 6, b"TREX"),
    ("ObserveCombat", 7, b"OBCO"),
    ("NoticeCorpse", 7, b"NOTI"),
    ("TimeToGo", 7, b"TITG"),
    ("Goodbye", 7, b"GBYE"),
    ("Hello", 7, b"HELO"),
    ("SwingMeleeWeapon", 7, b"SWMW"),
    ("ShootBow", 7, b"FIWE"),
    ("ZKeyObject", 7, b"ZKEY"),
    ("Jump", 7, b"JUMP"),
    ("KnockOverObject", 7, b"KNOO"),
    ("DestroyObject", 7, b"DEOB"),
    ("StandonFurniture", 7, b"STOF"),
    ("LockedObject", 7, b"LOOB"),
    ("PickpocketTopic", 7, b"PICT"),
    ("PursueIdleTopic", 7, b"PURS"),
    ("SharedInfo", 7, b"IDAT"),
    ("PlayerCastProjectileSpell", 7, b"PCPS"),
    ("PlayerCastSelfSpell", 7, b"PCSS"),
    ("PlayerShout", 7, b"PCSH"),
    ("Idle", 7, b"IDLE"),
    ("EnterSprintBreath", 7, b"BREA"),
    ("EnterBowZoomBreath", 7, b"ENBZ"),
    ("ExitBowZoomBreath", 7, b"EXBZ"),
    ("ActorCollidewithActor", 7, b"ACAC"),
    ("PlayerinIronSights", 7, b"PIRN"),
    ("OutofBreath", 7, b"OUTB"),
    ("CombatGrunt", 7, b"GRNT"),
    ("LeaveWaterBreath", 7, b"LWBS"),
];

/// INFO flags (ENAM).
pub mod info_flag {
    pub const GOODBYE: u16 = 0x1;
    pub const RANDOM: u16 = 0x2;
    pub const SAY_ONCE: u16 = 0x4;
    pub const ON_ACTIVATION: u16 = 0x8;
    pub const REFUSAL: u16 = 0x10;
    pub const RANDOM_END: u16 = 0x20;
    pub const INVISIBLE_CONTINUE: u16 = 0x40;
    pub const WALK_AWAY: u16 = 0x80;
    pub const WALK_AWAY_INVISIBLE: u16 = 0x100;
    pub const FORCE_SUBTITLE: u16 = 0x200;
    pub const CAN_MOVE: u16 = 0x400;
    pub const NO_LIP: u16 = 0x800;
    pub const POST_PROCESS: u16 = 0x1000;
    pub const SPENDS_FAVOR: u16 = 0x4000;
}

/// Condition functions the list of infos has columns for.
const IN_FACTION: u16 = 71;
const IS_ID: u16 = 72;
const IS_VOICE: u16 = 426;
const IS_ALIAS: u16 = 566;

/// The column Flags of the CK. Walk Away has two letters there: the CK asks for the same bit twice.
fn letters(flags: u16, prompt: bool, reset: u16) -> String {
    use info_flag::*;
    let random = if flags & RANDOM_END != 0 { "E" } else { "R" };
    let all = [
        (flags & RANDOM != 0, random),
        (flags & GOODBYE != 0, "G"),
        (flags & SAY_ONCE != 0, "S"),
        (flags & REFUSAL != 0, "I"),
        (prompt, "P"),
        (flags & WALK_AWAY != 0, "CW"),
        (flags & WALK_AWAY_INVISIBLE != 0, "V"),
        (flags & SPENDS_FAVOR != 0, "F"),
    ];
    let mut s: String = all.iter().filter(|x| x.0).map(|x| x.1).collect();
    if reset > 0 {
        s += &format!("O({:.2})", f32::from(reset) / 65535.0 * 24.0);
    }
    s
}

#[derive(Clone, Debug, PartialEq)]
pub struct TalkQuest {
    pub form: GlobalId,
    pub edid: String,
    /// Topics by category.
    pub topics: [usize; 8],
    pub state: RowState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TalkBranch {
    pub form: GlobalId,
    pub edid: String,
    pub quest: Option<GlobalId>,
    pub start: Option<GlobalId>,
    /// 1 — Top-Level, 2 — Blocking, 4 — Exclusive.
    pub flags: u32,
    /// 0 — Player, 1 — Command (the Favor Dialogue tab).
    pub category: u32,
    pub state: RowState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TalkTopic {
    pub form: GlobalId,
    pub edid: String,
    /// What the player says (FULL).
    pub text: String,
    pub quest: Option<GlobalId>,
    pub branch: Option<GlobalId>,
    pub category: u8,
    pub subtype: u16,
    pub priority: f32,
    /// In the order the game asks them; deleted ones are left out.
    pub infos: Vec<GlobalId>,
    pub state: RowState,
}

/// Quests, branches and topics of the set.
#[derive(Clone, Debug, Default)]
pub struct Talk {
    /// By editor ID.
    pub quests: Vec<TalkQuest>,
    pub branches: BTreeMap<GlobalId, TalkBranch>,
    pub topics: BTreeMap<GlobalId, TalkTopic>,
}

/// A row of the list of infos: the CK's columns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TalkInfo {
    /// The response texts, a line each; of the shared info, if this one has it.
    pub text: String,
    pub edid: String,
    pub flags: u16,
    /// The flags in letters of the CK's list.
    pub letters: String,
    pub responses: usize,
    /// From the conditions: who speaks and to whom, with NOT if that is asked not to be true.
    pub speaker: String,
    pub target: String,
    pub voice: String,
    pub faction: String,
    pub conditions: String,
    pub script: bool,
    pub shared: bool,
}

/// Editor IDs for the text of conditions of plugin `plugin`; `None` when the FormIDs are global already.
pub struct SessionNames<'a> {
    s: &'a Session,
    plugin: Option<usize>,
    last: std::cell::RefCell<Option<(String, u32)>>,
    /// The aliases of the quests asked about.
    quests: std::cell::RefCell<HashMap<GlobalId, Vec<QuestAlias>>>,
}

impl<'a> SessionNames<'a> {
    pub fn new(s: &'a Session, plugin: Option<usize>) -> SessionNames<'a> {
        SessionNames { s, plugin, last: Default::default(), quests: Default::default() }
    }

    fn global(&self, id: u32) -> GlobalId {
        self.plugin.map_or(GlobalId(id), |p| self.s.set.to_global(p, FormId(id)))
    }
}

impl openck_conditions::Names for SessionNames<'_> {
    fn name(&self, id: u32) -> Option<String> {
        let name = self.s.editor_id(self.global(id));
        let name = match name.is_empty() {
            true => (id == 0x14).then(|| "PlayerRef".to_string()),
            false => Some(name),
        };
        *self.last.borrow_mut() = name.clone().map(|n| (n, id));
        name
    }

    /// Only the name just given: conditions are shown here, not parsed, and the text asks whether the name leads back.
    fn find(&self, name: &str) -> Option<u32> {
        self.last.borrow().as_ref().filter(|(n, _)| n == name).map(|(_, id)| *id)
    }

    fn alias(&self, quest: u32, n: i16) -> Option<String> {
        let quest = self.global(quest);
        let mut quests = self.quests.borrow_mut();
        let all = quests.entry(quest).or_insert_with(|| self.s.quest_aliases(quest));
        all.iter().find(|a| a.id == i32::from(n)).map(|a| a.name.clone()).filter(|n| !n.is_empty())
    }

    fn sig(&self, id: u32) -> Option<Sig> {
        self.s.set.winner(self.global(id)).map(|(_, r)| r.sig())
    }
}

/// The subtype of a topic. SNAM decides: in Skyrim.esm the numbers of DATA after MoralRefusal are six less than now, from
/// before the subtypes of Dragonborn's flying mounts.
pub(crate) fn subtype_of(f: &[Field], data: &[u8]) -> u16 {
    let code = find(f, b"SNAM").and_then(|x| SUBTYPES.iter().position(|t| t.2[..] == x.data[..]));
    code.map_or_else(|| data.get(2..4).map_or(0, |b| u16::from_le_bytes([b[0], b[1]])), |i| i as u16)
}

fn text_of(e: impl std::fmt::Display) -> crate::Error {
    crate::Error::Other(e.to_string())
}

pub(crate) fn link(s: &Session, p: usize, f: &[Field], sig: &[u8; 4]) -> Option<GlobalId> {
    find(f, sig).and_then(|x| u32_at(&x.data, 0)).filter(|&x| x != 0).map(|x| s.set.to_global(p, FormId(x)))
}

impl Session {
    /// Read the quests with their branches and topics. Deleted forms are left out.
    pub fn talk(&mut self) -> Talk {
        let mut out = Talk::default();
        for g in self.forms_of(Sig(*b"DLBR")) {
            let Some((p, r)) = self.set.winner(g).filter(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)) else { continue };
            let f = r.fields().unwrap_or_default();
            let num = |sig| find(&f, sig).and_then(|x| u32_at(&x.data, 0)).unwrap_or(0);
            out.branches.insert(
                g,
                TalkBranch {
                    form: g,
                    edid: self.editor_id(g),
                    quest: link(self, p, &f, b"QNAM"),
                    start: link(self, p, &f, b"SNAM"),
                    flags: num(b"DNAM"),
                    category: num(b"TNAM"),
                    state: self.state_of(g),
                },
            );
        }
        let (_, mut infos) = topic_order(&self.set);
        for g in self.forms_of(Sig(*b"DIAL")) {
            let Some((p, r)) = self.set.winner(g).filter(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)) else { continue };
            let f = r.fields().unwrap_or_default();
            let data = find(&f, b"DATA").map(|x| x.data.to_vec()).unwrap_or_default();
            let (edid, text) = self.names_of(p, r);
            let mut list = infos.remove(&g).unwrap_or_default();
            list.retain(|i| self.set.winner(*i).is_some_and(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)));
            out.topics.insert(
                g,
                TalkTopic {
                    form: g,
                    edid,
                    text,
                    quest: link(self, p, &f, b"QNAM"),
                    branch: link(self, p, &f, b"BNAM"),
                    category: data.get(1).copied().unwrap_or(0).min(7),
                    subtype: subtype_of(&f, &data),
                    priority: find(&f, b"PNAM").and_then(|x| u32_at(&x.data, 0)).map_or(50.0, f32::from_bits),
                    infos: list,
                    state: self.state_of(g),
                },
            );
        }
        let mut count: HashMap<GlobalId, [usize; 8]> = HashMap::new();
        for t in out.topics.values() {
            if let Some(q) = t.quest {
                count.entry(q).or_default()[t.category as usize] += 1;
            }
        }
        for g in self.forms_of(Sig(*b"QUST")) {
            out.quests.push(TalkQuest { form: g, edid: self.editor_id(g), topics: count.remove(&g).unwrap_or_default(), state: self.state_of(g) });
        }
        out.quests.sort_by_cached_key(|q| q.edid.to_lowercase());
        out
    }

    /// The text of lstring or string subrecord `f` of a record of type `sig` of plugin `p`.
    pub(crate) fn field_text(&self, p: usize, sig: Sig, f: &Field) -> String {
        match (self.localized(p), u32_at(&f.data, 0)) {
            (true, Some(0)) => String::new(),
            (true, Some(id)) if f.data.len() == 4 => self.lstring(p, sig, f.sig, id).unwrap_or_else(|| format!("<{id:08X}>")),
            _ => self.encoding.decode(f.data.strip_suffix(b"\0").unwrap_or(&f.data)),
        }
    }

    /// The quest of the topic a response lies in.
    pub fn quest_of_info(&self, info: GlobalId) -> Option<GlobalId> {
        let topic = self.topic_of(info)?;
        let (p, r) = self.set.winner(topic)?;
        link(self, p, &r.fields().ok()?, b"QNAM")
    }

    /// The scene the CK takes for a condition of this form: the scene itself, or the first one of the quest of a line.
    pub fn scene_for(&mut self, sig: Sig, g: GlobalId) -> Option<GlobalId> {
        let quest = match &sig.0 {
            b"SCEN" => return Some(g),
            b"QUST" => g,
            b"INFO" => self.quest_of_info(g)?,
            b"DIAL" => {
                let (p, r) = self.set.winner(g)?;
                link(self, p, &r.fields().ok()?, b"QNAM")?
            }
            _ => return None,
        };
        self.scenes_of(quest).into_iter().map(|x| x.0).min()
    }

    /// The infos of a topic in their order; deleted ones are left out.
    pub fn infos_of(&self, topic: GlobalId) -> Vec<GlobalId> {
        let mut list = topic_order(&self.set).1.remove(&topic).unwrap_or_default();
        list.retain(|i| self.set.winner(*i).is_some_and(|(_, r)| !r.header.flags.has(RecordFlags::DELETED)));
        list
    }

    /// What is said in topics: the texts of the infos of each.
    pub fn lines_of(&self, topics: &[GlobalId]) -> Vec<(GlobalId, Vec<String>)> {
        let mut all = topic_order(&self.set).1;
        topics.iter().map(|t| (*t, all.remove(t).unwrap_or_default().into_iter().map(|i| self.talk_info(i).text).collect())).collect()
    }

    /// A row of the list of infos.
    pub fn talk_info(&self, g: GlobalId) -> TalkInfo {
        let Some((p, r)) = self.set.winner(g) else { return TalkInfo::default() };
        let f = r.fields().unwrap_or_default();
        let mut out = TalkInfo {
            edid: self.editor_id(g),
            flags: find(&f, b"ENAM").filter(|x| x.data.len() >= 2).map_or(0, |x| u16::from_le_bytes([x.data[0], x.data[1]])),
            responses: f.iter().filter(|x| x.sig.0 == *b"TRDT").count(),
            script: find(&f, b"VMAD").is_some(),
            ..TalkInfo::default()
        };
        let texts = |p: usize, f: &[Field]| -> Vec<String> {
            f.iter().filter(|x| x.sig.0 == *b"NAM1").map(|x| self.field_text(p, r.sig(), x)).collect()
        };
        let mut lines = texts(p, &f);
        if let Some((q, d)) = link(self, p, &f, b"DNAM").and_then(|d| self.set.winner(d)) {
            out.shared = true;
            if lines.is_empty() {
                lines = texts(q, &d.fields().unwrap_or_default());
            }
        }
        out.text = lines.join("\n");
        let hours = find(&f, b"ENAM").filter(|x| x.data.len() >= 4).map_or(0, |x| u16::from_le_bytes([x.data[2], x.data[3]]));
        let prompt = find(&f, b"RNAM").is_some_and(|x| !x.data.is_empty() && *x.data != [0]);
        out.letters = letters(out.flags, prompt, hours);
        let conds: Vec<Condition> = openck_conditions::lists(&f).map(|l| l.into_iter().flat_map(|l| l.conditions).collect()).unwrap_or_default();
        let names = SessionNames::new(self, Some(p));
        // The first condition with the function counts, whatever it is compared with.
        let first = |function: u16, on: u32| {
            let c = conds.iter().find(|c| c.function == function && c.run_on == on)?;
            let who = if function == IS_ALIAS {
                let quest = self.quest_of_info(g).and_then(|q| self.open_form(q).ok());
                let name = quest.and_then(|q| self.aliases_of(&q).into_iter().find(|a| a.id == c.params[0] as i32));
                name.map_or_else(|| "INVALID ALIAS".into(), |a| format!("Alias: {}", a.name))
            } else {
                let id = self.set.to_global(p, FormId(c.params[0]));
                Some(self.editor_id(id)).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("({:08X})", id.0))
            };
            let not = matches!(c.comparison(), Comparison::Float(0.0));
            Some(if not { format!("NOT {who}") } else { who })
        };
        let both = |on| [first(IS_ID, on), first(IS_ALIAS, on)].into_iter().flatten().collect::<Vec<_>>().join(" ");
        out.speaker = both(run_on::SUBJECT);
        out.target = both(run_on::TARGET);
        out.voice = first(IS_VOICE, run_on::SUBJECT).unwrap_or_default();
        out.faction = first(IN_FACTION, run_on::SUBJECT).unwrap_or_default();
        out.conditions = conds.iter().map(|c| c.to_text(&names)).collect::<Vec<_>>().join("\n");
        out
    }

    /// Infos of `topics` that `npc` can say, or somebody with voice type `voice`.
    pub fn talk_said_by(&self, talk: &Talk, npc: Option<GlobalId>, voice: Option<GlobalId>) -> BTreeSet<GlobalId> {
        let sp = Speakers::build(&self.set);
        let topics: Vec<&TalkTopic> = talk.topics.values().collect();
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        std::thread::scope(|scope| {
            let hs: Vec<_> = (0..n)
                .map(|k| {
                    let (sp, topics) = (&sp, &topics);
                    scope.spawn(move || {
                        let mut out = Vec::new();
                        for t in topics.iter().skip(k).step_by(n) {
                            for &i in &t.infos {
                                let Some((p, r)) = self.set.winner(i) else { continue };
                                let Ok(f) = r.fields() else { continue };
                                let mut says = npc.is_none();
                                let v = sp.info_with(p, &f, t.quest, t.form, &mut |c| says |= Some(c.npc) == npc);
                                if says && voice.is_none_or(|x| v.voices.contains(&x)) {
                                    out.push(i);
                                }
                            }
                        }
                        out
                    })
                })
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
        })
    }

    /// A new branch of `quest` with its starting topic, as the CK makes them together; returns both.
    pub fn talk_new_branch(&mut self, quest: GlobalId, edid: &str, topic: &str, category: u8) -> Result<(GlobalId, GlobalId)> {
        self.placing(&tr!("New Branch {edid}", "Новая ветка {edid}"), |s| {
            let b = s.talk_form(b"DLBR", edid)?;
            let t = s.talk_topic(quest, Some(b), topic, if category == 1 { 3 } else { 0 }, category)?;
            let mut f = s.open_form(b)?;
            set(&mut f, b"QNAM", Some(&quest.0.to_le_bytes()))?;
            set(&mut f, b"TNAM", Some(&u32::from(category).to_le_bytes()))?;
            set(&mut f, b"SNAM", Some(&t.0.to_le_bytes()))?;
            s.apply_items(&f)?;
            Ok((b, t))
        })
    }

    /// A new topic of `quest` with subtype number `subtype` in `category`. A branch without a starting topic gets it as one,
    /// as in the CK.
    pub fn talk_new_topic(&mut self, quest: GlobalId, branch: Option<GlobalId>, edid: &str, subtype: u16, category: u8) -> Result<GlobalId> {
        self.placing(&tr!("New Topic {edid}", "Новая тема {edid}"), |s| {
            let t = s.talk_topic(quest, branch, edid, subtype, category)?;
            if let Some(b) = branch {
                let mut f = s.open_form(b)?;
                if f.bytes(b"SNAM").is_none_or(|x| x.iter().all(|x| *x == 0)) {
                    set(&mut f, b"SNAM", Some(&t.0.to_le_bytes()))?;
                    s.apply_items(&f)?;
                }
            }
            Ok(t)
        })
    }

    pub(crate) fn talk_form(&mut self, sig: &[u8; 4], edid: &str) -> Result<GlobalId> {
        if !edid.is_empty() {
            openck_edit::forms::check_edid(edid)?;
        }
        let p = self.active;
        let names = Names::build(&self.set, p);
        let id = create(&names, &mut self.set.plugins[p].plugin, &mut self.history, Sig(*sig), edid, Place::Top);
        self.set.reindex(p)?;
        Ok(self.set.to_global(p, id?))
    }

    pub(crate) fn talk_topic(&mut self, quest: GlobalId, branch: Option<GlobalId>, edid: &str, subtype: u16, category: u8) -> Result<GlobalId> {
        let Some(&(_, _, code)) = SUBTYPES.get(subtype as usize) else { return other(tr!("no topic subtype {subtype}",
            "подтипа темы {subtype} нет")) };
        let t = self.talk_form(b"DIAL", edid)?;
        let mut f = self.open_form(t)?;
        set(&mut f, b"QNAM", Some(&quest.0.to_le_bytes()))?;
        if let Some(b) = branch {
            set(&mut f, b"BNAM", Some(&b.0.to_le_bytes()))?;
        }
        let n = subtype.to_le_bytes();
        set(&mut f, b"DATA", Some(&[0, category, n[0], n[1]]))?;
        set(&mut f, b"SNAM", Some(code))?;
        self.apply_items(&f)?;
        Ok(t)
    }

    /// A new info of `topic` right after `after`, or the first one. A topic of a master is copied into the plugin.
    pub fn talk_new_info(&mut self, topic: GlobalId, after: Option<GlobalId>) -> Result<GlobalId> {
        self.placing(pick("New Response", "Новая реплика"), |s| s.info_after(topic, after))
    }

    pub(crate) fn info_after(&mut self, topic: GlobalId, after: Option<GlobalId>) -> Result<GlobalId> {
        self.ensure_override(topic)?;
        if let Some(a) = after {
            let chain = self.set.chain(a);
            self.ensure_masters(chain)?;
        }
        let p = self.active;
        let (Some(local), prev) = (self.set.to_local(p, topic), after.map(|a| self.set.to_local(p, a))) else {
            return other(pick("the topic did not get into the plugin", "тема не попала в плагин"));
        };
        if prev == Some(None) {
            return other(pick("the response is not visible to the active plugin", "реплика не видна активному плагину"));
        }
        let prev = prev.flatten();
        // `create` links the info with its neighbours in the plugin; the ones that lie in masters it does not see.
        let before = self.info_links(local);
        let there = prev.filter(|x| before.iter().any(|(i, _)| i == x));
        // Without an editor ID there is nothing to compare it with, and it takes long to gather them.
        let names = Names::default();
        let id = create(&names, &mut self.set.plugins[p].plugin, &mut self.history, Sig(*b"INFO"), "", Place::Topic(local, there))?;
        let at = there.and_then(|x| before.iter().position(|(i, _)| *i == x)).map_or(before.len(), |i| i + 1);
        let prev = prev.unwrap_or(FormId(0));
        let mut want: Vec<(FormId, FormId)> = vec![(id, prev)];
        for (k, &(i, old)) in before.iter().enumerate() {
            want.push((i, if k >= at && old == prev { id } else { old }));
        }
        let now: HashMap<FormId, FormId> = self.info_links(local).into_iter().collect();
        for (i, link) in want.into_iter().filter(|(i, l)| now.get(i).is_some_and(|x| x != l)) {
            self.history.modify(&mut self.set.plugins[p].plugin, i, |rec| {
                let mut f = rec.fields()?;
                for x in f.iter_mut().filter(|x| x.sig.0 == *b"PNAM") {
                    *x = Field::new(x.sig, link.0.to_le_bytes().to_vec());
                }
                rec.set_fields(f);
                Ok::<(), openck_esp::Error>(())
            })?.map_err(text_of)?;
        }
        self.set.reindex(p)?;
        Ok(self.set.to_global(p, id))
    }

    /// «Copy info»: the same info once more, right after the first; without its editor ID, which is one of a kind.
    pub fn talk_copy_info(&mut self, info: GlobalId) -> Result<GlobalId> {
        let Some(topic) = self.topic_of(info) else { return other(pick("the response is not in a topic",
            "реплика не лежит в теме")) };
        self.placing(pick("Copy Response", "Копия реплики"), |s| {
            let new = s.info_after(topic, Some(info))?;
            let (Some((q, src)), p) = (s.set.winner(info), s.active) else { return other(pick("there is no response",
                "реплики нет")) };
            let lookup = |q: usize, rec: Sig, sub: Sig, id: u32| -> Option<Vec<u8>> { Some(s.strings.get(q)?.as_ref()?.lookup(rec.0, sub.0, id)?.to_vec()) };
            let copy = if q == p { src.clone() } else { openck_world::edit::copy_as_override(&s.set, q, p, src, Some(&lookup))? };
            let from = copy.fields()?;
            let Some(id) = s.set.to_local(p, new) else { return other(pick("the response did not get into the plugin",
                "реплика не попала в плагин")) };
            s.history.modify(&mut s.set.plugins[p].plugin, id, |rec| {
                let link = rec.fields()?.into_iter().find(|x| x.sig.0 == *b"PNAM");
                let mut f: Vec<Field> = from.into_iter().filter(|x| !matches!(&x.sig.0, b"EDID" | b"PNAM")).collect();
                // The CK writes the scripts, the flags, then what the info follows.
                let at = f.iter().rposition(|x| matches!(&x.sig.0, b"VMAD" | b"DATA" | b"ENAM" | b"TPIC")).map_or(0, |i| i + 1);
                f.splice(at..at, link);
                rec.set_fields(f);
                Ok::<(), openck_esp::Error>(())
            })?.map_err(text_of)?;
            s.set.reindex(p)?;
            Ok(new)
        })
    }

    /// «Move to topic»: the info becomes the last one of another topic; what followed it follows the one before it.
    pub fn talk_move_info(&mut self, info: GlobalId, to: GlobalId) -> Result<()> {
        if self.topic_of(info) == Some(to) {
            return Ok(());
        }
        self.talk_put_info(info, to, self.infos_of(to).last().copied())
    }

    /// Put an info right after another one of a topic, its own or not; `None`: to be the first there.
    pub fn talk_put_info(&mut self, info: GlobalId, to: GlobalId, after: Option<GlobalId>) -> Result<()> {
        let Some(from) = self.topic_of(info).filter(|_| self.sig_of(to) == Some(Sig(*b"DIAL"))) else { return other(pick("a response is moved from topic to topic",
            "реплика переносится из темы в тему")) };
        let list = self.infos_of(from);
        let at = list.iter().position(|x| *x == info);
        let before = at.and_then(|i| i.checked_sub(1)).map(|i| list[i]);
        if after == Some(info) || from == to && before == after {
            return Ok(());
        }
        let there: Vec<GlobalId> = self.infos_of(to).into_iter().filter(|x| *x != info).collect();
        let place = match after {
            None => 0,
            Some(a) => match there.iter().position(|x| *x == a) {
                Some(i) => i + 1,
                None => return other(pick("the response to move after is not in the topic",
                    "реплики, после которой переносить, в теме нет")),
            },
        };
        self.placing(pick("Move Response", "Перенос реплики"), |s| {
            if let Some(next) = at.and_then(|i| list.get(i + 1)) {
                s.info_follows(*next, before)?;
            }
            s.ensure_override(to)?;
            s.info_follows(info, after)?;
            if let Some(next) = there.get(place) {
                s.info_follows(*next, Some(info))?;
            }
            let p = s.active;
            let (Some(i), Some(t)) = (s.set.to_local(p, info), s.set.to_local(p, to)) else { return other(pick("the topic did not get into the plugin",
                "тема не попала в плагин")) };
            let rec = s.history.remove(&mut s.set.plugins[p].plugin, i)?;
            let after = after.and_then(|x| s.set.to_local(p, x)).filter(|x| s.set.plugins[p].plugin.find_record(*x).is_some());
            s.history.insert_info(&mut s.set.plugins[p].plugin, t, rec, after)?;
            s.set.reindex(p)?;
            Ok(())
        })
    }

    /// Make an info follow another one of its topic, or be the first.
    fn info_follows(&mut self, info: GlobalId, prev: Option<GlobalId>) -> Result<()> {
        if let Some(g) = prev {
            let chain = self.set.chain(g);
            self.ensure_masters(chain)?;
        }
        self.ensure_override(info)?;
        let mut f = self.open_form(info)?;
        set(&mut f, b"PNAM", Some(&prev.map_or(0, |g| g.0).to_le_bytes()))?;
        self.apply_items(&f)?;
        Ok(())
    }

    /// The topic an info lies in.
    pub(crate) fn topic_of(&self, info: GlobalId) -> Option<GlobalId> {
        openck_edit::forms::parent(&self.set, self.set.winner(info)?.0, info).map(|x| x.1)
    }

    /// Infos of a topic in the active plugin with their PNAM, in file order; ones without PNAM are not told.
    fn info_links(&self, topic: FormId) -> Vec<(FormId, FormId)> {
        let mut out = Vec::new();
        self.set.plugins[self.active].plugin.visit(|groups, r| {
            if groups.last().is_some_and(|g| g.group_type == GroupType::TopicChildren && g.label_form_id() == topic) && r.sig().0 == *b"INFO" {
                let prev = r.fields().ok().and_then(|f| find(&f, b"PNAM").and_then(|x| u32_at(&x.data, 0)));
                out.extend(prev.map(|x| (r.form_id(), FormId(x))));
            }
        });
        out
    }
}
