//! The window of a combat style at the places of the CK (docs/ck/form-windows.md#правила-игры), in dialog units like those
//! of [`crate::dialogs`].

use eframe::egui::Align;

use crate::layout::W::*;
use crate::layout::{At, Layout, Page, Push};

#[rustfmt::skip]
static GENERAL_AT: [At; 31] = [
    At((10, 239, 237, 123), Box("Equipment Score Mults")),
    At((63, 12, 62, 15), Track(b"CSGD", "Offensive Mult", 0.0, 1.0)),
    At((126, 13, 30, 14), F(b"CSGD", "Offensive Mult", "Offensive Mult")),
    At((9, 15, 52, 8), Text("Offensive Mult:", Align::Min)),
    At((63, 31, 62, 15), Track(b"CSGD", "Defensive Mult", 0.0, 1.0)),
    At((126, 32, 30, 14), F(b"CSGD", "Defensive Mult", "Defensive Mult")),
    At((9, 34, 51, 8), Text("Defensive Mult:", Align::Min)),
    At((83, 72, 62, 15), Track(b"CSGD", "Group Offensive Mult", 0.0, 1.0)),
    At((145, 74, 30, 14), F(b"CSGD", "Group Offensive Mult", "Group Offensive Mult")),
    At((10, 75, 72, 8), Text("Group Offensive Mult:", Align::Min)),
    At((83, 88, 62, 15), Track(b"CSGD", "Avoid Threat Chance", 0.0, 1.0)),
    At((145, 90, 30, 14), F(b"CSGD", "Avoid Threat Chance", "Avoid Threat Chance")),
    At((9, 91, 71, 8), Text("Avoid Threat Chance:", Align::Min)),
    At((54, 252, 62, 15), Mult(b"CSGD", "Equipment Score Mult - Melee")),
    At((118, 254, 30, 14), F(b"CSGD", "Equipment Score Mult - Melee", "Equipment Score Mult - Melee")),
    At((20, 255, 22, 8), Text("Melee:", Align::Min)),
    At((54, 268, 62, 15), Mult(b"CSGD", "Equipment Score Mult - Ranged")),
    At((118, 270, 30, 14), F(b"CSGD", "Equipment Score Mult - Ranged", "Equipment Score Mult - Ranged")),
    At((21, 271, 28, 8), Text("Ranged:", Align::Min)),
    At((54, 283, 62, 15), Mult(b"CSGD", "Equipment Score Mult - Magic")),
    At((118, 285, 30, 14), F(b"CSGD", "Equipment Score Mult - Magic", "Equipment Score Mult - Magic")),
    At((21, 286, 22, 8), Text("Magic:", Align::Min)),
    At((54, 298, 62, 15), Mult(b"CSGD", "Equipment Score Mult - Shout")),
    At((118, 300, 30, 14), F(b"CSGD", "Equipment Score Mult - Shout", "Equipment Score Mult - Shout")),
    At((21, 301, 22, 8), Text("Shout:", Align::Min)),
    At((54, 312, 62, 15), Mult(b"CSGD", "Equipment Score Mult - Staff")),
    At((118, 315, 30, 14), F(b"CSGD", "Equipment Score Mult - Staff", "Equipment Score Mult - Staff")),
    At((22, 316, 20, 8), Text("Staff:", Align::Min)),
    At((54, 327, 62, 15), Mult(b"CSGD", "Equipment Score Mult - Unarmed")),
    At((118, 329, 30, 14), F(b"CSGD", "Equipment Score Mult - Unarmed", "Equipment Score Mult - Unarmed")),
    At((21, 330, 32, 8), Text("Unarmed:", Align::Min)),
];

#[rustfmt::skip]
static MELEE_AT: [At; 28] = [
    At((7, 2, 224, 85), Box("Attack")),
    At((7, 94, 224, 90), Box("Bash")),
    At((7, 187, 224, 54), Box("Misc")),
    At((110, 12, 62, 15), Mult(b"CSME", "Attack Staggered Mult")),
    At((172, 13, 30, 14), F(b"CSME", "Attack Staggered Mult", "Attack Staggered Mult")),
    At((15, 15, 75, 8), Text("Attack Staggered Mult:", Align::Min)),
    At((110, 30, 62, 15), Mult(b"CSME", "Power Attack Staggered Mult")),
    At((172, 31, 30, 14), F(b"CSME", "Power Attack Staggered Mult", "Power Attack Staggered Mult")),
    At((15, 32, 97, 8), Text("Power Attack Staggered Mult:", Align::Min)),
    At((110, 48, 62, 15), Mult(b"CSME", "Power Attack Blocking Mult")),
    At((172, 48, 30, 14), F(b"CSME", "Power Attack Blocking Mult", "Power Attack Blocking Mult")),
    At((16, 50, 89, 8), Text("Power Attack Blocking Mult:", Align::Min)),
    At((110, 66, 62, 15), Track(b"CSME", "Special Attack Mult", 0.0, 1.0)),
    At((172, 66, 30, 14), F(b"CSME", "Special Attack Mult", "Special Attack Mult")),
    At((16, 67, 64, 8), Text("Special Attack Mult:", Align::Min)),
    At((110, 105, 62, 15), Mult(b"CSME", "Bash Mult")),
    At((172, 106, 30, 14), F(b"CSME", "Bash Mult", "Bash Mult")),
    At((15, 107, 34, 8), Text("Bash Mult:", Align::Min)),
    At((110, 123, 62, 15), Mult(b"CSME", "Bash Recoil Mult")),
    At((172, 124, 30, 14), F(b"CSME", "Bash Recoil Mult", "Bash Recoil Mult")),
    At((15, 125, 63, 8), Text("Bash Recoiled Mult:", Align::Min)),
    At((172, 142, 30, 14), F(b"CSME", "Bash Attack Mult", "Bash Attack Mult")),
    At((15, 143, 57, 8), Text("Bash Attack Mult:", Align::Min)),
    At((110, 143, 62, 15), Mult(b"CSME", "Bash Attack Mult")),
    At((172, 160, 30, 14), F(b"CSME", "Bash Power Attack Mult", "Bash Power Attack Mult")),
    At((15, 161, 79, 8), Text("Bash Power Attack Mult:", Align::Min)),
    At((110, 161, 62, 15), Mult(b"CSME", "Bash Power Attack Mult")),
    At((15, 198, 77, 10), B(b"DATA", "", 2, "Allow Dual Wielding")),
];

#[rustfmt::skip]
static CLOSE_AT: [At; 16] = [
    At((20, 12, 167, 54), Box("")),
    At((209, 12, 167, 54), Box("")),
    At((27, 12, 39, 10), One(b"DATA", "", 3, 1, "Dueling")),
    At((219, 12, 42, 10), One(b"DATA", "", 3, 2, "Flanking")),
    At((77, 24, 62, 15), Track(b"CSCR", "Circle Mult", 0.0, 1.0)),
    At((269, 24, 62, 15), Track(b"CSCR", "Flank Distance", 0.0, 1.0)),
    At((139, 25, 30, 14), F(b"CSCR", "Circle Mult", "Circle Mult")),
    At((331, 25, 30, 14), F(b"CSCR", "Flank Distance", "Flank Distance")),
    At((29, 27, 36, 8), Text("Circle Mult:", Align::Min)),
    At((221, 27, 50, 8), Text("Flank Distance:", Align::Min)),
    At((77, 42, 62, 15), Track(b"CSCR", "Fallback Mult", 0.0, 1.0)),
    At((269, 42, 62, 15), Track(b"CSCR", "Stalk Time", 0.0, 1.0)),
    At((139, 43, 30, 14), F(b"CSCR", "Fallback Mult", "Fallback Mult")),
    At((331, 43, 30, 14), F(b"CSCR", "Stalk Time", "Stalk Time")),
    At((29, 44, 44, 8), Text("Fallback Mult:", Align::Min)),
    At((221, 44, 36, 8), Text("Stalk Time:", Align::Min)),
];

#[rustfmt::skip]
static LONG_AT: [At; 3] = [
    At((63, 12, 62, 15), Track(b"CSLR", "Strafe Mult", 0.0, 1.0)),
    At((125, 13, 30, 14), F(b"CSLR", "Strafe Mult", "Strafe Mult")),
    At((15, 15, 39, 8), Text("Strafe Mult:", Align::Min)),
];

#[rustfmt::skip]
static FLIGHT_AT: [At; 24] = [
    At((93, 22, 62, 15), Track(b"CSFL", "Dive Bomb Chance", 0.0, 1.0)),
    At((158, 23, 30, 14), F(b"CSFL", "Dive Bomb Chance", "Dive Bomb Chance")),
    At((20, 26, 63, 8), Text("Dive Bomb Chance:", Align::Min)),
    At((93, 39, 62, 15), Track(b"CSFL", "Hover Chance", 0.0, 1.0)),
    At((269, 39, 62, 15), Track(b"CSFL", "Hover Time", 0.0, 1.0)),
    At((158, 40, 30, 14), F(b"CSFL", "Hover Chance", "Hover Chance")),
    At((334, 40, 30, 14), F(b"CSFL", "Hover Time", "Hover Time")),
    At((20, 43, 49, 8), Text("Hover Chance:", Align::Min)),
    At((195, 43, 40, 8), Text("Hover Time:", Align::Min)),
    At((93, 56, 62, 15), Track(b"CSFL", "Ground Attack Chance", 0.0, 1.0)),
    At((269, 56, 62, 15), Track(b"CSFL", "Ground Attack Time", 0.0, 1.0)),
    At((158, 58, 30, 14), F(b"CSFL", "Ground Attack Chance", "Ground Attack Chance")),
    At((334, 58, 30, 14), F(b"CSFL", "Ground Attack Time", "Ground Attack Time")),
    At((20, 60, 76, 8), Text("Ground Attack Chance:", Align::Min)),
    At((195, 60, 66, 8), Text("Ground Attack Time:", Align::Min)),
    At((93, 73, 62, 15), Track(b"CSFL", "Perch Attack Chance", 0.0, 1.0)),
    At((269, 73, 62, 15), Track(b"CSFL", "Perch Attack Time", 0.0, 1.0)),
    At((158, 75, 30, 14), F(b"CSFL", "Perch Attack Chance", "Perch Attack Chance")),
    At((333, 75, 30, 14), F(b"CSFL", "Perch Attack Time", "Perch Attack Time")),
    At((20, 77, 70, 8), Text("Perch Attack Chance:", Align::Min)),
    At((195, 77, 61, 8), Text("Perch Attack Time:", Align::Min)),
    At((93, 92, 62, 15), Track(b"CSFL", "Flying Attack Chance", 0.0, 1.0)),
    At((158, 92, 30, 14), F(b"CSFL", "Flying Attack Chance", "Flying Attack Chance")),
    At((20, 95, 71, 8), Text("Flying Attack Chance:", Align::Min)),
];

static PAGES: [Page; 5] = [
    Page { name: "General", cols: &[&[Place(&GENERAL_AT)]] },
    Page { name: "Melee", cols: &[&[Place(&MELEE_AT)]] },
    Page { name: "Close Range", cols: &[&[Place(&CLOSE_AT)]] },
    Page { name: "Long Range", cols: &[&[Place(&LONG_AT)]] },
    Page { name: "Flight", cols: &[&[Place(&FLIGHT_AT)]] },
];

#[rustfmt::skip]
static COMBAT_AT: [At; 7] = [
    At((34, 8, 101, 13), Id),
    At((7, 10, 23, 10), Text("ID", Align::Min)),
    At((7, 23, 392, 389), Tabs(&PAGES)),
    At((108, 416, 50, 14), Press(Push::Ok)),
    At((264, 416, 50, 14), Press(Push::Cancel)),
    At((7, 418, 60, 11), Press(Push::All)),
    At((320, 416, 50, 14), Press(Push::Apply)),
];

pub static COMBAT: Layout = Layout { sig: b"CSTY", size: [406.0, 437.0], top: &[&[Place(&COMBAT_AT)]], pages: &[] };
