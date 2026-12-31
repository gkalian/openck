//! The window of a package at the places of the CK (docs/ck/form-windows.md#пакет), in dialog units like those of
//! [`crate::dialogs`]. The first page is drawn by [`crate::package`] itself.

use eframe::egui::Align;

use crate::items::SCRIPTS;
use crate::layout::W::*;
use crate::layout::{At, Layout, Page, Push, What};
use crate::package;

#[rustfmt::skip]
static FLAGS_AT: [At; 29] = [
    At((4, 4, 217, 169), Box("Misc Flags")),
    At((234, 4, 108, 84), Box("Door Flags")),
    At((246, 16, 84, 28), Box("At Package Start")),
    At((246, 52, 84, 28), Box("On Package Change")),
    At((131, 12, 73, 9), Own(package::interrupts::<true>)),
    At((19, 14, 63, 13), B(b"PKDT", "General Flags", 2, "Must Complete")),
    At((131, 25, 73, 9), Own(package::interrupts::<false>)),
    At((19, 26, 60, 13), B(b"PKDT", "General Flags", 10, "Once Per Day")),
    At((258, 28, 55, 13), B(b"PKDT", "General Flags", 6, "Unlock Doors")),
    At((118, 35, 99, 13), B(b"PKDT", "Interrupt Flags", 0, "Hellos to player")),
    At((19, 38, 66, 13), B(b"PKDT", "General Flags", 17, "Always Sneak")),
    At((118, 48, 99, 12), B(b"PKDT", "Interrupt Flags", 1, "Random conversations")),
    At((19, 50, 69, 13), B(b"PKDT", "General Flags", 18, "Allow Swimming")),
    At((118, 60, 99, 12), B(b"PKDT", "Interrupt Flags", 2, "Observe combat behavior")),
    At((19, 63, 88, 12), B(b"PKDT", "Interrupt Flags", 7, "Allow Idle Chatter")),
    At((258, 64, 55, 13), B(b"PKDT", "General Flags", 7, "Unlock Doors")),
    At((118, 72, 99, 12), B(b"PKDT", "Interrupt Flags", 3, "Greet corpse behavior")),
    At((19, 74, 81, 13), B(b"PKDT", "General Flags", 20, "Ignore Combat")),
    At((118, 85, 99, 12), B(b"PKDT", "Interrupt Flags", 4, "Reaction to player actions")),
    At((19, 86, 91, 13), B(b"PKDT", "General Flags", 27, "No Combat Alert")),
    At((19, 97, 73, 13), B(b"PKDT", "General Flags", 23, "Weapon Drawn")),
    At((118, 97, 99, 12), B(b"PKDT", "Interrupt Flags", 5, "Friendly fire comments")),
    At((19, 109, 86, 13), B(b"PKDT", "General Flags", 21, "Weapons Unequipped")),
    At((118, 109, 99, 12), B(b"PKDT", "Interrupt Flags", 6, "Aggro Radius Behavior")),
    At((19, 121, 86, 13), B(b"PKDT", "General Flags", 29, "Wear Sleep Outfit")),
    At((118, 121, 99, 12), B(b"PKDT", "Interrupt Flags", 9, "World Interactions")),
    At((19, 134, 87, 13), B(b"PKDT", "General Flags", 3, "Maintain Speed At Goal")),
    At((19, 148, 67, 13), B(b"PKDT", "General Flags", 13, "Preferred Speed")),
    At((87, 149, 41, 12), F(b"PKDT", "Preferred Speed", "Preferred Speed")),
];

#[rustfmt::skip]
static SCHEDULE_AT: [At; 13] = [
    At((124, 23, 178, 12), F(b"PSDT", "Day Of Week", "Day Of Week")),
    At((74, 25, 46, 8), Text("Day of week:", Align::Max)),
    At((124, 52, 178, 12), Own(package::month)),
    At((74, 54, 46, 8), Text("Month:", Align::Max)),
    At((124, 81, 178, 12), F(b"PSDT", "Date", "Date")),
    At((74, 84, 46, 8), Text("Date:", Align::Max)),
    At((124, 106, 52, 12), F(b"PSDT", "Hour", "Hour")),
    At((245, 106, 52, 12), When(package::at_hour, &F(b"PSDT", "Minute", "Minute"))),
    At((74, 108, 46, 8), Text("Hour", Align::Max)),
    At((192, 108, 46, 8), Text("Mins", Align::Max)),
    At((172, 128, 57, 12), Own(package::duration)),
    At((140, 129, 28, 8), Text("Duration:", Align::Max)),
    At((233, 129, 24, 8), Text("hours", Align::Max)),
];

#[rustfmt::skip]
static EVENTS_AT: [At; 20] = [
    At((7, 7, 148, 155), Box("On Begin")),
    At((162, 7, 149, 155), Box("On End")),
    At((319, 7, 148, 155), Box("On Change")),
    At((39, 21, 109, 13), Blank("Choose", &In(package::idle::<0>, "Idle", What::Value))),
    At((194, 21, 109, 13), Blank("Choose", &In(package::idle::<1>, "Idle", What::Value))),
    At((351, 21, 109, 13), Blank("Choose", &In(package::idle::<2>, "Idle", What::Value))),
    At((14, 22, 19, 11), Text("Idle", Align::Max)),
    At((169, 22, 19, 11), Text("Idle", Align::Max)),
    At((326, 22, 19, 11), Text("Idle", Align::Max)),
    At((39, 38, 109, 12), Own(package::event_topic::<0>)),
    At((194, 38, 109, 12), Own(package::event_topic::<1>)),
    At((351, 38, 109, 12), Own(package::event_topic::<2>)),
    At((14, 39, 19, 11), Text("Topic", Align::Max)),
    At((169, 39, 19, 11), Text("Topic", Align::Max)),
    At((326, 39, 19, 11), Text("Topic", Align::Max)),
    At((14, 55, 134, 101), Own(package::event_code::<0>)),
    At((169, 55, 134, 101), Own(package::event_code::<1>)),
    At((326, 55, 134, 101), Own(package::event_code::<2>)),
    At((7, 164, 56, 8), Text("Attached Scripts:", Align::Min)),
    At((7, 176, 460, 96), SCRIPTS),
];

#[rustfmt::skip]
static IDLES_AT: [At; 10] = [
    At((4, 3, 392, 143), Box("")),
    At((12, 2, 71, 11), Own(package::use_idles)),
    At((10, 15, 379, 93), When(package::has_idles, &Ids(b"IDLA", "Idle Animations"))),
    At((309, 111, 60, 14), When(package::has_idles, &V(b"IDLT", "Idle Timer Setting"))),
    At((247, 113, 56, 8), Text("Idle Timer Setting", Align::Min)),
    At((11, 125, 15, 15), When(package::has_idles, &Move(b"IDLA", "Idle Animations", true))),
    At((29, 125, 15, 15), When(package::has_idles, &Move(b"IDLA", "Idle Animations", false))),
    At((73, 129, 46, 8), When(package::has_idles, &One(b"IDLF", "", 1, 0, "Random"))),
    At((177, 130, 71, 8), When(package::has_idles, &One(b"IDLF", "", 1, 1, "Run In Sequence"))),
    At((312, 131, 64, 7), When(package::has_idles, &B(b"IDLF", "", 2, "Do Once"))),
];

static CONDITIONS_AT: [At; 1] = [At((0, 0, 638, 396), Conds)];
static DATA_AT: [At; 1] = [At((0, 0, 640, 398), Own(package::data))];

static PAGES: [Page; 6] = [
    Page { name: "Package", cols: &[&[Place(&DATA_AT)]] },
    Page { name: "Flags", cols: &[&[Place(&FLAGS_AT)]] },
    Page { name: "Conditions", cols: &[&[Place(&CONDITIONS_AT)]] },
    Page { name: "Schedule", cols: &[&[Place(&SCHEDULE_AT)]] },
    Page { name: "Begin/End/Change", cols: &[&[Place(&EVENTS_AT)]] },
    Page { name: "Idles", cols: &[&[Place(&IDLES_AT)]] },
];

#[rustfmt::skip]
static PACKAGE_AT: [At; 15] = [
    At((406, 6, 140, 12), Own(package::package_type)),
    At((27, 7, 304, 12), Id),
    At((13, 9, 8, 8), Text("ID", Align::Max)),
    At((349, 9, 52, 9), Text("Package Type", Align::Max)),
    At((59, 23, 107, 12), V(b"QNAM", "Owner quest")),
    At((225, 23, 107, 12), Blank("DEFAULT", &V(b"CNAM", "Combat Style"))),
    At((406, 23, 140, 12), Blank("<NONE>", &F(b"PKDT", "Interrupt Override", "Interrupt Override"))),
    At((7, 26, 45, 9), Text("Owner quest", Align::Max)),
    At((178, 26, 43, 9), Text("Combat Style", Align::Min)),
    At((342, 26, 59, 9), Text("Interrupt Override", Align::Max)),
    At((13, 47, 649, 412), Tabs(&PAGES)),
    At((133, 463, 50, 14), Press(Push::Ok)),
    At((231, 463, 50, 14), Press(Push::Cancel)),
    At((7, 465, 60, 11), Press(Push::All)),
    At((287, 463, 50, 14), Press(Push::Apply)),
];

pub static PACKAGE: Layout = Layout { sig: b"PACK", size: [671.0, 479.0], top: &[&[Place(&PACKAGE_AT)]], pages: &[] };
