//! Object Window columns by type, as the CK shows them: which columns a type has and the text of each cell
//! (docs/ck/object-window.md, «Столбцы»).
//!
//! The CK has one table of 119 columns; a type shows a subset of them, always in the table's order. Editor ID,
//! Form ID, Count and Users are always shown; the editor draws them itself, so [`columns`] leaves them out.

use openck_conditions::{Condition, ParamKind, enum_name_raw, flag, run_on};
use openck_lang::tr;
use openck_plugins::GlobalId;
use openck_esp::{Field, FormId, Record, Sig};
use openck_papyrus::vmad::Vmad;

use crate::Session;
use crate::folders::{SPELL_TYPES, find, model_path, u32_at};

/// A column of the Object Window table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    /// The CK's column number.
    pub id: u8,
    pub title: &'static str,
    /// Sorted as a number.
    pub numeric: bool,
}

/// Column titles by number, as in the CK.
const TITLES: [&str; 119] = [
    "Editor ID", "Form ID", "Count", "Users", "Model", "Size", "Name", "ShortName", "Race", "Class", "Faction",
    "Papyrus", "Rank", "Type", "Template", "Min. Lvl", "Match PC Level", "Never Resets", "Owner", "Weight", "Value",
    "Health", "Quality", "Icon", "Enchantment", "Rating", "Speed", "Reach", "Attack Damage", "Automatic",
    "Rate of Fire", "Crit % Mult", "Base Vats to Hit", "Ignores Resist", "Part", "Female", "Teaches", "Level",
    "Effect 1", "Effect 2", "Effect 3", "Effect 4", "Time", "Radius", "Cost", "Animation", "Leveled List", "Inventory",
    "Enchanting", "Playable", "Charge", "Weight Class", "AutoCalc", "Essential", "Respawns", "Movement Type",
    "All <= PC", "PC Start Spell", "Sound", "Texture", "Poison", "Flicker Effect", "Material", "Open Sound",
    "Close Sound", "Pick Up Sound", "Put Down Sound", "Text", "Index", "Water Type", "Priority", "Event",
    "Day of Week", "Month", "Date", "Duration", "Target Data", "Location Data", "Condition Data", "Form Type",
    "Voice Type", "Note Medium", "Num Ranks", "Trait", "Perk Entries", "Message type", "Flags", "Associated Item",
    "Resist Value", "Shader", "Has Delay", "Delay", "Start Game Enabled", "Repeated Stages", "Effect List",
    "Addiction", "Equip Type", "Skill", "Uses Sight", "Critical Damage", "Stagger", "PC Level Multi", "Calc Min",
    "Calc Max", "Melee Dmg", "Unarmed Dmg", "Casting Type", "Delivery", "Aliases", "NavMeshed", "Unique",
    "Motion Type", "Parent Location", "Keyword(s)", "Constant", "Bench Keyword", "Created Item", "Created Count",
    "Required Items",
];

/// Columns the CK sorts as numbers.
const NUMERIC: [u8; 30] = [
    5, 15, 19, 20, 21, 22, 25, 26, 27, 28, 30, 31, 32, 37, 42, 43, 44, 50, 68, 70, 75, 82, 99, 100, 101, 102, 103, 104,
    105, 117,
];

/// Actor value names by index as the windows of the CK have them: the name of the AVIF record of Skyrim.esm, without one
/// that of [`ACTOR_VALUE_KEYS`].
pub const ACTOR_VALUES: [&str; 164] = [
    "Aggression", "Confidence", "Energy", "Morality", "Mood", "Assistance", "One-Handed", "Two-Handed", "Archery",
    "Block", "Smithing", "Heavy Armor", "Light Armor", "Pickpocket", "Lockpicking", "Sneak", "Alchemy", "Speech",
    "Alteration", "Conjuration", "Destruction", "Illusion", "Restoration", "Enchanting", "Health", "Magicka",
    "Stamina", "HealRate", "MagickaRate", "StaminaRate", "SpeedMult", "InventoryWeight", "CarryWeight", "CritChance",
    "MeleeDamage", "UnarmedDamage", "Mass", "VoicePoints", "VoiceRate", "DamageResist", "PoisonResist", "Resist Fire",
    "Resist Shock", "Resist Frost", "MagicResist", "DiseaseResist", "PerceptionCondition", "EnduranceCondition",
    "LeftAttackCondition", "RightAttackCondition", "LeftMobilityCondition", "RightMobilityCondition",
    "BrainCondition", "Paralysis", "Invisibility", "NightEye", "DetectLifeRange", "WaterBreathing", "WaterWalking",
    "IgnoreCrippledLimbs", "Fame", "Infamy", "JumpingBonus", "WardPower", "RightItemCharge", "ArmorPerks",
    "ShieldPerks", "WardDeflection", "Variable01", "Variable02", "Variable03", "Variable04", "Variable05",
    "Variable06", "Variable07", "Variable08", "Variable09", "Variable10", "BowSpeedBonus", "FavorActive",
    "FavorsPerDay", "FavorsPerDayTimer", "LeftItemCharge", "AbsorbChance", "Blindness", "WeaponSpeedMult",
    "ShoutRecoveryMult", "BowStaggerBonus", "Telekinesis", "FavorPointsBonus", "LastBribedIntimidated",
    "LastFlattered", "MovementNoiseMult", "BypassVendorStolenCheck", "BypassVendorKeywordCheck", "WaitingForPlayer",
    "OneHandedMod", "TwoHandedMod", "MarksmanMod", "BlockMod", "SmithingMod", "HeavyArmorMod", "LightArmorMod",
    "PickPocketMod", "LockpickingMod", "SneakMod", "AlchemyMod", "SpeechcraftMod", "AlterationMod", "ConjurationMod",
    "DestructionMod", "IllusionMod", "RestorationMod", "EnchantingMod", "OneHandedSkillAdvance",
    "TwoHandedSkillAdvance", "MarksmanSkillAdvance", "BlockSkillAdvance", "SmithingSkillAdvance",
    "HeavyArmorSkillAdvance", "LightArmorSkillAdvance", "PickPocketSkillAdvance", "LockpickingSkillAdvance",
    "SneakSkillAdvance", "AlchemySkillAdvance", "SpeechcraftSkillAdvance", "AlterationSkillAdvance",
    "ConjurationSkillAdvance", "DestructionSkillAdvance", "IllusionSkillAdvance", "RestorationSkillAdvance",
    "EnchantingSkillAdvance", "LeftWeaponSpeedMult", "DragonSouls", "CombatHealthRegenMult", "OneHandedPowerMod",
    "TwoHandedPowerMod", "MarksmanPowerMod", "BlockPowerMod", "SmithingPowerMod", "HeavyArmorPowerMod",
    "LightArmorPowerMod", "PickPocketPowerMod", "LockpickingPowerMod", "SneakPowerMod", "AlchemyPowerMod",
    "SpeechcraftPowerMod", "AlterationPowerMod", "ConjurationPowerMod", "DestructionPowerMod", "IllusionPowerMod",
    "RestorationPowerMod", "EnchantingPowerMod", "DragonRend", "AttackDamageMult", "HealRateMult", "MagickaRateMult",
    "StaminaRateMult", "WerewolfPerks", "VampirePerks", "GrabActorOffset", "Grabbed", "DEPRECATED05", "ReflectDamage",
];

/// Weapon animation types (DNAM byte 0): the weapon's Type.
const WEAPON_TYPES: [&str; 10] = [
    "HandToHandMelee", "OneHandSword", "OneHandDagger", "OneHandAxe", "OneHandMace", "TwoHandSword", "TwoHandAxe",
    "Bow", "Staff", "Crossbow",
];

/// Magic effect archetypes (DATA offset 0x40): the effect's Type.
const ARCHETYPES: [&str; 47] = [
    "Value Modifier", "Script", "Dispel", "Cure Disease", "Absorb", "Dual Value Modifier", "Calm", "Demoralize",
    "Frenzy", "Disarm", "Command Summoned", "Invisibility", "Light", "Darkness", "Night Eye", "Lock", "Open",
    "Bound Weapon", "Summon Creature", "Detect Life", "Telekinesis", "Paralysis", "Reanimate", "Soul Trap",
    "Turn Undead", "Guide", "Werewolf Feed", "Cure Paralysis", "Cure Addiction", "Cure Poison", "Concussion",
    "Value and Parts", "Accum. Magnitude", "Stagger", "Peak Value Modifier", "Cloak", "Werewolf", "Slow Time",
    "Rally", "Enhance Weapon", "Spawn Hazard", "Etherealize", "Banish", "Spawn Scripted Ref", "Disguise",
    "Grab Actor", "Vampire Lord",
];

/// Package types (PKDT byte 4): the package's Type.
const PACKAGE_TYPES: [&str; 20] = [
    "Find", "Follow", "Escort", "Eat", "Sleep", "Wander", "Travel", "Accompany", "Use Item At", "Ambush",
    "Flee not Combat", "Cast Magic", "SandBox", "Patrol", "Guard", "Dialogue", "Use Weapon", "Find", "Package",
    "Package Template",
];

const CASTING: [&str; 3] = ["Constant Effect", "Fire and Forget", "Concentration"];
const DELIVERY: [&str; 5] = ["Self", "Contact", "Aimed", "Target Actor", "Target Location"];
const DAYS: [&str; 11] = [
    "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Weekdays (MTWTF)",
    "Weekends (SS)",
    "Monday, Wednesday, Friday", "Tuesday, Thursday",
];

/// The months and seasons of a package, as the CK calls them.
const MONTHS: [&str; 16] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    "Spring (MAM)", "Summer (JJA)", "Autumn (SON)", "Winter (DJF)",
];

/// The settings of the spell cost formula, from the set's GMSTs (the defaults are the CK's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Magic {
    /// fMagicAreaBaseCostMult
    area: f32,
    /// fMagicDurMagBaseCostMult
    duration: f32,
    /// fMagicCostScale
    scale: f32,
    /// fMagicRangeTargetCostMult
    aimed: f32,
}

impl Default for Magic {
    fn default() -> Self {
        Magic { area: 0.15, duration: 0.1, scale: 1.1, aimed: 1.5 }
    }
}

/// The columns a type has (not the always-shown four), in the CK's order.
pub fn columns(sig: Sig) -> Vec<Column> {
    let mut ids: Vec<u8> = visible(sig).to_vec();
    if ids.is_empty() && !listed(sig) {
        if has_sub(sig, b"MODL") {
            ids.extend([4, 5]);
        }
        if has_sub(sig, b"FULL") {
            ids.push(6);
        }
    }
    if has_sub(sig, b"KWDA") {
        ids.push(113);
    }
    ids.sort_unstable();
    ids.dedup();
    ids.into_iter()
        .map(|id| Column { id, title: TITLES[id as usize], numeric: NUMERIC.contains(&id) })
        .collect()
}

/// Whether the CK has a column list of its own for the type (otherwise Model, Size and Name by what it has).
fn listed(sig: Sig) -> bool {
    !visible(sig).is_empty() || matches!(&sig.0, b"DOBJ")
}

/// The CK's column list of a type, without Keyword(s), which every type with keywords has.
fn visible(sig: Sig) -> &'static [u8] {
    match &sig.0 {
        b"MICN" => &[23],
        b"GLOB" => &[13, 20, 114],
        b"SOUN" => &[58],
        b"MGEF" => &[4, 5, 6, 13, 38, 44, 86, 87, 88, 89, 106, 107],
        b"SCPT" => &[13, 18],
        b"LTEX" => &[59, 62],
        b"ENCH" => &[6, 13, 44, 50, 52, 94, 107],
        b"SPEL" => &[6, 13, 44, 52, 57, 94, 106, 107],
        b"SCRL" => &[6, 94, 106, 107],
        b"ACTI" => &[4, 5, 6, 11, 69],
        b"ARMO" => &[4, 5, 6, 11, 13, 19, 20, 21, 23, 24, 25, 48, 51, 65, 66],
        b"BOOK" => &[4, 5, 6, 11, 19, 20, 23, 24, 36, 48, 67],
        b"CONT" => &[4, 5, 6, 11, 19, 47, 54, 63, 64],
        b"DOOR" => &[4, 5, 6, 11, 63, 64],
        b"INGR" => &[4, 5, 6, 11, 19, 23, 38, 39, 40, 41, 44, 96],
        b"LIGH" => &[4, 5, 6, 11, 19, 20, 23, 42, 43, 58, 61],
        b"MISC" | b"APPA" => &[4, 5, 6, 11, 19, 20, 23, 65, 66],
        b"MSTT" => &[4, 5, 6],
        b"FLOR" => &[4, 5, 6, 11],
        b"FURN" => &[4, 5, 6, 11, 13],
        b"WEAP" => &[4, 5, 6, 11, 13, 19, 20, 21, 23, 24, 26, 27, 28, 29, 30, 31, 32, 33, 48, 65, 66, 96, 98, 99, 100],
        b"AMMO" => &[4, 5, 6, 13, 20, 23, 26, 33],
        b"NPC_" => &[6, 7, 8, 9, 10, 11, 12, 14, 35, 37, 45, 47, 52, 53, 54, 80, 101, 102, 103, 104, 105, 110],
        b"LVLN" | b"LVLI" => &[46, 56],
        b"KEYM" => &[4, 5, 6, 11, 19, 20, 23],
        b"ALCH" => &[4, 5, 6, 11, 19, 23, 44, 52, 60, 65, 66, 94, 95, 96],
        b"NOTE" => &[4, 5, 81],
        b"COBJ" => &[115, 116, 117, 118],
        b"PROJ" => &[4, 5, 6, 111],
        b"QUST" => &[6, 70, 71, 91, 92, 93, 108],
        b"PACK" => &[13, 14, 18, 42, 72, 73, 74, 75, 76, 78],
        b"LSCR" => &[4, 59, 67],
        b"ANIO" => &[4, 5],
        b"EFSH" => &[59],
        b"PERK" => &[37, 82, 83, 84],
        b"ADDN" => &[4, 5, 68],
        b"CAMS" | b"ARMA" => &[4, 5],
        b"ECZN" => &[15, 16, 17, 18],
        b"LCTN" => &[6, 112],
        _ => &[],
    }
}

/// Whether the schema of type `sig` has subrecord `sub`.
fn has_sub(sig: Sig, sub: &[u8; 4]) -> bool {
    openck_defs::record(sig.0).is_some_and(|d| d.members.iter().any(|m| m.accepts(*sub)))
}

fn at<const N: usize>(data: &[u8], i: usize) -> Option<[u8; N]> {
    data.get(i..i + N)?.try_into().ok()
}
fn u8_at(data: &[u8], i: usize) -> Option<u8> {
    data.get(i).copied()
}
fn i8_at(data: &[u8], i: usize) -> Option<i8> {
    data.get(i).map(|&b| b as i8)
}
fn u16_at(data: &[u8], i: usize) -> Option<u16> {
    at(data, i).map(u16::from_le_bytes)
}
fn i16_at(data: &[u8], i: usize) -> Option<i16> {
    at(data, i).map(i16::from_le_bytes)
}
fn i32_at(data: &[u8], i: usize) -> Option<i32> {
    at(data, i).map(i32::from_le_bytes)
}
fn f32_at(data: &[u8], i: usize) -> Option<f32> {
    at(data, i).map(f32::from_le_bytes)
}

/// The names the CK itself has for them (`1414e4e20`): these stand in conditions.
pub const ACTOR_VALUE_KEYS: [&str; 164] = [
    "Aggression", "Confidence", "Energy", "Morality", "Mood", "Assistance", "OneHanded", "TwoHanded", "Marksman",
    "Block", "Smithing", "HeavyArmor", "LightArmor", "Pickpocket", "Lockpicking", "Sneak", "Alchemy", "Speechcraft",
    "Alteration", "Conjuration", "Destruction", "Illusion", "Restoration", "Enchanting", "Health", "Magicka",
    "Stamina", "HealRate", "MagickaRate", "StaminaRate", "SpeedMult", "InventoryWeight", "CarryWeight", "CritChance",
    "MeleeDamage", "UnarmedDamage", "Mass", "VoicePoints", "VoiceRate", "DamageResist", "PoisonResist", "FireResist",
    "ElectricResist", "FrostResist", "MagicResist", "DiseaseResist", "PerceptionCondition", "EnduranceCondition",
    "LeftAttackCondition", "RightAttackCondition", "LeftMobilityCondition", "RightMobilityCondition",
    "BrainCondition", "Paralysis", "Invisibility", "NightEye", "DetectLifeRange", "WaterBreathing", "WaterWalking",
    "IgnoreCrippledLimbs", "Fame", "Infamy", "JumpingBonus", "WardPower", "RightItemCharge", "ArmorPerks",
    "ShieldPerks", "WardDeflection", "Variable01", "Variable02", "Variable03", "Variable04", "Variable05",
    "Variable06", "Variable07", "Variable08", "Variable09", "Variable10", "BowSpeedBonus", "FavorActive",
    "FavorsPerDay", "FavorsPerDayTimer", "LeftItemCharge", "AbsorbChance", "Blindness", "WeaponSpeedMult",
    "ShoutRecoveryMult", "BowStaggerBonus", "Telekinesis", "FavorPointsBonus", "LastBribedIntimidated",
    "LastFlattered", "MovementNoiseMult", "BypassVendorStolenCheck", "BypassVendorKeywordCheck", "WaitingForPlayer",
    "OneHandedMod", "TwoHandedMod", "MarksmanMod", "BlockMod", "SmithingMod", "HeavyArmorMod", "LightArmorMod",
    "PickPocketMod", "LockpickingMod", "SneakMod", "AlchemyMod", "SpeechcraftMod", "AlterationMod", "ConjurationMod",
    "DestructionMod", "IllusionMod", "RestorationMod", "EnchantingMod", "OneHandedSkillAdvance",
    "TwoHandedSkillAdvance", "MarksmanSkillAdvance", "BlockSkillAdvance", "SmithingSkillAdvance",
    "HeavyArmorSkillAdvance", "LightArmorSkillAdvance", "PickPocketSkillAdvance", "LockpickingSkillAdvance",
    "SneakSkillAdvance", "AlchemySkillAdvance", "SpeechcraftSkillAdvance", "AlterationSkillAdvance",
    "ConjurationSkillAdvance", "DestructionSkillAdvance", "IllusionSkillAdvance", "RestorationSkillAdvance",
    "EnchantingSkillAdvance", "LeftWeaponSpeedMult", "DragonSouls", "CombatHealthRegenMult", "OneHandedPowerMod",
    "TwoHandedPowerMod", "MarksmanPowerMod", "BlockPowerMod", "SmithingPowerMod", "HeavyArmorPowerMod",
    "LightArmorPowerMod", "PickPocketPowerMod", "LockpickingPowerMod", "SneakPowerMod", "AlchemyPowerMod",
    "SpeechcraftPowerMod", "AlterationPowerMod", "ConjurationPowerMod", "DestructionPowerMod", "IllusionPowerMod",
    "RestorationPowerMod", "EnchantingPowerMod", "DragonRend", "AttackDamageMult", "HealRateMult", "MagickaRateMult",
    "StaminaRateMult", "WerewolfPerks", "VampirePerks", "GrabActorOffset", "Grabbed", "DEPRECATED05", "ReflectDamage",
];

fn yes(b: bool) -> String {
    (if b { "Yes" } else { "No" }).into()
}
fn y(b: bool) -> String {
    (if b { "Y" } else { "N" }).into()
}

/// An actor value's name, empty for none (-1).
pub fn actor_value(i: i32) -> Option<&'static str> {
    usize::try_from(i).ok().and_then(|i| ACTOR_VALUES.get(i).copied())
}

/// The text of a long field as the CK shortens it.
fn long_text(s: String) -> String {
    if s.len() > 0x800 {
        let kb = s.len() / 1024;
        format!("{kb:02}.{:02} KB text", (s.len() % 1024) * 100 / 1024)
    } else {
        s
    }
}

/// A magic effect of a spell, enchantment, potion, ingredient or scroll (EFID + EFIT).
struct Effect {
    /// The effect's MGEF: plugin and fields.
    mgef: Option<(usize, Vec<Field>)>,
    magnitude: f32,
    area: u32,
    duration: u32,
}

/// What the cost formula takes from a magic effect (MGEF DATA).
struct EffectInfo {
    flags: u32,
    base: f32,
    skill: i32,
    casting: u32,
    delivery: u32,
    archetype: u32,
    values: [i32; 2],
}

/// Archetypes that work on an actor value: the bit 2 of the CK's table of them.
const OF_VALUES: [u32; 17] = [0, 4, 5, 6, 7, 8, 11, 14, 21, 24, 31, 32, 34, 38, 39, 42, 45];
const DUAL: u32 = 5;

impl EffectInfo {
    fn of(fields: &[Field]) -> Option<EffectInfo> {
        let d = &find(fields, b"DATA")?.data;
        Some(EffectInfo {
            flags: u32_at(d, 0)?,
            base: f32_at(d, 4)?,
            skill: i32_at(d, 0xC)?,
            casting: u32_at(d, 0x50)?,
            delivery: u32_at(d, 0x54)?,
            archetype: u32_at(d, 0x40)?,
            values: [i32_at(d, 0x44)?, i32_at(d, 0x58).unwrap_or(-1)],
        })
    }
}

/// What the windows show of a magic effect with its numbers in an item.
#[derive(Clone, Debug)]
pub struct EffectLook {
    pub name: String,
    pub base: f32,
    pub cost: f32,
    pub magnitude: f32,
    pub duration: u32,
    /// Seconds it takes to fade.
    pub taper: f32,
    /// Its Casting Time.
    pub charge: f32,
    pub school: &'static str,
    pub casting: &'static str,
    pub delivery: &'static str,
    pub level: &'static str,
    /// The flags of the magic effect.
    pub flags: u32,
    /// The actor value it works on, both of an effect of two; empty for the others.
    pub value: String,
    /// The text of the magic item with the numbers in it.
    pub description: String,
}

impl Magic {
    /// The cost of one effect, as the CK computes it.
    fn cost(&self, e: &Effect, m: &EffectInfo) -> f32 {
        let magnitude = if m.flags & 0x400 != 0 { 0.0 } else { e.magnitude };
        let area = if m.flags & 0x800 != 0 { 0 } else { e.area };
        let duration = if m.flags & 0x200 != 0 { 0 } else { e.duration };
        let area = (area as f32 * self.area).max(1.0);
        let duration = if m.casting != 2 && duration > 0 { duration as f32 * self.duration } else { 1.0 };
        let aimed = if m.delivery == 2 { self.aimed } else { 1.0 };
        aimed * area * m.base * (magnitude.max(1.0) * duration).powf(self.scale)
    }
}

impl Session {
    /// The casting and the delivery of a magic effect.
    pub fn effect_way(&self, magic: GlobalId) -> Option<(u32, u32)> {
        if self.sig_of(magic) != Some(Sig(*b"MGEF")) {
            return None;
        }
        let e = EffectInfo::of(&self.shown_fields(magic)?.1)?;
        Some((e.casting, e.delivery))
    }

    pub fn effect_look(&self, magic: GlobalId, magnitude: f32, area: u32, duration: u32) -> Option<EffectLook> {
        if self.sig_of(magic) != Some(Sig(*b"MGEF")) {
            return None;
        }
        let (p, fields) = self.shown_fields(magic)?;
        let info = EffectInfo::of(&fields)?;
        let d = &find(&fields, b"DATA")?.data;
        let name = find(&fields, b"FULL").map(|f| self.text_of(p, Sig(*b"MGEF"), f)).unwrap_or_default();
        let taper = f32_at(d, 0x38).unwrap_or(0.0);
        let level = ["Novice", "Apprentice", "Adept", "Expert", "Master"][(u32_at(d, 0x28).unwrap_or(0) / 25).min(4) as usize];
        let cost = self.magic().cost(&Effect { mgef: None, magnitude, area, duration }, &info);
        Some(EffectLook {
            name,
            base: info.base,
            cost,
            magnitude,
            duration,
            taper,
            charge: f32_at(d, 0x30).unwrap_or(0.0),
            school: actor_value(info.skill).unwrap_or("None"),
            casting: CASTING.get(info.casting as usize).copied().unwrap_or("None"),
            delivery: DELIVERY.get(info.delivery as usize).copied().unwrap_or("None"),
            level,
            flags: info.flags,
            value: match info.archetype {
                DUAL => info.values.map(|v| actor_value(v).unwrap_or("")).join("/"),
                k if OF_VALUES.contains(&k) => actor_value(info.values[0]).unwrap_or("").to_string(),
                _ => String::new(),
            },
            description: find(&fields, b"DNAM").map(|f| self.effect_text(p, f, magnitude, area, duration)).unwrap_or_default(),
        })
    }

    fn effect_text(&self, p: usize, f: &Field, magnitude: f32, area: u32, duration: u32) -> String {
        let text = match u32_at(&f.data, 0).filter(|_| self.localized(p) && f.data.len() == 4) {
            Some(0) => String::new(),
            Some(id) => self.lstring(p, Sig(*b"MGEF"), f.sig, id).unwrap_or_default(),
            None => self.encoding.decode(&f.data),
        };
        text.replace("<mag>", &magnitude.to_string()).replace("<dur>", &duration.to_string()).replace("<area>", &area.to_string())
    }

    /// What a spell or another magic item costs, as the CK shows it.
    pub fn magic_total(&self, g: GlobalId) -> String {
        let Some((p, fields)) = self.shown_fields(g) else { return String::new() };
        let Some(d) = find(&fields, b"SPIT").or_else(|| find(&fields, b"ENIT")) else { return String::new() };
        let manual = u32_at(&d.data, 4).unwrap_or(0) & 1 != 0;
        self.magic_cost(p, &fields, manual.then(|| i32_at(&d.data, 0).unwrap_or(0)))
    }

    fn magic(&self) -> Magic {
        *self.magic.get_or_init(|| self.read_magic())
    }

    /// The spell cost settings from the set's GMSTs: the last plugin wins.
    fn read_magic(&self) -> Magic {
        let mut m = Magic::default();
        let all = self.set.plugins.iter().filter_map(|l| l.plugin.top_group(Sig(*b"GMST"))).flat_map(|g| &g.entries);
        for e in all {
            let openck_esp::Entry::Record(r) = e else { continue };
            let Ok(fields) = r.fields() else { continue };
            let Some(edid) = find(&fields, b"EDID").map(|f| self.encoding.decode(&f.data)) else { continue };
            let slot = match edid.to_ascii_lowercase().as_str() {
                "fmagicareabasecostmult" => &mut m.area,
                "fmagicdurmagbasecostmult" => &mut m.duration,
                "fmagiccostscale" => &mut m.scale,
                "fmagicrangetargetcostmult" => &mut m.aimed,
                _ => continue,
            };
            if let Some(v) = find(&fields, b"DATA").and_then(|f| f32_at(&f.data, 0)) {
                *slot = v;
            }
        }
        m
    }

    /// The cells of a form for [`columns`] of its type (`name` is its Name).
    pub(crate) fn cells(&self, p: usize, rec: &Record, fields: &[Field], name: &str) -> Vec<String> {
        let sig = rec.sig();
        columns(sig).iter().map(|c| self.cell(p, rec, fields, name, c.id)).collect()
    }

    /// The text of a subrecord: a string, or the string table's string in a localized plugin (FULL, SHRT and DESC,
    /// the only lstrings the columns show).
    pub(crate) fn text_of(&self, p: usize, sig: Sig, f: &Field) -> String {
        if self.localized(p) && f.data.len() == 4 && matches!(&f.sig.0, b"FULL" | b"SHRT" | b"DESC") {
            let id = u32_at(&f.data, 0).unwrap_or(0);
            if id == 0 {
                return String::new();
            }
            return self.lstring(p, sig, f.sig, id).unwrap_or_else(|| tr!("<string {id:08X}?>",
                "<строка {id:08X}?>"));
        }
        self.encoding.decode(&f.data)
    }

    /// The Editor ID of the form a FormID at `i` of `data` (plugin `p`) points to; `None` for none.
    fn edid_in(&self, p: usize, data: &[u8], i: usize) -> Option<String> {
        let id = u32_at(data, i).filter(|&id| id != 0)?;
        self.edid_of(self.set.to_global(p, FormId(id)))
    }

    /// The Editor ID a FormID subrecord points to, empty if none.
    fn edid_field(&self, p: usize, fields: &[Field], sub: &[u8; 4]) -> String {
        find(fields, sub).and_then(|f| self.edid_in(p, &f.data, 0)).unwrap_or_default()
    }

    /// The Name of the form a FormID points to.
    fn name_in(&self, p: usize, data: &[u8], i: usize) -> Option<String> {
        let id = u32_at(data, i).filter(|&id| id != 0)?;
        let (q, rec) = self.shown(self.set.to_global(p, FormId(id)))?;
        let fields = rec.fields().ok()?;
        Some(find(&fields, b"FULL").map(|f| self.text_of(q, rec.sig(), f)).unwrap_or_default())
    }

    /// The fields of the form a FormID at `i` of `data` points to, with its plugin.
    fn shown_ref(&self, p: usize, data: &[u8], i: usize) -> Option<(usize, Vec<Field>)> {
        let id = u32_at(data, i).filter(|&id| id != 0)?;
        self.shown_fields(self.set.to_global(p, FormId(id)))
    }

    /// The Condition Data column of a package: its own conditions (before PKCU) in the CK's text,
    /// `OnTarget(GetIsID Player == 1.00) AND (…)`.
    fn condition_data(&self, p: usize, fields: &[Field]) -> String {
        let end = fields.iter().position(|f| &f.sig.0 == b"PKCU").unwrap_or(fields.len());
        let Ok(lists) = openck_conditions::lists(&fields[..end]) else {
            return String::new();
        };
        let conds: Vec<&Condition> = lists.iter().flat_map(|l| &l.conditions).collect();
        let mut out = String::new();
        for (i, c) in conds.iter().enumerate() {
            match c.run_on {
                run_on::TARGET => out.push_str("OnTarget"),
                run_on::REFERENCE => out.push_str("OnRef"),
                _ => {}
            }
            out.push('(');
            out.push_str(&c.function_name());
            out.push(' ');
            out.push_str(&self.condition_params(p, c));
            out.push(' ');
            out.push_str(c.op.as_str());
            out.push(' ');
            if c.has(flag::GLOBAL) {
                match self.edid_in(p, &c.value.to_le_bytes(), 0) {
                    Some(n) => out.push_str(&format!("Global: '{n}'")),
                    None => out.push_str("Global: NONE"),
                }
            } else {
                out.push_str(&format!("{:.2}", f32::from_bits(c.value)));
            }
            out.push(')');
            if i + 1 < conds.len() {
                out.push_str(if c.is_or() { " OR " } else { " AND " });
            }
        }
        if out.is_empty() { "None".into() } else { out }
    }

    /// The value of a game setting as the CK lists it: the type is the first letter of its name.
    pub fn setting_text(&self, g: GlobalId) -> String {
        let Some((p, fields)) = self.shown_fields(g) else { return String::new() };
        let Some(data) = find(&fields, b"DATA") else { return String::new() };
        let kind = find(&fields, b"EDID").and_then(|f| f.data.first().copied()).unwrap_or(0);
        let number = i32_at(&data.data, 0).unwrap_or(0);
        match kind.to_ascii_lowercase() {
            b'b' => u8::from(number != 0).to_string(),
            b'f' => format!("{:.6}", f32_at(&data.data, 0).unwrap_or(0.0)),
            b's' if self.localized(p) && data.data.len() == 4 => match number as u32 {
                0 => String::new(),
                id => self.lstring(p, Sig(*b"GMST"), data.sig, id).unwrap_or_else(|| tr!("<string {id:08X}?>",
                    "<строка {id:08X}?>")),
            },
            b's' => self.encoding.decode(&data.data),
            _ => number.to_string(),
        }
    }

    /// The location a reference persists in (its XLCN).
    pub fn persists_in(&self, g: GlobalId) -> Option<GlobalId> {
        let (p, fields) = self.shown_fields(g)?;
        let id = u32_at(&find(&fields, b"XLCN")?.data, 0).filter(|id| *id != 0)?;
        Some(self.set.to_global(p, FormId(id)))
    }

    /// Condition parameters joined by `, `; `NONE` if the function has none.
    /// ⚠ Only forms, numbers and enumerations are checked against the CK; other kinds show the number.
    fn condition_params(&self, p: usize, c: &Condition) -> String {
        let parts: Vec<String> = (0..2)
            .filter_map(|k| {
                let raw = c.params[k];
                Some(match c.param_kind(k) {
                    ParamKind::None => return None,
                    ParamKind::Float => format!("{:.2}", f32::from_bits(raw)),
                    ParamKind::Form(_) => self.edid_in(p, &raw.to_le_bytes(), 0).unwrap_or_default(),
                    ParamKind::Enum(e) => {
                        enum_name_raw(e, raw).map_or_else(|| (raw as i32).to_string(), |n| n.to_string())
                    }
                    ParamKind::String => c.string(k).map_or_else(String::new, |b| self.encoding.decode(b)),
                    _ => (raw as i32).to_string(),
                })
            })
            .collect();
        if parts.is_empty() { "NONE".into() } else { parts.join(", ") }
    }

    fn effects(&self, p: usize, fields: &[Field]) -> Vec<Effect> {
        let mut out: Vec<Effect> = Vec::new();
        for f in fields {
            match &f.sig.0 {
                b"EFID" => out.push(Effect {
                    mgef: u32_at(&f.data, 0)
                        .filter(|&id| id != 0)
                        .and_then(|id| self.shown_fields(self.set.to_global(p, FormId(id)))),
                    magnitude: 0.0,
                    area: 0,
                    duration: 0,
                }),
                b"EFIT" => {
                    if let Some(e) = out.last_mut() {
                        e.magnitude = f32_at(&f.data, 0).unwrap_or(0.0);
                        e.area = u32_at(&f.data, 4).unwrap_or(0);
                        e.duration = u32_at(&f.data, 8).unwrap_or(0);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The cost the CK shows: the set cost if auto-calculation is off, otherwise the sum of the effects' whole costs: so
    /// it is in the records of the game (87 ingredients of 94, against 8 with fractions).
    fn magic_cost(&self, p: usize, fields: &[Field], manual: Option<i32>) -> String {
        if let Some(c) = manual {
            return c.to_string();
        }
        let m = self.magic();
        let total: i32 = self
            .effects(p, fields)
            .iter()
            .filter_map(|e| Some(m.cost(e, &EffectInfo::of(&e.mgef.as_ref()?.1)?) as i32))
            .sum();
        total.to_string()
    }

    /// The Effect List column: `**Name: Mag=… Area=… Dur=… Range=… Cost=… School=…` per effect.
    fn effect_list(&self, fields: &[Field], p: usize) -> String {
        let m = self.magic();
        let parts: Vec<String> = self
            .effects(p, fields)
            .iter()
            .map(|e| {
                let (name, info) = match &e.mgef {
                    Some((q, fs)) => {
                        let name = find(fs, b"FULL").map(|f| self.text_of(*q, Sig(*b"MGEF"), f)).unwrap_or_default();
                        (name, EffectInfo::of(fs))
                    }
                    None => (String::new(), None),
                };
                let cost = info.as_ref().map_or(0, |i| m.cost(e, i) as i32);
                let range = info.as_ref().and_then(|i| DELIVERY.get(i.delivery as usize)).copied().unwrap_or("None");
                let school = info.as_ref().and_then(|i| actor_value(i.skill)).unwrap_or("None");
                format!(
                    "**{name}: Mag={:.2} Area={} Dur={} Range={range} Cost={cost} School={school}",
                    e.magnitude, e.area, e.duration
                )
            })
            .collect();
        parts.join(" ")
    }

    /// `count EDID, …` of the CNTO items, `-NONE-` if none.
    fn items(&self, p: usize, fields: &[Field]) -> String {
        let parts: Vec<String> = fields
            .iter()
            .filter(|f| &f.sig.0 == b"CNTO")
            .map(|f| {
                let count = i32_at(&f.data, 4).unwrap_or(0);
                format!("{count} {}", self.edid_in(p, &f.data, 0).unwrap_or_default())
            })
            .collect();
        if parts.is_empty() { "-NONE-".into() } else { parts.join(", ") }
    }

    pub(crate) fn cell(&self, p: usize, rec: &Record, fields: &[Field], name: &str, id: u8) -> String {
        let sig = rec.sig();
        let s = &sig.0;
        let data = |sub: &[u8; 4]| find(fields, sub).map(|f| &f.data[..]).unwrap_or(&[]);
        let text = |sub: &[u8; 4]| find(fields, sub).map(|f| self.text_of(p, sig, f)).unwrap_or_default();
        let edid = |sub: &[u8; 4]| self.edid_field(p, fields, sub);
        let acbs = data(b"ACBS");
        let flags = u32_at(acbs, 0).unwrap_or(0);
        // An actor whose template gives its traits shows `--` for race and voice.
        let traits = find(fields, b"TPLT").is_some() && u16_at(acbs, 18).unwrap_or(0) & 1 != 0;
        let dnam = data(b"DNAM");
        match id {
            4 => {
                let path = match s {
                    // MODL of these holds forms, not a path.
                    b"ARMO" | b"ARMA" => find(fields, b"MOD2"),
                    b"LSCR" => {
                        let model = find(fields, b"NNAM")
                            .and_then(|f| u32_at(&f.data, 0))
                            .filter(|&id| id != 0)
                            .and_then(|id| self.shown_fields(self.set.to_global(p, FormId(id))));
                        return model
                            .and_then(|(_, fs)| find(&fs, b"MODL").map(|f| model_path(&self.encoding.decode(&f.data))))
                            .unwrap_or_default();
                    }
                    // The model of the Hit Effect Art (DATA+0x60), as in the CK.
                    b"MGEF" => {
                        return self
                            .shown_ref(p, data(b"DATA"), 0x60)
                            .and_then(|(_, fs)| find(&fs, b"MODL").map(|f| model_path(&self.encoding.decode(&f.data))))
                            .unwrap_or_default();
                    }
                    _ => find(fields, b"MODL"),
                };
                path.map(|f| model_path(&self.encoding.decode(&f.data))).unwrap_or_default()
            }
            5 => {
                let b = data(b"OBND");
                // In 16 bits, as in the CK: bounds that are not set (-32768 to 32767) give 1.
                let d = |i: usize| f32::from(i16_at(b, i + 6).unwrap_or(0).wrapping_sub(i16_at(b, i).unwrap_or(0)));
                let size = 0.5 * (d(0).powi(2) + d(2).powi(2) + d(4).powi(2)).sqrt();
                format!("{size:.0}")
            }
            6 => name.to_string(),
            7 => text(b"SHRT"),
            8 if traits => "--".into(),
            8 => edid(b"RNAM"),
            9 => edid(b"CNAM"),
            10 => edid(b"SNAM"),
            12 => match find(fields, b"SNAM") {
                Some(f) => i8_at(&f.data, 4).map(|r| r.to_string()).unwrap_or_default(),
                None => String::new(),
            },
            11 => match find(fields, b"VMAD").and_then(|f| Vmad::decode(&f.data, sig).ok()) {
                Some(v) => v.scripts.iter().map(|s| String::from_utf8_lossy(&s.name).into_owned()).collect::<Vec<_>>().join(", "),
                None => String::new(),
            },
            13 => match s {
                b"GLOB" => u8_at(data(b"FNAM"), 0).map(|c| (c as char).to_string()).unwrap_or_default(),
                b"ENCH" => {
                    let ty = u32_at(data(b"ENIT"), 0x14).unwrap_or(0);
                    (if ty == 0xC { "Staff Enchantment" } else { "Enchantment" }).into()
                }
                b"SPEL" => u32_at(data(b"SPIT"), 8)
                    .and_then(|t| SPELL_TYPES.get(t as usize))
                    .map_or_else(String::new, |t| t.to_string()),
                b"FURN" => {
                    if u32_at(data(b"MNAM"), 0).unwrap_or(0) & 0x400_0000 != 0 {
                        "Perch".into()
                    } else if u8_at(data(b"WBDT"), 0).unwrap_or(0) != 0 {
                        "Workbench".into()
                    } else {
                        String::new()
                    }
                }
                b"PACK" => u8_at(data(b"PKDT"), 4)
                    .and_then(|t| PACKAGE_TYPES.get(t as usize))
                    .map_or_else(String::new, |t| t.to_string()),
                b"WEAP" => u8_at(dnam, 0).and_then(|t| WEAPON_TYPES.get(t as usize)).map_or_else(String::new, |t| t.to_string()),
                b"MGEF" => u32_at(data(b"DATA"), 0x40)
                    .and_then(|t| ARCHETYPES.get(t as usize))
                    .map_or_else(String::new, |t| t.to_string()),
                _ => String::new(),
            },
            14 => match s {
                b"PACK" if u8_at(data(b"PKDT"), 4) == Some(18) => {
                    self.edid_in(p, data(b"PKCU"), 4).unwrap_or_default()
                }
                b"PACK" => String::new(),
                _ => edid(b"TPLT"),
            },
            15 => i8_at(data(b"DATA"), 9).map(|v| v.to_string()).unwrap_or_default(),
            16 => yes(u8_at(data(b"DATA"), 10).unwrap_or(0) & 2 != 0),
            17 => yes(u8_at(data(b"DATA"), 10).unwrap_or(0) & 1 != 0),
            18 => match s {
                b"ECZN" => self.edid_in(p, data(b"DATA"), 0).unwrap_or_default(),
                // The quest that owns the package.
                b"PACK" => edid(b"QNAM"),
                _ => String::new(),
            },
            19 => {
                let w = match s {
                    b"BOOK" => f32_at(data(b"DATA"), 12),
                    b"CONT" => f32_at(data(b"DATA"), 1),
                    b"LIGH" => f32_at(data(b"DATA"), 0x2C),
                    b"ALCH" => f32_at(data(b"DATA"), 0),
                    _ => f32_at(data(b"DATA"), 4),
                };
                format!("{:.2}", w.unwrap_or(0.0))
            }
            20 => match s {
                b"GLOB" => {
                    let v = f32_at(data(b"FLTV"), 0).unwrap_or(0.0);
                    if u8_at(data(b"FNAM"), 0) == Some(b'f') { format!("{v:.6}") } else { (v as i32).to_string() }
                }
                b"BOOK" => i32_at(data(b"DATA"), 8).unwrap_or(0).to_string(),
                b"LIGH" => i32_at(data(b"DATA"), 0x28).unwrap_or(0).to_string(),
                b"AMMO" => i32_at(data(b"DATA"), 0xC).unwrap_or(0).to_string(),
                _ => i32_at(data(b"DATA"), 0).unwrap_or(0).to_string(),
            },
            // Skyrim's items keep no health: the CK shows the empty form's 0.
            21 => "0".into(),
            23 => text(b"ICON"),
            24 => u16_at(data(b"EAMT"), 0).unwrap_or(0).to_string(),
            25 => format!("{:.2}", i32_at(dnam, 0).unwrap_or(0) as f32 / 100.0),
            26 => match s {
                b"AMMO" => {
                    let proj = u32_at(data(b"DATA"), 0)
                        .filter(|&id| id != 0)
                        .and_then(|id| self.shown_fields(self.set.to_global(p, FormId(id))));
                    let speed = proj.and_then(|(_, fs)| find(&fs, b"DATA").and_then(|f| f32_at(&f.data, 8)));
                    format!("{:.2}", speed.unwrap_or(0.0))
                }
                _ => format!("{:.2}", f32_at(dnam, 4).unwrap_or(0.0)),
            },
            27 => format!("{:.2}", f32_at(dnam, 8).unwrap_or(0.0)),
            28 => u16_at(data(b"DATA"), 8).unwrap_or(0).to_string(),
            29 => yes(u16_at(dnam, 0xC).unwrap_or(0) & 2 != 0),
            // Skyrim's weapons have no fire rate: the CK shows its default.
            // The seconds of the attack animation.
            30 => format!("{:.1}", f32_at(dnam, 0x30).unwrap_or(0.0)),
            31 => format!("{:.2}", f32_at(data(b"CRDT"), 4).unwrap_or(0.0)),
            32 => u8_at(dnam, 0x18).unwrap_or(0).to_string(),
            33 => match s {
                b"AMMO" => yes(u32_at(data(b"DATA"), 4).unwrap_or(0) & 1 != 0),
                _ => yes(u16_at(dnam, 0xC).unwrap_or(0) & 1 != 0),
            },
            35 => yes(flags & 1 != 0),
            36 => {
                let d = data(b"DATA");
                let book = u8_at(d, 0).unwrap_or(0);
                if book & 4 != 0 {
                    self.name_in(p, d, 4).unwrap_or_default()
                } else if book & 1 != 0 {
                    i32_at(d, 4).and_then(actor_value).unwrap_or_default().to_string()
                } else {
                    String::new()
                }
            }
            37 => match s {
                b"PERK" => u8_at(data(b"DATA"), 1).unwrap_or(0).to_string(),
                _ => openck_calc::npc::level(acbs, openck_calc::npc::player_level(&self.set)).unwrap_or(0).to_string(),
            },
            // The CK shows the effect's own name.
            38 if s == b"MGEF" => name.to_string(),
            38..=41 if s == b"INGR" => {
                let n = (id - 38) as usize;
                let e = fields.iter().filter(|f| &f.sig.0 == b"EFID").nth(n);
                e.and_then(|f| self.name_in(p, &f.data, 0)).unwrap_or_default()
            }
            42 => match s {
                b"LIGH" => i32_at(data(b"DATA"), 0).unwrap_or(0).to_string(),
                b"PACK" => match find(fields, b"PSDT") {
                    Some(f) => match (i8_at(&f.data, 3), i8_at(&f.data, 4)) {
                        (Some(h), _) if h < 0 => "Any".into(),
                        // CK `%i:%02i`: minute -1 ("any") gives `11:-1`.
                        (Some(h), m) => format!("{h}:{:02}", m.unwrap_or(0)),
                        _ => "N/A".into(),
                    },
                    None => "N/A".into(),
                },
                _ => String::new(),
            },
            43 => u32_at(data(b"DATA"), 4).unwrap_or(0).to_string(),
            44 => match s {
                b"MGEF" => format!("{:.6}", f32_at(data(b"DATA"), 4).unwrap_or(0.0)),
                b"SPEL" => {
                    let d = data(b"SPIT");
                    let manual = u32_at(d, 4).unwrap_or(0) & 1 != 0;
                    self.magic_cost(p, fields, manual.then(|| i32_at(d, 0).unwrap_or(0)))
                }
                b"ENCH" | b"ALCH" | b"INGR" => {
                    let d = data(b"ENIT");
                    let manual = u32_at(d, 4).unwrap_or(0) & 1 != 0;
                    self.magic_cost(p, fields, manual.then(|| i32_at(d, 0).unwrap_or(0)))
                }
                _ => String::new(),
            },
            46 => {
                let parts: Vec<String> = fields
                    .iter()
                    .filter(|f| &f.sig.0 == b"LVLO")
                    .map(|f| {
                        let level = u16_at(&f.data, 0).unwrap_or(0);
                        let count = u16_at(&f.data, 8).unwrap_or(0);
                        format!("{} - {level} ({count})", self.edid_in(p, &f.data, 4).unwrap_or_default())
                    })
                    .collect();
                if parts.is_empty() { "-NONE-".into() } else { parts.join(", ") }
            }
            47 | 118 => self.items(p, fields),
            48 => edid(b"EITM"),
            50 => {
                let d = data(b"ENIT");
                let manual = u32_at(d, 4).unwrap_or(0) & 1 != 0;
                self.magic_cost(p, fields, manual.then(|| i32_at(d, 0xC).unwrap_or(0)))
            }
            51 => {
                let ty = match find(fields, b"BOD2") {
                    Some(f) => u32_at(&f.data, 4),
                    None => u32_at(data(b"BODT"), 8),
                };
                match ty {
                    Some(0) => "Light",
                    Some(1) => "Heavy",
                    _ => "None",
                }
                .into()
            }
            52 => match s {
                b"NPC_" => yes(flags & 0x10 != 0),
                b"SPEL" => yes(u32_at(data(b"SPIT"), 4).unwrap_or(0) & 1 == 0),
                _ => yes(u32_at(data(b"ENIT"), 4).unwrap_or(0) & 1 == 0),
            },
            53 => yes(flags & 2 != 0),
            54 => match s {
                b"NPC_" => yes(flags & 8 != 0),
                b"CONT" => yes(u8_at(data(b"DATA"), 0).unwrap_or(0) & 2 != 0),
                _ => "No".into(),
            },
            56 => yes(u8_at(data(b"LVLF"), 0).unwrap_or(0) & 1 != 0),
            57 => yes(u32_at(data(b"SPIT"), 4).unwrap_or(0) & 0x2_0000 != 0),
            58 => match s {
                b"LIGH" => edid(b"SNAM"),
                _ => match find(fields, b"SDSC") {
                    Some(_) => edid(b"SDSC"),
                    None => text(b"FNAM"),
                },
            },
            59 => match s {
                b"LTEX" => edid(b"TNAM"),
                _ => text(b"ICON"),
            },
            60 => yes(u32_at(data(b"ENIT"), 4).unwrap_or(0) & 0x2_0000 != 0),
            61 => {
                let f = u32_at(data(b"DATA"), 0xC).unwrap_or(0);
                match () {
                    _ if f & 0x8 != 0 => "Flicker",
                    _ if f & 0x40 != 0 => "Flicker Slow",
                    _ if f & 0x80 != 0 => "Pulse",
                    _ if f & 0x100 != 0 => "Pulse Slow",
                    _ => "None",
                }
                .into()
            }
            62 => edid(b"MNAM"),
            63 => edid(b"SNAM"),
            64 => match s {
                b"CONT" => edid(b"QNAM"),
                _ => edid(b"ANAM"),
            },
            65 => edid(b"YNAM"),
            66 => edid(b"ZNAM"),
            67 => long_text(text(b"DESC")),
            68 => i32_at(data(b"DATA"), 0).unwrap_or(0).to_string(),
            69 => edid(b"WNAM"),
            70 => u8_at(dnam, 2).unwrap_or(0).to_string(),
            71 => match find(fields, b"ENAM") {
                Some(f) if f.data.iter().any(|&b| b != 0) => String::from_utf8_lossy(&f.data).into_owned(),
                _ => String::new(),
            },
            72 => match find(fields, b"PSDT").and_then(|f| i8_at(&f.data, 1)) {
                Some(d) => usize::try_from(d).ok().and_then(|d| DAYS.get(d)).unwrap_or(&"Any").to_string(),
                None => "N/A".into(),
            },
            73 => match find(fields, b"PSDT").and_then(|f| i8_at(&f.data, 0)) {
                Some(m) => usize::try_from(m).ok().and_then(|m| MONTHS.get(m)).unwrap_or(&"Any").to_string(),
                None => "N/A".into(),
            },
            74 => match find(fields, b"PSDT").and_then(|f| u8_at(&f.data, 2)) {
                Some(0) => "Any".into(),
                Some(d) => d.to_string(),
                None => "N/A".into(),
            },
            75 => match find(fields, b"PSDT").map(|f| i32_at(&f.data, 8)) {
                Some(Some(d)) if d >= 1 => d.to_string(),
                Some(_) => "None".into(),
                None => "N/A".into(),
            },
            78 if s == b"PACK" => self.condition_data(p, fields),
            80 if traits => "--".into(),
            80 => edid(b"VTCK"),
            82 => u8_at(data(b"DATA"), 2).unwrap_or(0).to_string(),
            83 => yes(u8_at(data(b"DATA"), 0).unwrap_or(0) != 0),
            84 => fields.iter().filter(|f| &f.sig.0 == b"PRKE").count().to_string(),
            86 => {
                let f = u32_at(data(b"DATA"), 0).unwrap_or(0);
                let parts: Vec<&str> =
                    [(1, "Hs"), (4, "Dt"), (2, "Rc")].iter().filter(|(b, _)| f & b != 0).map(|(_, n)| *n).collect();
                parts.join(" ")
            }
            87 => self.edid_in(p, data(b"DATA"), 8).unwrap_or_else(|| "None".into()),
            88 => i32_at(data(b"DATA"), 0x10).and_then(actor_value).unwrap_or("None").into(),
            89 => self.edid_in(p, data(b"DATA"), 0x20).unwrap_or_else(|| "None".into()),
            91 => match f32_at(dnam, 4) {
                Some(d) if d != 0.0 => format!("{d:.6}"),
                _ => "--".into(),
            },
            92 => y(u16_at(dnam, 0).unwrap_or(0) & 1 != 0),
            93 => y(u16_at(dnam, 0).unwrap_or(0) & 8 != 0),
            94 => self.effect_list(fields, p),
            95 => {
                let d = data(b"ENIT");
                let chance = f32_at(d, 0xC).unwrap_or(0.0) * 100.0;
                match self.edid_in(p, d, 8) {
                    Some(a) => format!("{chance:.2}% ({a})"),
                    None => format!("{chance:.2}%"),
                }
            }
            96 => match find(fields, b"ETYP").and_then(|f| self.edid_in(p, &f.data, 0)) {
                Some(e) => e,
                None => "NONE".into(),
            },
            99 => u16_at(data(b"CRDT"), 0).unwrap_or(0).to_string(),
            100 => format!("{:.2}", f32_at(dnam, 0x60).unwrap_or(0.0)),
            101 => y(flags & 0x80 != 0),
            102 => u16_at(acbs, 10).unwrap_or(0).to_string(),
            103 => u16_at(acbs, 12).unwrap_or(0).to_string(),
            106 => {
                let c = match s {
                    b"MGEF" => u32_at(data(b"DATA"), 0x50),
                    b"ENCH" => u32_at(data(b"ENIT"), 8),
                    _ => u32_at(data(b"SPIT"), 0x10),
                };
                c.and_then(|c| CASTING.get(c as usize)).unwrap_or(&"None").to_string()
            }
            107 => {
                let d = match s {
                    b"MGEF" => u32_at(data(b"DATA"), 0x54),
                    b"ENCH" => u32_at(data(b"ENIT"), 0x10),
                    _ => u32_at(data(b"SPIT"), 0x14),
                };
                d.and_then(|d| DELIVERY.get(d as usize)).unwrap_or(&"None").to_string()
            }
            108 => {
                let names: Vec<String> =
                    fields.iter().filter(|f| &f.sig.0 == b"ALID").map(|f| self.encoding.decode(&f.data)).collect();
                names.join(", ")
            }
            110 => yes(flags & 0x20 != 0),
            111 => match u16_at(data(b"DATA"), 2).unwrap_or(0) {
                1 => "Missile",
                2 => "Lobber",
                4 => "Beam",
                8 => "Flame",
                0x10 => "Cone",
                0x20 => "Barrier",
                0x40 => "Arrow",
                _ => "",
            }
            .into(),
            112 => match find(fields, b"PNAM").and_then(|f| self.edid_in(p, &f.data, 0)) {
                Some(e) => e,
                None => "--".into(),
            },
            113 => {
                let k = data(b"KWDA");
                let names: Vec<String> =
                    (0..k.len() / 4).filter_map(|i| self.edid_in(p, k, i * 4)).collect();
                names.join(", ")
            }
            114 => (if rec.header.flags.0 & 0x40 != 0 { "Y" } else { "" }).into(),
            115 => edid(b"BNAM"),
            116 => edid(b"CNAM"),
            117 => u16_at(data(b"NAM1"), 0).unwrap_or(0).to_string(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_columns() {
        let titles: Vec<&str> = columns(Sig(*b"CONT")).iter().map(|c| c.title).collect();
        assert_eq!(
            titles,
            ["Model", "Size", "Name", "Papyrus", "Weight", "Inventory", "Respawns", "Open Sound", "Close Sound", "Keyword(s)"]
                .iter()
                .filter(|t| **t != "Keyword(s)" || has_sub(Sig(*b"CONT"), b"KWDA"))
                .copied()
                .collect::<Vec<_>>()
        );
        assert!(columns(Sig(*b"STAT")).iter().any(|c| c.id == 5 && c.numeric));
        assert!(!columns(Sig(*b"STAT")).iter().any(|c| c.id == 6));
    }

    #[test]
    fn cost() {
        let m = Magic::default();
        let info = EffectInfo { flags: 0, base: 1.0, skill: -1, casting: 1, delivery: 0, archetype: 0, values: [-1; 2] };
        let e = Effect { mgef: None, magnitude: 10.0, area: 0, duration: 0 };
        assert!((m.cost(&e, &info) - 10f32.powf(1.1)).abs() < 1e-4);
        let e = Effect { mgef: None, magnitude: 10.0, area: 20, duration: 30 };
        let want = 3.0 * (10.0f32 * 3.0).powf(1.1);
        assert!((m.cost(&e, &info) - want).abs() < 1e-3);
    }
}
