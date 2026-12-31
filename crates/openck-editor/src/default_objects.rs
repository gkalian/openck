//! The default objects of the game (dialog 3337 of the CK, docs/ck/form-windows.md#объекты-по-умолчанию): the CK's list of
//! them, a row for each, and the form of the chosen one.

use eframe::egui::Ui;
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::{FormView, choose};
use crate::i18n::tl;
use crate::list_box::{self, Can, Col};

const FILTER: &str = "default filter";
const USE: &str = "default object";

/// The filter; the last one shows all.
const GROUPS: [&str; 8] = ["Miscellaneous", "FaceGen", "Movement", "Actions", "Items", "Sounds", "Keywords", "ALL"];

const COLS: [Col; 2] = [Col { title: "Use", share: 0.5, center: false }, Col { title: "Object ID", share: 0.5, center: true }];

fn read(form: &Form) -> Vec<([u8; 4], u32)> {
    let b = form.bytes(b"DNAM").unwrap_or_default();
    b.as_chunks::<8>().0.iter().map(|c| (c[..4].try_into().unwrap(), u32::from_le_bytes(c[4..].try_into().unwrap()))).collect()
}

/// Those of all the files with what is changed here over them.
fn merged(s: &Session, form: &Form, view: &mut FormView) -> Vec<([u8; 4], u32)> {
    let mut all = view.defaults.get_or_insert_with(|| s.default_objects(form.form)).clone();
    for (u, id) in read(form).into_iter().filter(|x| x.0 != [0; 4]) {
        match all.iter_mut().find(|x| x.0 == u) {
            Some(x) => x.1 = id,
            None => all.push((u, id)),
        }
    }
    all
}

/// The objects of the group in the order of the list, and those of the file the CK does not know.
fn shown(set: &[([u8; 4], u32)], group: usize) -> Vec<(&'static str, [u8; 4], Option<Sig>)> {
    let all = OBJECTS.iter().filter(|o| group == 7 || o.3 == group as u8).map(|o| (o.0, *o.1, Some(Sig(*o.2))));
    let odd = set.iter().copied().filter(|(u, _)| group == 7 && *u != [0; 4] && !OBJECTS.iter().any(|o| o.1 == u));
    let mut v: Vec<_> = all.chain(odd.map(|(u, _)| ("", u, None))).collect();
    v.sort_by_cached_key(|o| (o.0.is_empty(), o.0.to_lowercase()));
    v
}

fn group(view: &FormView) -> usize {
    view.rows.get(FILTER).copied().unwrap_or(7)
}

pub fn filter(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    let w = ui.available_width();
    let cur = group(view);
    if let Some(k) = crate::batch::combo_at(ui, "filter", tl(GROUPS[cur]), GROUPS.len(), |i| tl(GROUPS[i]).to_string(), w).0.flatten() {
        view.rows.insert(FILTER, k);
        view.rows.remove(USE);
    }
}

fn row(view: &FormView, n: usize) -> usize {
    // The CK opens with the first one chosen.
    if view.rows.contains_key(USE) { view.row_in(USE, n) } else { 0 }
}

pub fn list(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let set = merged(s, form, view);
    let rows = shown(&set, group(view));
    let object = |u: [u8; 4]| set.iter().find(|x| x.0 == u && x.1 != 0).map(|x| GlobalId(x.1));
    let size = ui.available_size();
    let can = Can { open: true, delete: form.editable, ..Can::default() };
    let out = list_box::show(ui, ui.id().with(USE), size, &COLS, rows.len(), row(view, rows.len()), can, &mut |i, c| {
        let (name, u, _) = rows[i];
        match c {
            0 if name.is_empty() => String::from_utf8_lossy(&u).into_owned(),
            0 => name.to_string(),
            _ => object(u).map_or_else(|| "-NONE-".to_string(), |g| Some(s.editor_id(g)).filter(|t| !t.is_empty()).unwrap_or_else(|| g.to_string())),
        }
        .into()
    });
    view.rows.insert(USE, out.row);
    if let Some(g) = out.open.and_then(|i| object(rows[i].1)) {
        view.open = Some(g);
    }
    if let Some(i) = out.delete {
        drop_own(s, form, view, rows[i].1);
    }
}

/// Take an object out of the plugin: that of its masters is in force again.
fn drop_own(s: &Session, form: &mut Form, view: &mut FormView, object: [u8; 4]) {
    let mut set = read(form);
    let was = set.len();
    set.retain(|x| x.0 != object);
    if set.len() == was {
        return view.fail(tl("The plugin says nothing of this object").into());
    }
    write(s, form, view, &set);
}

/// As the CK, keep only what differs from the masters.
fn write(s: &Session, form: &mut Form, view: &mut FormView, set: &[([u8; 4], u32)]) {
    let masters = view.defaults.get_or_insert_with(|| s.default_objects(form.form));
    let own = |x: &&([u8; 4], u32)| masters.iter().find(|m| m.0 == x.0).map_or(0, |m| m.1) != x.1;
    let b: Vec<u8> = set.iter().filter(own).flat_map(|x| [x.0, x.1.to_le_bytes()].concat()).collect();
    view.note(form.set_bytes(b"DNAM", Some(&b)));
}

fn put(s: &Session, form: &mut Form, view: &mut FormView, object: [u8; 4], g: Option<GlobalId>) {
    let mut set = read(form);
    let id = g.map_or(0, |g| g.0);
    match set.iter_mut().find(|x| x.0 == object) {
        Some(x) => x.1 = id,
        None => set.push((object, id)),
    }
    write(s, form, view, &set);
}

pub fn object(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let set = merged(s, form, view);
    let rows = shown(&set, group(view));
    let Some(&(_, u, kind)) = rows.get(row(view, rows.len())) else { return ui.disable() };
    let cur = set.iter().find(|x| x.0 == u && x.1 != 0).map(|x| GlobalId(x.1));
    let Some(kind) = kind.or(cur.and_then(|g| s.sig_of(g))) else { return ui.disable() };
    // The lists are kept by a name: here it is the type.
    let id = OBJECT_TYPES.iter().find(|t| t.as_bytes() == kind.0).copied().unwrap_or("default form");
    if let Some(g) = choose(ui, s, view, id, &[kind], cur).filter(|g| *g != cur) {
        put(s, form, view, u, g);
    }
}

const OBJECT_TYPES: [&str; 37] = ["AACT", "ALCH", "ARMO", "ARTO", "CELL", "CSTY", "ENCH", "EQUP", "FACT", "FLST", "FSTS", "GLOB", "IMAD", "IMGS", "KYWD", "LCRT", "LCTN", "MATO", "MATT", "MESG", "MISC", "MOVT", "MUSC", "NPC_", "PACK", "QUST", "RACE", "REVB", "SNCT", "SNDR", "SOPM", "SPEL", "STAT", "TXST", "VTYP", "WRLD", "WTHR"];

/// The name in the CK, the code in the file, the type of the form, the group of the filter.
#[rustfmt::skip]
static OBJECTS: [(&str, &[u8; 4], &[u8; 4], u8); 372] = [
    ("Werewolf Spell", b"WWSP", b"SPEL", 4),
    ("Sitting Angle Limit", b"SALT", b"GLOB", 0),
    ("Allow Player Shout", b"APSH", b"GLOB", 0),
    ("Gold", b"GOLD", b"MISC", 4),
    ("Lockpick", b"LKPK", b"MISC", 4),
    ("SkeletonKey", b"SKLK", b"MISC", 4),
    ("Player Faction", b"PFAC", b"FACT", 0),
    ("Guard Faction", b"GFAC", b"FACT", 0),
    ("Default Music", b"DFMS", b"MUSC", 5),
    ("Battle Music", b"BTMS", b"MUSC", 5),
    ("Death Music", b"DTMS", b"MUSC", 5),
    ("Success Music", b"SCMS", b"MUSC", 5),
    ("Level Up Music", b"LUMS", b"MUSC", 5),
    ("Dungeon Cleared Music", b"DCMS", b"MUSC", 5),
    ("Player Voice (Male)", b"PVMA", b"VTYP", 5),
    ("Player Voice (Male Child)", b"PVMC", b"VTYP", 5),
    ("Player Voice (Female)", b"PVFA", b"VTYP", 5),
    ("Player Voice (Female Child)", b"PVFC", b"VTYP", 5),
    ("Eat Package Default Food", b"EPDF", b"FLST", 0),
    ("LeftHand Equip", b"LHEQ", b"EQUP", 0),
    ("RightHand Equip", b"RHEQ", b"EQUP", 0),
    ("EitherHand Equip", b"EHEQ", b"EQUP", 0),
    ("Voice Equip", b"VOEQ", b"EQUP", 0),
    ("Potion Equip", b"POEQ", b"EQUP", 0),
    ("Every Actor Ability", b"EACA", b"SPEL", 0),
    ("Commanded Actor Ability", b"CACA", b"SPEL", 0),
    ("Drug Wears Off Image Space", b"DEIS", b"IMAD", 0),
    ("Footstep Set", b"DFTS", b"FSTS", 5),
    ("Landscape Material", b"DLMT", b"MATT", 0),
    ("Dragon Land Zone Marker", b"DLZM", b"STAT", 0),
    ("Dragon Crash Zone Marker", b"DCZM", b"STAT", 0),
    ("Combat Style", b"CSTY", b"CSTY", 0),
    ("Default Pack List", b"PLST", b"FLST", 0),
    ("Wait-For-Dialogue Package", b"PWFD", b"PACK", 0),
    ("LocRefType Boss", b"LRTB", b"LCRT", 0),
    ("Virtual Location", b"VLOC", b"LCTN", 0),
    ("PersistAll Location", b"PLOC", b"LCTN", 0),
    ("Inventory Player", b"INVP", b"NPC_", 0),
    ("Pathing Test NPC", b"PTNP", b"NPC_", 0),
    ("Favor Cost Small", b"FPCS", b"GLOB", 0),
    ("Favor Cost Medium", b"FPCM", b"GLOB", 0),
    ("Favor Cost Large", b"FPCL", b"GLOB", 0),
    ("Favor Gifts Per Day", b"FGPD", b"GLOB", 0),
    ("Action Swim State Change", b"AASW", b"AACT", 3),
    ("Action Look", b"AALK", b"AACT", 3),
    ("Action LeftAttack", b"AALA", b"AACT", 3),
    ("Action LeftReady", b"AALD", b"AACT", 3),
    ("Action LeftRelease", b"AALR", b"AACT", 3),
    ("Action LeftInterrupt", b"AALI", b"AACT", 3),
    ("Action RightAttack", b"AARA", b"AACT", 3),
    ("Action RightReady", b"AARD", b"AACT", 3),
    ("Action RightRelease", b"AARR", b"AACT", 3),
    ("Action RightInterrupt", b"AARI", b"AACT", 3),
    ("Action DualAttack", b"AADA", b"AACT", 3),
    ("Action DualRelease", b"AADL", b"AACT", 3),
    ("Action Activate", b"AAAC", b"AACT", 3),
    ("Action Jump", b"AAJP", b"AACT", 3),
    ("Action Fall", b"AAFA", b"AACT", 3),
    ("Action Land", b"AALN", b"AACT", 3),
    ("Action Sneak", b"AASN", b"AACT", 3),
    ("Action Voice", b"AAVC", b"AACT", 3),
    ("Action VoiceReady", b"AAVD", b"AACT", 3),
    ("Action VoiceRelease", b"AAVR", b"AACT", 3),
    ("Action VoiceInterrupt", b"AAVI", b"AACT", 3),
    ("Action Idle", b"AAID", b"AACT", 3),
    ("Action Sprint Start", b"AAST", b"AACT", 3),
    ("Action Sprint Stop", b"AASP", b"AACT", 3),
    ("Action Draw", b"AADR", b"AACT", 3),
    ("Action Sheath", b"AASH", b"AACT", 3),
    ("Action Left Power Attack", b"ALPA", b"AACT", 3),
    ("Action Right Power Attack", b"AAPA", b"AACT", 3),
    ("Action Dual Power Attack", b"ADPA", b"AACT", 3),
    ("Action Stagger Start", b"AAS1", b"AACT", 3),
    ("Action Block Hit", b"AABH", b"AACT", 3),
    ("Action Block Anticipate", b"AABA", b"AACT", 3),
    ("Action Recoil", b"AARC", b"AACT", 3),
    ("Action Large Recoil", b"AAR2", b"AACT", 3),
    ("Action Bleedout Start", b"AAB1", b"AACT", 3),
    ("Action Bleedout Stop", b"AAB2", b"AACT", 3),
    ("Action Idle Stop", b"AAIS", b"AACT", 3),
    ("Action Ward Hit", b"AAWH", b"AACT", 3),
    ("Action Force Equip", b"AAFQ", b"AACT", 3),
    ("Action Shield Change", b"AASC", b"AACT", 3),
    ("Action Path Start", b"AAPS", b"AACT", 3),
    ("Action Path End", b"AAPE", b"AACT", 3),
    ("Action Large Movement Delta", b"AALM", b"AACT", 3),
    ("Action Fly Start", b"AAF1", b"AACT", 3),
    ("Action Fly Stop", b"AAF2", b"AACT", 3),
    ("Action Hover Start", b"AAH1", b"AACT", 3),
    ("Action Hover Stop", b"AAH2", b"AACT", 3),
    ("Action Bumped Into", b"AABI", b"AACT", 3),
    ("Action Summoned Start", b"AASS", b"AACT", 3),
    ("Action Talking Idle", b"ATKI", b"AACT", 3),
    ("Action Listen Idle", b"ALTI", b"AACT", 3),
    ("Action Death", b"AADE", b"AACT", 3),
    ("Action Death Wait", b"AADW", b"AACT", 3),
    ("Action Idle Warn", b"AIDW", b"AACT", 3),
    ("Action Move Start", b"AMST", b"AACT", 3),
    ("Action Move Stop", b"AMSP", b"AACT", 3),
    ("Action Turn Right", b"ATRI", b"AACT", 3),
    ("Action Turn Left", b"ATLE", b"AACT", 3),
    ("Action Turn Stop", b"ATSP", b"AACT", 3),
    ("Action Move Forward", b"AMFD", b"AACT", 3),
    ("Action Move Backward", b"AMBK", b"AACT", 3),
    ("Action Move Left", b"AMLT", b"AACT", 3),
    ("Action Move Right", b"AMRT", b"AACT", 3),
    ("Action Reset Animation Graph", b"ARAG", b"AACT", 3),
    ("Action Knockdown", b"AKDN", b"AACT", 3),
    ("Action Get Up", b"AAGU", b"AACT", 3),
    ("Action Idle Stop Instant", b"ASID", b"AACT", 3),
    ("Action Ragdoll Instant", b"ARGI", b"AACT", 3),
    ("Action Waterwalk Start", b"AWWS", b"AACT", 3),
    ("Action Reload", b"AREL", b"AACT", 3),
    ("Pickup Sound Generic", b"PUSG", b"SNDR", 5),
    ("Putdown Sound Generic", b"PDSG", b"SNDR", 5),
    ("Pickup Sound Weapon", b"PUSW", b"SNDR", 5),
    ("Putdown Sound Weapon", b"PDSW", b"SNDR", 5),
    ("Pickup Sound Armor", b"PUSA", b"SNDR", 5),
    ("Putdown Sound Armor", b"PDSA", b"SNDR", 5),
    ("Pickup Sound Book", b"PUSB", b"SNDR", 5),
    ("Putdown Sound Book", b"PDSB", b"SNDR", 5),
    ("Pickup Sound Ingredient", b"PUSI", b"SNDR", 5),
    ("Putdown Sound Ingredient", b"PDSI", b"SNDR", 5),
    ("Harvest Sound", b"HVSS", b"SNDR", 5),
    ("Harvest Failed Sound", b"HVFS", b"SNDR", 5),
    ("Ward Break Sound", b"WBSN", b"SNDR", 5),
    ("Ward Absorb Sound", b"WASN", b"SNDR", 5),
    ("Ward Deflect Sound", b"WDSN", b"SNDR", 5),
    ("Magic Fail Sound", b"MFSN", b"SNDR", 5),
    ("Shout Fail Sound", b"SFSN", b"SNDR", 5),
    ("Heartbeat Sound Fast", b"HFSD", b"SNDR", 5),
    ("Heartbeat Sound Slow", b"HSSD", b"SNDR", 5),
    ("Imagespace: Low Health", b"IMLH", b"IMAD", 0),
    ("Soul Captured Sound", b"SCSD", b"SNDR", 5),
    ("No-Activation Sound", b"NASD", b"SNDR", 5),
    ("Map Menu Looping Sound", b"MMSD", b"SNDR", 5),
    ("Dialogue Voice Category", b"DDSC", b"SNCT", 5),
    ("Non-Dialogue Voice Category", b"NDSC", b"SNCT", 5),
    ("SFX To Fade In Dialogue Category", b"SFDC", b"SNCT", 5),
    ("Pause During Menu Category (Fade)", b"PDMC", b"SNCT", 5),
    ("Pause During Menu Category (Immediate)", b"PIMC", b"SNCT", 5),
    ("Pause During Loading Menu Category", b"PDLC", b"SNCT", 5),
    ("Music Sound Category", b"MDSC", b"SNCT", 5),
    ("Stats Mute Category", b"SMSC", b"SNCT", 5),
    ("Stats Music", b"SSSC", b"MUSC", 5),
    ("Master Sound Category", b"MTSC", b"SNCT", 5),
    ("Time Sensitive Sound Category", b"TSSC", b"SNCT", 5),
    ("Dialogue Output Model (3D)", b"DOP2", b"SOPM", 5),
    ("Dialogue Output Model (2D)", b"DOP3", b"SOPM", 5),
    ("Player's Output Model (1st Person)", b"POPM", b"SOPM", 5),
    ("Player's Output Model (3rd Person)", b"P3OM", b"SOPM", 5),
    ("Interface Output Model", b"IOPM", b"SOPM", 5),
    ("Reverb Type", b"RVBT", b"REVB", 5),
    ("Underwater Loop Sound", b"UWLS", b"SNDR", 5),
    ("Underwater Reverb Type", b"URVT", b"REVB", 5),
    ("Keyword - Horse", b"HRSK", b"KYWD", 6),
    ("Keyword - Undead", b"UNDK", b"KYWD", 6),
    ("Keyword - NPC", b"NPCK", b"KYWD", 6),
    ("Keyword - BeastRace", b"KWBR", b"KYWD", 6),
    ("Keyword - DummyObject", b"KWDM", b"KYWD", 6),
    ("Keyword - UseGeometryEmitter", b"KWGE", b"KYWD", 6),
    ("Keyword - MustStop", b"KWMS", b"KYWD", 6),
    ("Keyword - UpdateDuringArchery", b"KWUA", b"KYWD", 6),
    ("Keyword - Skip Outfit Items", b"KWOT", b"KYWD", 6),
    ("Male Face Texture Set: Head", b"FTHD", b"TXST", 1),
    ("Male Face Texture Set: Mouth", b"FTMO", b"TXST", 1),
    ("Male Face Texture Set: Eyes", b"FTEL", b"TXST", 1),
    ("Female Face Texture Set: Head", b"FTHF", b"TXST", 1),
    ("Female Face Texture Set: Mouth", b"FTMF", b"TXST", 1),
    ("Female Face Texture Set: Eyes", b"FTRF", b"TXST", 1),
    ("ImageSpaceModifier for inventory menu.", b"IMID", b"IMAD", 0),
    ("Package template", b"PTEM", b"PACK", 0),
    ("Main Menu Cell", b"MMCL", b"CELL", 0),
    ("Default MovementType: Walk", b"DMWL", b"MOVT", 2),
    ("Default MovementType: Run", b"DMRN", b"MOVT", 2),
    ("Default MovementType: Swim", b"DMSW", b"MOVT", 2),
    ("Default MovementType: Fly", b"DMFL", b"MOVT", 2),
    ("Default MovementType: Sneak", b"DMSN", b"MOVT", 2),
    ("Default MovementType: Sprint", b"DMSP", b"MOVT", 2),
    ("Keyword - Special Furniture", b"SPFK", b"KYWD", 6),
    ("Keyword - Furniture Forces 1st Person", b"FFFP", b"KYWD", 6),
    ("Keyword - Furniture Forces 3rd Person", b"FFTP", b"KYWD", 6),
    ("Keyword - Activator Furniture No Player", b"AFNP", b"KYWD", 6),
    ("Telekinesis Grab Sound", b"TKGS", b"SNDR", 5),
    ("Telekinesis Throw Sound", b"TKTS", b"SNDR", 5),
    ("World Map Weather", b"WMWE", b"WTHR", 0),
    ("Help Manual PC", b"HMPC", b"FLST", 0),
    ("Help Manual XBox", b"HMXB", b"FLST", 0),
    ("Help Manual NX", b"HMNX", b"FLST", 0),
    ("Keyword - Type Ammo", b"TKAM", b"KYWD", 6),
    ("Keyword - Type Armor", b"TKAR", b"KYWD", 6),
    ("Keyword - Type Book", b"TKBK", b"KYWD", 6),
    ("Keyword - Type Ingredient", b"TKIG", b"KYWD", 6),
    ("Keyword - Type Key", b"TKKY", b"KYWD", 6),
    ("Keyword - Type Misc", b"TKMS", b"KYWD", 6),
    ("Keyword - Type SoulGem", b"TKSG", b"KYWD", 6),
    ("Keyword - Type Weapon", b"TKWP", b"KYWD", 6),
    ("Keyword - Type Potion", b"TKPT", b"KYWD", 6),
    ("Base Weapon Enchantment", b"BENW", b"ENCH", 0),
    ("Base Armor Enchantment", b"BENA", b"ENCH", 0),
    ("Base Potion", b"BAPO", b"ALCH", 0),
    ("Base Poison", b"BAPS", b"ALCH", 0),
    ("Keyword - Dragon", b"DRAK", b"KYWD", 6),
    ("Keyword - Movable", b"MVBL", b"KYWD", 6),
    ("Art Object - Absorb Effect", b"ABSE", b"ARTO", 0),
    ("Weapon Material List", b"WEML", b"FLST", 6),
    ("Armor Material List", b"ARTL", b"FLST", 6),
    ("Keyword - Disallow Enchanting", b"DIEN", b"KYWD", 6),
    ("Favor travel marker location", b"FTML", b"STAT", 0),
    ("Keyword - Hold Location", b"LKHO", b"KYWD", 6),
    ("Keyword - Civil War Owner", b"CWOK", b"KYWD", 6),
    ("Keyword - Civil War Neutral", b"CWNE", b"KYWD", 6),
    ("LocRefType - Civil War Soldier", b"LRSO", b"LCRT", 0),
    ("Keyword - ClearableLocation", b"KWDO", b"KYWD", 6),
    ("LocRefType - Resource Destructible", b"LRRD", b"LCRT", 0),
    ("FormList - Hair Color List", b"HCLL", b"FLST", 0),
    ("Complex Scene Object", b"CMPX", b"STAT", 0),
    ("Keyword - Reusable SoulGem", b"RUSG", b"KYWD", 6),
    ("Keyword - Animal", b"ANML", b"KYWD", 6),
    ("Keyword - Daedra", b"DAED", b"KYWD", 6),
    ("Keyword - Robot", b"BEEP", b"KYWD", 6),
    ("Keyword - Nirnroot", b"NRNT", b"KYWD", 6),
    ("Fighters' Guild Faction", b"FTGF", b"FACT", 0),
    ("Mages' Guild Faction", b"MGGF", b"FACT", 0),
    ("Thieves' Guild Faction", b"TVGF", b"FACT", 0),
    ("Dark Brotherhood Faction", b"DBHF", b"FACT", 0),
    ("Jarl Faction", b"JRLF", b"FACT", 0),
    ("Bunny Faction", b"AWWW", b"FACT", 0),
    ("Player Is Vampire Variable", b"PIVV", b"GLOB", 0),
    ("Player Is Werewolf Variable", b"PIWV", b"GLOB", 0),
    ("Road Marker", b"NMRD", b"STAT", 0),
    ("Keyword: Scale Actor To 1.0", b"SAT1", b"KYWD", 6),
    ("Keyword: Vampire", b"VAMP", b"KYWD", 6),
    ("Keyword: Forge", b"FORG", b"KYWD", 6),
    ("Keyword: Cooking Pot", b"COOK", b"KYWD", 6),
    ("Keyword: Smelter", b"SMLT", b"KYWD", 6),
    ("Keyword: Tanning Rack", b"TANN", b"KYWD", 6),
    ("Help - Basic Lockpicking (PC)", b"HBLK", b"MESG", 0),
    ("Help - Basic Lockpicking (Console)", b"HBLX", b"MESG", 0),
    ("Help - Basic Forging", b"HBFG", b"MESG", 0),
    ("Help - Basic Cooking", b"HBCO", b"MESG", 0),
    ("Help - Basic Smelting", b"HBML", b"MESG", 0),
    ("Help - Basic Tanning", b"HBTA", b"MESG", 0),
    ("Help - Basic Object Creation", b"HBOC", b"MESG", 0),
    ("Help - Basic Enchanting", b"HBEC", b"MESG", 0),
    ("Help - Basic Smithing Weapon", b"HBSM", b"MESG", 0),
    ("Help - Basic Smithing Armor", b"HBSA", b"MESG", 0),
    ("Help - Basic Alchemy", b"HBAL", b"MESG", 0),
    ("Help - Barter", b"HBBR", b"MESG", 0),
    ("Help - Leveling up", b"HBLU", b"MESG", 0),
    ("Help - Skills Menu", b"HBSK", b"MESG", 0),
    ("Help - Map Menu", b"HBMM", b"MESG", 0),
    ("Help - Journal", b"HBJL", b"MESG", 0),
    ("Help - Low Health", b"HBLH", b"MESG", 0),
    ("Help - Low Magicka", b"HBLM", b"MESG", 0),
    ("Help - Low Stamina", b"HBLS", b"MESG", 0),
    ("Help - Jail", b"HBHJ", b"MESG", 0),
    ("Help - Teamate Favor", b"HBFT", b"MESG", 0),
    ("Help - Weapon Charge", b"HBWC", b"MESG", 0),
    ("Help - Favorites", b"HBFS", b"MESG", 0),
    ("Kinect Help FormList", b"KHFL", b"FLST", 0),
    ("Help - Flying Mount", b"HBFM", b"MESG", 0),
    ("Help - Target Lock", b"HBTL", b"MESG", 0),
    ("Help - Attack Target", b"HBAT", b"MESG", 0),
    ("Help - Motion - Attack/Block", b"HMAB", b"MESG", 0),
    ("Help - Motion - Bow Aiming", b"HMBA", b"MESG", 0),
    ("Help - Motion - Magic Aiming", b"HMMA", b"MESG", 0),
    ("Help - Motion - Lockpicking", b"HMLP", b"MESG", 0),
    ("Help - Amiibo", b"HAMI", b"MESG", 0),
    ("Imagespace: Load screen", b"LSIS", b"IMGS", 0),
    ("Keyword - Weapon Material Daedric", b"WMDA", b"KYWD", 6),
    ("Keyword - Weapon Material Draugr", b"WMDR", b"KYWD", 6),
    ("Keyword - Weapon Material DraugrHoned", b"WMDH", b"KYWD", 6),
    ("Keyword - Weapon Material Dwarven", b"WMDW", b"KYWD", 6),
    ("Keyword - Weapon Material Ebony", b"WMEB", b"KYWD", 6),
    ("Keyword - Weapon Material Elven", b"WMEL", b"KYWD", 6),
    ("Keyword - Weapon Material Falmer", b"WMFA", b"KYWD", 6),
    ("Keyword - Weapon Material FalmerHoned", b"WMFH", b"KYWD", 6),
    ("Keyword - Weapon Material Glass", b"WMGL", b"KYWD", 6),
    ("Keyword - Weapon Material Imperial", b"WMIM", b"KYWD", 6),
    ("Keyword - Weapon Material Iron", b"WMIR", b"KYWD", 6),
    ("Keyword - Weapon Material Orcish", b"WMOR", b"KYWD", 6),
    ("Keyword - Weapon Material Steel", b"WMST", b"KYWD", 6),
    ("Keyword - Weapon Material Wood", b"WMWO", b"KYWD", 6),
    ("Keyword - WeaponTypeBoundArrow", b"WTBA", b"KYWD", 6),
    ("Keyword - Armor Material Daedric", b"AODA", b"KYWD", 6),
    ("Keyword - Armor Material Dragonplate", b"AODP", b"KYWD", 6),
    ("Keyword - Armor Material Dragonscale", b"AODS", b"KYWD", 6),
    ("Keyword - Armor Material Dragonbone", b"AODB", b"KYWD", 6),
    ("Keyword - Armor Material Dwarven", b"AODW", b"KYWD", 6),
    ("Keyword - Armor Material Ebony", b"AOEB", b"KYWD", 6),
    ("Keyword - Armor Material Elven", b"AOEL", b"KYWD", 6),
    ("Keyword - Armor Material ElvenSplinted", b"AOES", b"KYWD", 6),
    ("Keyword - Armor Material FullLeather", b"AOFL", b"KYWD", 6),
    ("Keyword - Armor Material Glass", b"AOGL", b"KYWD", 6),
    ("Keyword - Armor Material Hide", b"AOHI", b"KYWD", 6),
    ("Keyword - Armor Material Imperial", b"AOIM", b"KYWD", 6),
    ("Keyword - Armor Material ImperialHeavy", b"AOIH", b"KYWD", 6),
    ("Keyword - Armor Material ImperialReinforced", b"AOIR", b"KYWD", 6),
    ("Keyword - Armor Material Iron", b"AOFE", b"KYWD", 6),
    ("Keyword - Armor Material IronBanded", b"AOIB", b"KYWD", 6),
    ("Keyword - Armor Material Orcish", b"AOOR", b"KYWD", 6),
    ("Keyword - Armor Material Scaled", b"AOSC", b"KYWD", 6),
    ("Keyword - Armor Material Steel", b"AOST", b"KYWD", 6),
    ("Keyword - Armor Material SteelPlate", b"AOSP", b"KYWD", 6),
    ("Keyword - Armor Material Stormcloak", b"AOSK", b"KYWD", 6),
    ("Keyword - Armor Material Studded", b"AOSD", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 01", b"GCK1", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 02", b"GCK2", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 03", b"GCK3", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 04", b"GCK4", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 05", b"GCK5", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 06", b"GCK6", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 07", b"GCK7", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 08", b"GCK8", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 09", b"GCK9", b"KYWD", 6),
    ("Keyword - Generic Craftable Keyword 10", b"GCKX", b"KYWD", 6),
    ("Keyword - Jewelry", b"JWLR", b"KYWD", 6),
    ("Keyword - Cuirass", b"KWCU", b"KYWD", 6),
    ("Local Map Hide Plane", b"LMHP", b"STAT", 0),
    ("Snow LOD Material", b"SLDM", b"MATO", 0),
    ("Snow LOD Material (HD)", b"SLHD", b"MATO", 0),
    ("Ash LOD Material", b"ALDM", b"MATO", 0),
    ("Ash LOD Material (HD)", b"ALHD", b"MATO", 0),
    ("DialogueFollower Quest", b"DGFL", b"QUST", 0),
    ("PotentialFollower Faction", b"PTFR", b"FACT", 0),
    ("Werewolf Available Perks", b"AVWP", b"GLOB", 0),
    ("Vampire Available Perks", b"AVVP", b"GLOB", 0),
    ("Survival Mode Toggle", b"SRVT", b"GLOB", 0),
    ("Survival Mode Enabled", b"SRVE", b"GLOB", 0),
    ("Survival Mode -- Show Option", b"SRVS", b"GLOB", 0),
    ("Survival -- Temperature", b"SRTP", b"GLOB", 0),
    ("Survival -- Cold Penalty", b"SRCP", b"GLOB", 0),
    ("Survival -- Hunger Penalty", b"SRHP", b"GLOB", 0),
    ("Survival -- Sleep Penalty", b"SRSP", b"GLOB", 0),
    ("Survival -- Keyword Cold", b"SKCD", b"KYWD", 0),
    ("Survival -- Keyword Warm", b"SKWM", b"KYWD", 0),
    ("Survival -- Keyword Armor Hands", b"SKAH", b"KYWD", 0),
    ("Survival -- Keyword Clothing Hands", b"SKCH", b"KYWD", 0),
    ("Survival -- Keyword Armor Feet", b"SKAF", b"KYWD", 0),
    ("Survival -- Keyword Clothing Feet", b"SKCF", b"KYWD", 0),
    ("Survival -- Keyword Armor Body", b"SKAB", b"KYWD", 0),
    ("Survival -- Keyword Clothing Body", b"SKCB", b"KYWD", 0),
    ("Survival -- Keyword Armor Head", b"SKAO", b"KYWD", 0),
    ("Survival -- Keyword Clothing Head", b"SKCO", b"KYWD", 0),
    ("Werewolf Race", b"RIWR", b"RACE", 0),
    ("Vampire Race", b"RIVR", b"RACE", 0),
    ("Vampire Spells", b"RIVS", b"FLST", 0),
    ("Dragon Mount No Land List", b"DMXL", b"FLST", 0),
    ("Player Can Mount Dragon Here List", b"PCMD", b"FLST", 0),
    ("Flying Mount - Allowed Spells", b"FMYS", b"FLST", 0),
    ("Flying Mount - Disallowed Spells", b"FMNS", b"FLST", 0),
    ("Keyword - Mount", b"MNT2", b"KYWD", 6),
    ("Verlet Cape", b"AIVC", b"ARMO", 0),
    ("Furniture Test NPC", b"FTNP", b"NPC_", 0),
    ("Keyword - Conditional Explosion", b"COEX", b"KYWD", 6),
    ("Vampire Feed No Crime Faction", b"VFNC", b"FACT", 0),
    ("Skyrim - Worldspace", b"KWSP", b"WRLD", 0),
    ("Keyword - Armor Material Light Bonemold", b"ALBM", b"KYWD", 6),
    ("Keyword - Armor Material Light Chitin", b"ALCH", b"KYWD", 6),
    ("Keyword - Armor Material Light Nordic", b"ALNC", b"KYWD", 6),
    ("Keyword - Armor Material Light Stalhrim", b"ALSM", b"KYWD", 6),
    ("Flying Mount - Fly Fast Worldspaces", b"FMFF", b"FLST", 0),
    ("Keyword - Armor Material Heavy Bonemold", b"AHBM", b"KYWD", 6),
    ("Keyword - Armor Material Heavy Chitin", b"AHCH", b"KYWD", 6),
    ("Keyword - Armor Material Heavy Nordic", b"AHNC", b"KYWD", 6),
    ("Keyword - Armor Material Heavy Stalhrim", b"AHSM", b"KYWD", 6),
    ("Keyword - Weapon Material Nordic", b"WPNC", b"KYWD", 6),
    ("Keyword - Weapon Material Stalhrim", b"WPSM", b"KYWD", 6),
    ("Help Manual Creation Club", b"HMCC", b"FLST", 0),
    ("Help Manual Creation Club AE", b"HMAE", b"FLST", 0),
    ("Mods Help FormList", b"MHFL", b"FLST", 0),
];

#[cfg(test)]
mod tests {
    use super::*;
    use openck_session::{Active, OpenOptions};

    /// Without the game: an object taken out of the plugin is again that of its master.
    #[test]
    fn an_object_goes_back() {
        use crate::made_game::{game, rec};
        let dnam = [&b"GOLD"[..], &0x801u32.to_le_bytes(), b"LKPK", &0x802u32.to_le_bytes()].concat();
        let mut s = game("defaults", vec![rec(b"MISC", 0x801, "Coin", vec![]), rec(b"MISC", 0x802, "Pick", vec![]), rec(b"DOBJ", 0x31, "", vec![(b"DNAM", dnam)])]);
        let mut form = s.open_form(GlobalId(0x31)).unwrap();
        let mut view = FormView::default();
        put(&s, &mut form, &mut view, *b"GOLD", Some(GlobalId(0x802)));
        assert_eq!(read(&form), [(*b"GOLD", 0x802)]);
        // The object of the master chosen again leaves the plugin.
        put(&s, &mut form, &mut view, *b"GOLD", Some(GlobalId(0x801)));
        assert!(read(&form).is_empty());
        put(&s, &mut form, &mut view, *b"GOLD", Some(GlobalId(0x802)));
        put(&s, &mut form, &mut view, *b"HAMI", Some(GlobalId(0x801)));
        assert!(s.apply(&form).unwrap());
        // A new window reads what is written now.
        let (mut form, mut view) = (s.open_form(GlobalId(0x31)).unwrap(), FormView::default());
        assert_eq!(merged(&s, &form, &mut view), [(*b"GOLD", 0x802), (*b"LKPK", 0x802), (*b"HAMI", 0x801)]);
        drop_own(&s, &mut form, &mut view, *b"GOLD");
        drop_own(&s, &mut form, &mut view, *b"HAMI");
        assert!(view.error.is_none());
        assert_eq!(merged(&s, &form, &mut view), [(*b"GOLD", 0x801), (*b"LKPK", 0x802)]);
        drop_own(&s, &mut form, &mut view, *b"BTMS");
        assert!(view.error.is_some());
        assert!(s.apply(&form).unwrap());
        assert!(read(&s.open_form(GlobalId(0x31)).unwrap()).is_empty());
        let _ = std::fs::remove_dir_all(&s.game);
    }

    /// The types of the table are those of the game's objects, and a changed object is written.
    #[test]
    fn objects_of_the_game() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-default-test.esp".into()) }).unwrap();
        let g = s.forms_of(Sig(*b"DOBJ"))[0];
        let mut form = s.open_form(g).unwrap();
        let mut n = 0;
        for (u, id) in s.default_objects(g) {
            if let (Some(o), Some(sig)) = (OBJECTS.iter().find(|o| *o.1 == u), s.sig_of(GlobalId(id))) {
                assert_eq!(Sig(*o.2), sig, "{}", o.0);
                n += 1;
            }
        }
        assert!(n > 250, "{n}");
        let mut view = FormView::default();
        put(&s, &mut form, &mut view, *b"GOLD", None);
        put(&s, &mut form, &mut view, *b"HAMI", Some(GlobalId(0xF)));
        assert!(view.error.is_none() && s.apply(&form).unwrap());
        let set = read(&s.open_form(g).unwrap());
        assert!(set.contains(&(*b"GOLD", 0)) && set.contains(&(*b"HAMI", 0xF)));
        s.undo().unwrap();
    }
}
