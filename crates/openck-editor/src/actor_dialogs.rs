//! The tabs of the actor's window at the places of the CK (docs/ck/form-windows.md#вкладки-актёра), in dialog units like
//! those of [`crate::dialogs`].

use eframe::egui::Align;

use crate::actor::{ATTACKS, FACTIONS, PACKAGES, PERKS, SPELLS};
use crate::items::KEYWORDS;
use crate::layout::W::*;
use crate::layout::{At, Page, What};
use crate::race_dialogs::attack_flags;
use crate::{animation_pages as moves, attacks, follow, person};


#[rustfmt::skip]
static TRAITS: [At; 21] = [
    At((7, 66, 245, 31), Box("Far Away Model")),
    At((66, 18, 106, 12), From(0, &V(b"RNAM", "Race"))),
    At((40, 20, 19, 10), Text("Race", Align::Max)),
    At((182, 26, 69, 9), From(0, &B(b"ACBS", "Flags", 0, "Female"))),
    At((66, 33, 106, 12), From(0, &Own(person::skin))),
    At((42, 35, 19, 8), Text("Skin", Align::Max)),
    At((66, 49, 55, 13), From(0, &V(b"NAM6", "Height"))),
    At((164, 49, 55, 13), From(0, &V(b"NAM7", "Weight"))),
    At((35, 52, 24, 8), Text("Height", Align::Min)),
    At((136, 52, 24, 8), Text("Weight", Align::Min)),
    At((189, 77, 55, 13), From(0, &When(person::far_skin, &F(b"DNAM", "Far away model distance", "Distance")))),
    At((37, 78, 106, 12), From(0, &V(b"ANAM", "Skin"))),
    At((9, 80, 25, 8), Text("Skin", Align::Max)),
    At((145, 80, 42, 8), Text("Distance", Align::Max)),
    At((66, 112, 153, 12), From(0, &V(b"VTCK", "Voice Type"))),
    At((23, 115, 36, 10), Text("Voice Type", Align::Max)),
    At((193, 157, 58, 13), From(0, &F(b"ACBS", "Disposition Base (unused)", "Disposition Base"))),
    At((90, 159, 101, 9), Text("Disposition Base", Align::Max)),
    At((66, 183, 153, 12), From(0, &V(b"INAM", "Death Item"))),
    At((3, 185, 57, 10), Text("Death Item", Align::Max)),
    At((75, 209, 176, 8), From(0, &B(b"ACBS", "Flags", 19, "Opposite Gender Anims"))),
];

#[rustfmt::skip]
static STATS: [At; 35] = [
    At((8, 0, 245, 40), Box("Leveling Data")),
    At((114, 42, 139, 136), Box("Skills")),
    At((56, 10, 90, 12), From(1, &Own(follow::level))),
    At((160, 11, 91, 8), From(1, &B(b"ACBS", "Flags", 7, "PC Level Mult"))),
    At((56, 24, 57, 13), From(1, &F(b"ACBS", "Calc min level", "Calc Min"))),
    At((169, 24, 57, 13), From(1, &F(b"ACBS", "Calc max level", "Calc Max"))),
    At((15, 44, 98, 8), From(1, &When(follow::may_auto, &B(b"ACBS", "Flags", 4, "Auto calc stats")))),
    At((122, 52, 125, 120), From(1, &Own(person::skills))),
    At((69, 55, 38, 12), From(1, &F(b"ACBS", "Health Offset", "Health Offset"))),
    At((1, 56, 66, 10), Text("Health Offset", Align::Max)),
    At((69, 73, 38, 12), From(1, &Own(person::base_health))),
    At((8, 74, 59, 10), Text("Base Health", Align::Max)),
    At((69, 91, 38, 12), From(1, &Own(person::health))),
    At((8, 92, 59, 10), Text("Calculated Health", Align::Max)),
    At((69, 114, 38, 12), From(1, &F(b"ACBS", "Magicka Offset", "Magicka Offset"))),
    At((1, 115, 66, 10), Text("Magicka Offset", Align::Max)),
    At((69, 132, 38, 12), From(1, &Own(person::base_magicka))),
    At((0, 133, 67, 10), Text("Base Magicka", Align::Max)),
    At((69, 150, 38, 12), From(1, &Own(person::magicka))),
    At((0, 151, 67, 10), Text("Calculated Magicka", Align::Max)),
    At((70, 173, 38, 12), From(1, &F(b"ACBS", "Stamina Offset", "Stamina Offset"))),
    At((0, 174, 67, 10), Text("Stamina Offset", Align::Max)),
    At((209, 188, 38, 12), From(1, &F(b"ACBS", "Speed Multiplier", "Speed"))),
    At((70, 190, 38, 12), From(1, &Own(person::base_stamina))),
    At((120, 190, 87, 10), Text("Speed", Align::Max)),
    At((0, 191, 67, 10), Text("Base Stamina", Align::Max)),
    At((209, 204, 38, 12), From(1, &When(follow::bleeds_out, &F(b"ACBS", "Bleedout Override", "Bleedout Override")))),
    At((122, 206, 86, 8), From(1, &B(b"ACBS", "Flags", 18, "Bleedout Override"))),
    At((70, 207, 38, 12), From(1, &Own(person::stamina))),
    At((0, 208, 67, 10), Text("Calculated Stamina", Align::Max)),
    At((140, 220, 109, 12), From(1, &V(b"CNAM", "Class"))),
    At((111, 223, 27, 10), Text("Class", Align::Max)),
    At((12, 13, 39, 10), Text("Level", Align::Max)),
    At((10, 26, 43, 10), Text("Calc Min", Align::Max)),
    At((115, 26, 51, 10), Text("Calc Max", Align::Max)),
];

#[rustfmt::skip]
static FACTIONS_AT: [At; 4] = [
    At((7, 7, 245, 10), Text("Factions and Ranks", Align::Center)),
    At((14, 19, 232, 192), From(2, &Grid(&FACTIONS))),
    At((134, 219, 106, 12), From(2, &V(b"CRIF", "Assigned Crime Faction"))),
    At((19, 222, 105, 8), Text("Assigned Crime Faction", Align::Center)),
];

#[rustfmt::skip]
static RELATIONSHIPS: [At; 1] = [
    At((10, 11, 238, 229), Own(person::relationships)),
];

#[rustfmt::skip]
static KEYWORDS_AT: [At; 2] = [
    At((45, 21, 90, 10), Text("Keywords", Align::Min)),
    At((39, 32, 169, 179), From(12, &KEYWORDS)),
];

#[rustfmt::skip]
static AI_DATA: [At; 25] = [
    At((13, 78, 117, 57), Box("")),
    At((54, 26, 79, 12), From(4, &F(b"AIDT", "Aggression", "Aggression"))),
    At((172, 26, 79, 12), From(4, &F(b"AIDT", "Mood", "Mood"))),
    At((9, 28, 41, 10), Text("Aggression", Align::Max)),
    At((135, 28, 33, 10), Text("Mood", Align::Max)),
    At((54, 43, 79, 12), From(4, &F(b"AIDT", "Confidence", "Confidence"))),
    At((198, 43, 33, 12), From(4, &F(b"AIDT", "Energy Level", "Energy"))),
    At((9, 46, 41, 10), Text("Confidence", Align::Max)),
    At((166, 46, 28, 10), Text("Energy", Align::Max)),
    At((171, 60, 79, 12), From(4, &F(b"AIDT", "Morality", "Morality"))),
    At((54, 62, 79, 12), From(4, &F(b"AIDT", "Assistance", "Assistance"))),
    At((139, 63, 28, 10), Text("Morality", Align::Min)),
    At((9, 64, 41, 10), Text("Assistance", Align::Max)),
    At((13, 79, 86, 10), From(4, &Own(person::aggro))),
    At((73, 88, 52, 14), From(4, &F(b"AIDT", "Aggro>Warn", "Warn"))),
    At((19, 91, 52, 8), Text("Warn", Align::Min)),
    At((73, 104, 52, 14), From(4, &F(b"AIDT", "Aggro>Warn/Attack", "Warn/Attack"))),
    At((19, 107, 52, 8), Text("Warn/Attack", Align::Min)),
    At((73, 120, 52, 14), From(4, &F(b"AIDT", "Aggro>Attack", "Attack"))),
    At((19, 123, 52, 8), Text("Attack", Align::Min)),
    At((57, 141, 109, 12), From(4, &V(b"ZNAM", "Combat Style"))),
    At((11, 142, 43, 11), Text("Combat Style", Align::Max)),
    At((57, 161, 109, 12), From(4, &V(b"GNAM", "Gift Filter"))),
    At((11, 163, 43, 11), Text("Gift Filter", Align::Max)),
    At((7, 14, 244, 166), Box("AI Attributes")),
];

#[rustfmt::skip]
static PACKAGES_AT: [At; 14] = [
    At((71, 12, 15, 11), From(5, &Shift(&PACKAGES, true))),
    At((89, 12, 15, 11), From(5, &Shift(&PACKAGES, false))),
    At((13, 14, 54, 8), Text("AI Package List", Align::Min)),
    At((7, 26, 244, 84), From(5, &Grid(&PACKAGES))),
    At((63, 113, 126, 8), Text("Default Package List", Align::Center)),
    At((70, 124, 127, 12), From(10, &V(b"DPLT", "Default Package List"))),
    At((71, 139, 126, 8), Text("Spectator Override Package List", Align::Center)),
    At((71, 149, 127, 12), From(10, &V(b"SPOR", "Spectator Override"))),
    At((73, 165, 126, 8), Text("Observe Dead Body Override Package", Align::Center)),
    At((70, 174, 127, 12), From(10, &V(b"OCOR", "Observe Dead Override"))),
    At((72, 190, 126, 8), Text("Guard Warn Override Package List", Align::Center)),
    At((69, 200, 127, 12), From(10, &V(b"GWOR", "Guard Warn Override"))),
    At((69, 215, 126, 8), Text("Combat Override Package List", Align::Center)),
    At((69, 226, 127, 12), From(10, &V(b"ECOR", "Combat Override"))),
];

#[rustfmt::skip]
static SPELLS_AT: [At; 4] = [
    At((10, 4, 90, 8), Text("Spells", Align::Min)),
    At((7, 14, 244, 108), From(3, &Grid(&SPELLS))),
    At((10, 125, 90, 8), Text("Perks", Align::Min)),
    At((7, 135, 244, 108), From(3, &Grid(&PERKS))),
];

#[rustfmt::skip]
static SOUNDS_AT: [At; 6] = [
    At((5, 64, 246, 179), Box("Actor Sound Data")),
    At((104, 15, 121, 12), From(0, &V(b"NAM8", "Sound Level"))),
    At((58, 18, 41, 10), Text("Sound Level", Align::Min)),
    At((104, 40, 121, 12), From(0, &V(b"CSCR", "Inherits Sounds From"))),
    At((29, 43, 73, 8), Text("Inherits Sounds From", Align::Min)),
    At((11, 78, 233, 159), From(0, &Own(person::sounds))),
];

#[rustfmt::skip]
static ATTACKS_AT: [At; 32] = [
    At((7, 10, 97, 8), Text("Override from Behavior Graph", Align::Min)),
    At((107, 8, 74, 12), From(11, &Attack(&V(b"ATKR", "Override from Behavior Graph")))),
    At((7, 19, 28, 8), Text("Attacks:", Align::Min)),
    At((7, 28, 247, 100), From(11, &Own(attacks::table))),
    At((7, 146, 20, 8), Text("Event", Align::Min)),
    At((164, 146, 42, 8), Text("Attack Angle", Align::Min)),
    At((7, 161, 42, 8), Text("Damage Mult", Align::Min)),
    At((164, 161, 39, 8), Text("Strike Angle", Align::Min)),
    At((164, 175, 41, 8), Text("Knockdown", Align::Min)),
    At((7, 176, 48, 8), Text("Attack Chance", Align::Min)),
    At((7, 191, 26, 8), Text("Stagger", Align::Min)),
    At((7, 206, 50, 8), Text("Recovery Time", Align::Min)),
    At((7, 221, 50, 8), Text("Stamina Mult", Align::Min)),
    At((7, 235, 38, 8), Text("Attack Spell", Align::Min)),
    At((7, 250, 40, 8), Text("Attack Type", Align::Min)),
    At((57, 143, 95, 14), From(11, &Attack(&El(&ATTACKS, 0)))),
    At((214, 143, 40, 14), From(11, &Attack(&El(&ATTACKS, 4)))),
    At((57, 159, 40, 14), From(11, &Attack(&El(&ATTACKS, 1)))),
    At((214, 159, 40, 14), From(11, &Attack(&El(&ATTACKS, 5)))),
    At((57, 174, 40, 14), From(11, &Attack(&El(&ATTACKS, 2)))),
    At((214, 174, 40, 14), From(11, &Attack(&El(&ATTACKS, 7)))),
    At((57, 189, 40, 14), From(11, &Attack(&El(&ATTACKS, 6)))),
    At((57, 203, 40, 14), From(11, &Attack(&El(&ATTACKS, 8)))),
    At((57, 218, 40, 14), From(11, &Attack(&El(&ATTACKS, 9)))),
    At((57, 233, 95, 12), From(11, &Attack(&El(&ATTACKS, 3)))),
    At((57, 247, 95, 12), From(11, &Attack(&El(&ATTACKS, 10)))),
    At((163, 190, 59, 10), From(11, &Attack(&In(attack_flags, "Power Attack", What::Bit(2))))),
    At((163, 202, 66, 10), From(11, &Attack(&In(attack_flags, "Ignore Weapon", What::Bit(0))))),
    At((163, 214, 54, 10), From(11, &Attack(&In(attack_flags, "Bash Attack", What::Bit(1))))),
    At((163, 226, 51, 10), From(11, &Attack(&In(attack_flags, "Left Attack", What::Bit(3))))),
    At((163, 238, 66, 10), From(11, &Attack(&In(attack_flags, "Rotating Attack", What::Bit(4))))),
    At((91, 267, 61, 13), From(11, &Own(attacks::own))),
];

#[rustfmt::skip]
static GEN_PARTS: [At; 28] = [
    At((204, 28, 185, 76), Box("Face Tinting Color")),
    At((69, 3, 93, 12), From(0, &Own(person::complexion))),
    At((217, 3, 108, 12), From(0, &Own(person::hair_color))),
    At((347, 5, 44, 16), From(0, &Own(person::import))),
    At((9, 5, 58, 8), Text("Face Complexion", Align::Min)),
    At((170, 6, 44, 8), Text("Hair Color", Align::Max)),
    At((9, 24, 150, 9), Text("Face Tint Layers", Align::Min)),
    At((9, 37, 182, 280), From(0, &Own(person::tints))),
    At((350, 40, 32, 23), From(0, &Own(person::tint_color))),
    At((206, 41, 27, 10), Text("Preset", Align::Max)),
    At((238, 41, 103, 12), From(0, &Own(person::tint_preset))),
    At((212, 80, 8, 10), Text("R", Align::Max)),
    At((224, 80, 30, 15), From(0, &Own(person::tint_red))),
    At((271, 81, 8, 10), Text("G", Align::Max)),
    At((283, 81, 30, 15), From(0, &Own(person::tint_green))),
    At((338, 81, 30, 15), From(0, &Own(person::tint_blue))),
    At((326, 82, 8, 10), Text("B", Align::Max)),
    At((273, 108, 84, 13), From(0, &Own(person::tint_slide))),
    At((362, 108, 27, 12), From(0, &Own(person::tint_value))),
    At((206, 110, 65, 9), Text("Interpolation value", Align::Min)),
    At((273, 122, 8, 10), Text("0", Align::Max)),
    At((347, 122, 8, 10), Text("1", Align::Max)),
    At((292, 122, 40, 11), From(0, &Own(person::tint_reset))),
    At((211, 138, 150, 9), Text("Base Head Parts", Align::Min)),
    At((209, 150, 181, 75), From(0, &Own(person::base_parts))),
    At((211, 228, 180, 12), From(0, &Own(person::choose_part))),
    At((209, 246, 150, 9), Text("Additional Head Parts", Align::Min)),
    At((209, 259, 184, 59), From(0, &Own(person::more_parts))),
];

#[rustfmt::skip]
static GEN_MORPHS: [At; 50] = [
    At((6, 4, 178, 61), Box("Brow")),
    At((193, 4, 178, 61), Box("Mouth")),
    At((7, 69, 178, 62), Box("Chin")),
    At((193, 69, 178, 62), Box("Jaw")),
    At((193, 134, 178, 82), Box("Eyes")),
    At((7, 135, 178, 44), Box("Cheekbone")),
    At((7, 183, 178, 60), Box("Nose")),
    At((230, 14, 133, 12), Own(person::mouth)),
    At((40, 15, 139, 13), Slide(b"NAM9", "Brows Up/Down")),
    At((199, 16, 17, 8), Text("Type", Align::Min)),
    At((12, 17, 27, 9), Text("Height", Align::Min)),
    At((40, 31, 139, 13), Slide(b"NAM9", "Brows In/Out")),
    At((199, 31, 27, 9), Text("Height", Align::Min)),
    At((229, 31, 139, 13), Slide(b"NAM9", "Lips Up/Down")),
    At((12, 33, 27, 9), Text("Width", Align::Min)),
    At((40, 47, 139, 13), Slide(b"NAM9", "Brows Farward/Back")),
    At((199, 47, 27, 9), Text("Depth", Align::Min)),
    At((229, 47, 139, 13), Slide(b"NAM9", "Lips In/Out")),
    At((12, 49, 28, 9), Text("Depth", Align::Min)),
    At((41, 82, 139, 13), Slide(b"NAM9", "Chin Narrow/Wide")),
    At((199, 82, 27, 9), Text("Height", Align::Min)),
    At((227, 82, 139, 13), Slide(b"NAM9", "Jaw Up/Down")),
    At((12, 83, 27, 9), Text("Width", Align::Min)),
    At((41, 98, 139, 13), Slide(b"NAM9", "Chin Up/Down")),
    At((199, 98, 27, 9), Text("Width", Align::Min)),
    At((227, 98, 139, 13), Slide(b"NAM9", "Jaw Narrow/Wide")),
    At((12, 99, 27, 9), Text("Length", Align::Min)),
    At((41, 113, 139, 13), Slide(b"NAM9", "Chin Underbite/Overbite")),
    At((199, 113, 28, 9), Text("Depth", Align::Min)),
    At((227, 113, 139, 13), Slide(b"NAM9", "Jaw Farward/Back")),
    At((12, 115, 28, 9), Text("Depth", Align::Min)),
    At((230, 145, 133, 12), Own(person::eyes)),
    At((40, 147, 139, 13), Slide(b"NAM9", "Cheeks Up/Down")),
    At((199, 147, 17, 8), Text("Type", Align::Min)),
    At((12, 149, 27, 9), Text("Height", Align::Min)),
    At((40, 162, 139, 13), Slide(b"NAM9", "Cheeks Farward/Back")),
    At((12, 164, 27, 9), Text("Width", Align::Min)),
    At((227, 164, 139, 13), Slide(b"NAM9", "Eyes Up/Down")),
    At((199, 166, 27, 9), Text("Height", Align::Min)),
    At((227, 180, 139, 13), Slide(b"NAM9", "Eyes In/Out")),
    At((199, 182, 27, 9), Text("Width", Align::Min)),
    At((44, 193, 133, 12), Own(person::nose)),
    At((12, 195, 21, 8), Text("Type", Align::Min)),
    At((227, 197, 139, 13), Slide(b"NAM9", "Eyes Farward/Back")),
    At((199, 198, 28, 9), Text("Depth", Align::Min)),
    At((40, 209, 139, 13), Slide(b"NAM9", "Nose Long/Short")),
    At((12, 211, 27, 9), Text("Length", Align::Min)),
    At((238, 221, 108, 14), Own(person::reset_morphs)),
    At((40, 225, 139, 13), Slide(b"NAM9", "Nose Up/Down")),
    At((12, 227, 27, 9), Text("Height", Align::Min)),
];

/// What it plays is seen in the picture of the window.
#[rustfmt::skip]
static ANIMATION: [At; 6] = [
    At((7, 8, 242, 187), From(0, &Own(moves::list))),
    At((7, 201, 242, 45), Box("Preview Controls")),
    At((189, 211, 36, 12), From(0, &Own(moves::speed))),
    At((26, 213, 66, 11), From(0, &Own(moves::walk))),
    At((116, 213, 69, 9), Text("Animation Speed", Align::Min)),
    At((153, 227, 58, 11), From(0, &Own(moves::pause))),
];

#[rustfmt::skip]
static FACE_ANIM: [At; 9] = [
    At((195, 6, 50, 14), Own(moves::reset)),
    At((52, 7, 122, 12), Own(moves::expression)),
    At((13, 8, 39, 10), Text("Expression", Align::Min)),
    At((13, 25, 39, 10), Text("Phonemes", Align::Min)),
    At((140, 26, 39, 10), Text("Modifiers", Align::Min)),
    At((7, 40, 120, 192), Own(moves::phonemes)),
    At((134, 40, 120, 192), Own(moves::modifiers)),
    At((19, 237, 99, 13), Own(moves::phoneme)),
    At((143, 238, 99, 13), Own(moves::modifier)),
];

pub static PAGES: [Page; 15] = [
    Page { name: "Traits", cols: &[&[Place(&TRAITS)]] },
    Page { name: "Stats", cols: &[&[Place(&STATS)]] },
    Page { name: "Factions", cols: &[&[Place(&FACTIONS_AT)]] },
    Page { name: "Relationships", cols: &[&[Place(&RELATIONSHIPS)]] },
    Page { name: "Keywords", cols: &[&[Place(&KEYWORDS_AT)]] },
    Page { name: "AI Data", cols: &[&[Place(&AI_DATA)]] },
    Page { name: "AI Packages", cols: &[&[Place(&PACKAGES_AT)]] },
    Page { name: "Inventory", cols: &[&[From(8, &crate::dialogs::INVENTORY)]] },
    Page { name: "SpellList", cols: &[&[Place(&SPELLS_AT)]] },
    Page { name: "Sounds", cols: &[&[Place(&SOUNDS_AT)]] },
    Page { name: "Animation", cols: &[&[Place(&ANIMATION)]] },
    Page { name: "Attack Data", cols: &[&[Place(&ATTACKS_AT)]] },
    Page { name: "Character Gen Parts", cols: &[&[Place(&GEN_PARTS)]] },
    Page { name: "Character Gen Morphs", cols: &[&[Place(&GEN_MORPHS)]] },
    Page { name: "Face Anim Preview", cols: &[&[Place(&FACE_ANIM)]] },
];
