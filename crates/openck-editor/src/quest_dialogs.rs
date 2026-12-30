//! The window of a quest and the dialogs of its aliases at the places of the CK (docs/ck/form-windows.md#квест), in
//! dialog units like those of [`crate::dialogs`].

use eframe::egui::Align;
use openck_model::Path;
use openck_session::Form;

use crate::forms::FormView;
use crate::item_list as items;
use crate::items::SCRIPTS;
use crate::layout::W::*;
use crate::layout::{At, Dialog, Layout, Page, Push, What, of_chosen, under};
use crate::quest_tabs;
use crate::quest::{self, ALIASES, FACTIONS, LOG, OBJECTIVES, PACKAGES, SPELLS, STAGES, TARGETS, TEXT_GLOBALS};

type Found = Option<(Path, &'static str)>;

fn talk_conditions(form: &Form, _: &FormView) -> Found {
    Some((under(form, &["Quest Dialogue Conditions", "Conditions"])?, ""))
}

fn aliases(form: &Form, _: &FormView) -> Found {
    Some((form.list(ALIASES.name)?, ""))
}

fn alias_flags(form: &Form, view: &FormView) -> Found {
    quest::of_alias(form, view, "Flags")
}

fn item(form: &Form, view: &FormView, field: &'static str) -> Found {
    let at = quest::of_alias(form, view, "Items")?.0;
    Some((of_chosen(form, view, &items::ITEMS, &at, 0)?, field))
}

#[rustfmt::skip]
static DATA: [At; 29] = [
    At((440, 28, 112, 13), Own(quest_tabs::tool::<0>)),
    At((440, 46, 90, 13), Own(quest_tabs::tool::<1>)),
    At((440, 67, 90, 13), Own(quest_tabs::tool::<2>)),
    At((440, 87, 90, 13), Own(quest_tabs::tool::<3>)),
    At((536, 87, 27, 12), Own(quest_tabs::assets)),
    At((475, 105, 51, 9), Text("Lines of dialog:", Align::Min)),
    At((537, 103, 26, 12), Own(quest_tabs::lines)),
    At((6, 114, 570, 282), Box("")),
    At((266, 4, 102, 12), F(b"DNAM", "Type", "Type")),
    At((56, 5, 163, 12), Id),
    At((236, 6, 22, 8), Text("Type", Align::Max)),
    At((26, 7, 20, 10), Text("ID", Align::Max)),
    At((56, 21, 163, 12), T(b"FULL", "Quest Name", 1)),
    At((231, 22, 52, 15), Text("Object Window Filter", Align::Max)),
    At((8, 23, 48, 9), Text("Quest Name", Align::Min)),
    At((287, 23, 123, 12), T(b"FLTR", "Object Window Filter", 1)),
    At((56, 38, 100, 12), F(b"DNAM", "Priority", "Priority")),
    At((26, 40, 24, 10), Text("Priority", Align::Max)),
    At((56, 56, 102, 12), In(|f, _| Some((f.path(b"ENAM")?, "")), "", What::Value)),
    At((26, 57, 22, 8), Text("Event", Align::Max)),
    At((541, 68, 109, 10), B(b"DNAM", "Flags", 9, "Exclude from dialogue export")),
    At((56, 75, 79, 10), B(b"DNAM", "Flags", 0, "Start Game Enabled")),
    At((143, 76, 47, 10), B(b"DNAM", "Flags", 8, "Run Once")),
    At((209, 76, 90, 10), B(b"DNAM", "Flags", 10, "Warn on alias fill failure")),
    At((56, 97, 87, 10), B(b"DNAM", "Flags", 3, "Allow repeated stages")),
    At((593, 116, 67, 8), Text("Text Display Globals", Align::Min)),
    At((588, 130, 116, 259), Grid(&TEXT_GLOBALS)),
    At((10, 113, 100, 10), Text("Quest Dialogue Conditions", Align::Min)),
    At((10, 124, 562, 268), In(talk_conditions, "", What::Conds)),
];

#[rustfmt::skip]
static STAGES_AT: [At; 14] = [
    At((6, 6, 147, 379), In(quest::stages_at, "", What::Grid(&STAGES))),
    At((170, 16, 63, 10), In(|f, v| quest::stage(f, v, "Flags"), "Start Up Stage", What::Bit(1))),
    At((238, 16, 71, 10), In(|f, v| quest::stage(f, v, "Flags"), "Shut Down Stage", What::Bit(2))),
    At((311, 16, 126, 10), In(|f, v| quest::stage(f, v, "Flags"), "Keep Instance Data From Here On", What::Bit(3))),
    At((166, 29, 641, 77), In(quest::logs, "", What::List(&LOG))),
    At((166, 113, 48, 8), Text("Log Entry", Align::Min)),
    At((442, 113, 366, 150), Own(quest::log_code)),
    At((166, 126, 263, 117), In(|f, v| quest::log(f, v, 2), "", What::Text(7))),
    At((311, 251, 119, 12), In(|f, v| quest::log(f, v, 3), "", What::Value)),
    At((167, 253, 67, 10), In(|f, v| quest::log(f, v, 0), "Complete Quest", What::Bit(0))),
    At((269, 253, 38, 10), Text("Next quest", Align::Min)),
    At((167, 263, 48, 10), In(|f, v| quest::log(f, v, 0), "Fail Quest", What::Bit(1))),
    At((165, 275, 48, 8), Text("Conditions", Align::Min)),
    At((165, 284, 642, 101), In(|f, v| quest::log(f, v, 1), "", What::Conds)),
];

#[rustfmt::skip]
static OBJECTIVES_AT: [At; 14] = [
    At((9, 82, 564, 322), Box("Quest Objective Data")),
    At((17, 189, 547, 207), Box("Quest Target Data")),
    At((9, 5, 564, 72), In(quest::objectives, "", What::List(&OBJECTIVES))),
    At((38, 95, 63, 13), El(&OBJECTIVES, 0)),
    At((173, 95, 388, 13), In(|f, v| quest::objective(f, v, 2), "", What::Text(1))),
    At((13, 96, 24, 9), Text("Index", Align::Min)),
    At((128, 96, 40, 9), Text("Display Text", Align::Min)),
    At((18, 112, 118, 13), In(|f, v| quest::objective(f, v, 1), "ORed With Previous", What::Bit(0))),
    At((16, 130, 547, 53), In(|f, v| quest::objective(f, v, 3), "", What::List(&TARGETS))),
    At((249, 197, 118, 13), In(|f, v| quest::target(f, v, 0, "Compass Marker Ignores Locks"), "Compass Markers Ignore Locks", What::Bit(0))),
    At((82, 198, 135, 12), In(|f, v| quest::target(f, v, 0, "Alias"), "", What::Value)),
    At((37, 200, 43, 10), Text("Target Alias", Align::Max)),
    At((22, 216, 48, 8), Text("Conditions", Align::Min)),
    At((22, 226, 536, 166), In(|f, v| quest::target(f, v, 1, ""), "", What::Conds)),
];

#[rustfmt::skip]
static ALIASES_AT: [At; 5] = [
    At((20, 6, 149, 8), Own(quest::scope)),
    At((20, 17, 39, 8), Text("Aliases", Align::Min)),
    At((15, 28, 642, 338), In(aliases, "", What::Grid(&ALIASES))),
    At((15, 371, 15, 14), Own(quest::alias_up)),
    At((33, 371, 15, 14), Own(quest::alias_down)),
];

#[rustfmt::skip]
static REFERENCE_AT: [At; 100] = [
    At((527, 45, 176, 275), Box("Scripts")),
    At((343, 113, 25, 26), Box("")),
    At((529, 330, 176, 232), Box("Alias Package Data")),
    At((13, 438, 509, 123), Box("Alias Inventory")),
    At((286, 470, 228, 65), Box("Owner")),
    At((7, 45, 512, 274), Box("Fill Type")),
    At((27, 179, 472, 133), Box("Match Conditions")),
    At((7, 321, 703, 245), Box("Alias Data")),
    At((56, 8, 150, 12), In(|f, v| quest::of_alias(f, v, "Alias Name"), "", What::Text(1))),
    At((261, 8, 99, 12), Own(quest::display_name)),
    At((372, 8, 81, 10), In(alias_flags, "Reserves Reference", What::Bit(0))),
    At((458, 8, 41, 10), In(alias_flags, "Optional", What::Bit(1))),
    At((515, 8, 44, 10), Own(quest::essential)),
    At((576, 8, 47, 10), Own(quest::protected)),
    At((645, 8, 58, 10), In(alias_flags, "Quest Object", What::Bit(2))),
    At((16, 9, 36, 10), Text("Alias Name", Align::Min)),
    At((212, 9, 45, 10), Text("Display Name", Align::Max)),
    At((372, 21, 83, 10), In(alias_flags, "Allow Reuse in Quest", What::Bit(3))),
    At((458, 21, 50, 10), In(alias_flags, "Allow Dead", What::Bit(4))),
    At((515, 21, 59, 10), In(alias_flags, "Allow Disabled", What::Bit(7))),
    At((576, 21, 64, 10), In(alias_flags, "Allow Reserved", What::Bit(9))),
    At((645, 21, 64, 10), In(alias_flags, "Allow Destroyed", What::Bit(12))),
    At((4, 24, 61, 16), Text("Force Into Alias When Filled", Align::Max)),
    At((189, 24, 68, 16), Text("Additional Valid Voice Types For Export", Align::Max)),
    At((70, 26, 114, 12), In(|f, v| quest::of_alias(f, v, "Force Into Alias When Filled"), "", What::Value)),
    At((261, 26, 99, 12), In(|f, v| quest::of_alias(f, v, "Voice Types"), "", What::Value)),
    At((515, 33, 63, 11), When(quest::is_created, &In(alias_flags, "Initially Disabled", What::Bit(15)))),
    At((589, 33, 113, 11), In(alias_flags, "Clears Name When Removed", What::Bit(17))),
    At((372, 34, 71, 10), When(quest::unnamed, &In(alias_flags, "Uses Stored Text", What::Bit(14)))),
    At((458, 34, 53, 10), In(alias_flags, "Stores Text", What::Bit(8))),
    At((140, 53, 356, 14), In(|f, v| quest::fill_at(f, v, 0, &[0], ""), "Select Forced Reference", What::Value)),
    At((28, 56, 87, 9), Own(quest::fill::<0>)),
    At((535, 64, 162, 249), Own(quest::alias_scripts)),
    At((140, 70, 171, 12), In(|f, v| quest::fill_at(f, v, 1, &[0], ""), "NONE", What::Value)),
    At((28, 72, 93, 9), Own(quest::fill::<1>)),
    At((140, 86, 171, 12), In(|f, v| quest::fill_at(f, v, 2, &[0], ""), "NONE", What::Value)),
    At((374, 86, 124, 12), In(|f, v| quest::fill_at(f, v, 2, &[1], ""), "NONE", What::Value)),
    At((28, 88, 93, 9), Own(quest::fill::<2>)),
    At((335, 88, 33, 8), Text("Ref Type", Align::Max)),
    At((140, 103, 171, 12), In(|f, v| quest::fill_at(f, v, 3, &[0], ""), "NONE", What::Value)),
    At((374, 103, 124, 12), Own(quest::external)),
    At((28, 106, 93, 9), Own(quest::fill::<3>)),
    At((335, 106, 33, 8), Text("Alias", Align::Max)),
    At((346, 118, 21, 9), In(|f, v| quest::fill_at(f, v, 4, &[1], "Create"), "At", What::Is(0))),
    At((140, 120, 93, 12), In(|f, v| quest::fill_at(f, v, 4, &[0], ""), "", What::Value)),
    At((258, 120, 54, 12), In(|f, v| quest::fill_at(f, v, 4, &[2], ""), "Easy", What::Value)),
    At((374, 120, 124, 12), In(|f, v| quest::fill_at(f, v, 4, &[1], "Alias"), "NONE", What::Value)),
    At((318, 122, 25, 8), Text("Create", Align::Max)),
    At((28, 123, 107, 9), Own(quest::fill::<4>)),
    At((237, 123, 17, 8), Text("Level", Align::Max)),
    At((346, 128, 21, 9), In(|f, v| quest::fill_at(f, v, 4, &[1], "Create"), "In", What::Is(32768))),
    At((124, 135, 64, 11), When(quest::plain_match, &In(alias_flags, "In Loaded Area", What::Bit(5)))),
    At((188, 135, 38, 11), When(quest::in_loaded_area, &In(alias_flags, "Closest", What::Bit(13)))),
    At((28, 136, 94, 9), Own(quest::fill::<5>)),
    At((140, 147, 171, 12), In(|f, v| quest::fill_at(f, v, 5, &[0, 1, 0], ""), "NONE", What::Value)),
    At((374, 147, 124, 12), In(|f, v| quest::fill_at(f, v, 5, &[0, 1, 1], ""), "NONE", What::Value)),
    At((55, 149, 70, 11), Own(quest::from_event)),
    At((332, 149, 36, 8), Text("Event Data", Align::Max)),
    At((140, 163, 171, 12), In(|f, v| quest::fill_at(f, v, 5, &[0, 0, 0], ""), "NONE", What::Value)),
    At((374, 163, 124, 12), In(|f, v| quest::fill_at(f, v, 5, &[0, 0, 1], ""), "Linked Ref Child", What::Value)),
    At((56, 165, 70, 11), Own(quest::near_alias)),
    At((332, 165, 36, 8), Text("Near Type", Align::Max)),
    At((25, 330, 52, 9), Text("Alias Factions", Align::Min)),
    At((193, 331, 52, 9), Text("Alias Spells", Align::Min)),
    At((361, 331, 52, 9), Text("Alias Keywords", Align::Min)),
    At((19, 342, 165, 89), In(|f, v| quest::of_alias(f, v, "Alias Factions"), "", What::Grid(&FACTIONS))),
    At((534, 342, 165, 89), In(|f, v| quest::of_alias(f, v, "Alias Package Data"), "", What::Grid(&PACKAGES))),
    At((188, 343, 165, 89), In(|f, v| quest::of_alias(f, v, "Alias Spells"), "", What::Grid(&SPELLS))),
    At((356, 343, 165, 89), In(quest::alias_keywords, "", What::Forms)),
    At((587, 435, 15, 11), Own(quest::package_up)),
    At((619, 435, 15, 11), Own(quest::package_down)),
    At((294, 445, 104, 8), Text("Object", Align::Center)),
    At((408, 445, 47, 8), Text("Count", Align::Center)),
    At((466, 445, 47, 8), Text("Health %", Align::Center)),
    At((19, 451, 252, 104), Own(items::table)),
    At((408, 454, 47, 13), In(|f, v| item(f, v, "Count"), "", What::Value)),
    At((466, 454, 47, 13), Own(items::health)),
    At((552, 454, 127, 8), Text("Spectator Override Package List", Align::Center)),
    At((294, 455, 104, 12), In(|f, v| item(f, v, "Item"), "", What::Value)),
    At((552, 464, 127, 12), In(|f, v| quest::of_alias(f, v, "Spectator override package list"), "", What::Value)),
    At((292, 479, 104, 8), Text("NPC", Align::Center)),
    At((406, 479, 104, 8), Text("Faction", Align::Center)),
    At((552, 480, 127, 8), Text("Observe Dead Body Override Package", Align::Center)),
    At((292, 488, 104, 12), Own(items::npc)),
    At((406, 488, 104, 12), Own(items::faction)),
    At((552, 489, 127, 12), In(|f, v| quest::of_alias(f, v, "Observe dead body override package list"), "", What::Value)),
    At((292, 505, 104, 8), Text("Global Variable", Align::Center)),
    At((406, 505, 104, 8), Text("Required Rank", Align::Center)),
    At((552, 505, 127, 8), Text("Guard Warn Override Package List", Align::Center)),
    At((292, 514, 104, 12), Own(items::global)),
    At((406, 514, 104, 12), Own(items::rank)),
    At((552, 515, 127, 12), In(|f, v| quest::of_alias(f, v, "Guard warn override package list"), "", What::Value)),
    At((552, 530, 127, 8), Text("Combat Override Package List", Align::Center)),
    At((552, 541, 127, 12), In(|f, v| quest::of_alias(f, v, "Combat override package list"), "", What::Value)),
    At((290, 542, 120, 14), Own(items::preview)),
    At((472, 543, 41, 13), Own(items::level)),
    At((418, 545, 50, 10), Text("Preview Level", Align::Min)),
    At((293, 579, 50, 14), Press(Push::Ok)),
    At((377, 579, 50, 14), Press(Push::Cancel)),
    At((32, 188, 462, 120), In(quest::alias_conditions, "", What::Conds)),
];

#[rustfmt::skip]
static LOCATION_AT: [At; 30] = [
    At((7, 39, 497, 232), Box("Fill Type")),
    At((15, 129, 482, 133), Box("Match Conditions")),
    At((56, 10, 207, 12), In(|f, v| quest::of_alias(f, v, "Alias Name"), "", What::Text(1))),
    At((276, 11, 77, 10), In(alias_flags, "Reserves Location", What::Bit(0))),
    At((367, 11, 47, 10), In(alias_flags, "Optional", What::Bit(1))),
    At((440, 11, 53, 10), In(alias_flags, "Stores Text", What::Bit(8))),
    At((16, 12, 36, 8), Text("Alias Name", Align::Min)),
    At((149, 25, 114, 12), In(|f, v| quest::of_alias(f, v, "Force Into Alias When Filled"), "", What::Value)),
    At((276, 26, 83, 10), In(alias_flags, "Allow Reuse in Quest", What::Bit(3))),
    At((367, 26, 65, 10), In(alias_flags, "Allow Reserved", What::Bit(9))),
    At((440, 26, 59, 10), In(alias_flags, "Allow Cleared", What::Bit(16))),
    At((46, 27, 96, 8), Text("Force Into Alias When Filled", Align::Max)),
    At((117, 49, 148, 12), In(|f, v| quest::fill_at(f, v, 0, &[0], ""), "NONE", What::Value)),
    At((21, 51, 87, 9), Own(quest::fill::<0>)),
    At((117, 66, 148, 12), In(|f, v| quest::fill_at(f, v, 1, &[0], ""), "NONE", What::Value)),
    At((320, 66, 148, 12), In(|f, v| quest::fill_at(f, v, 1, &[1], ""), "NONE", What::Value)),
    At((21, 68, 93, 9), Own(quest::fill::<1>)),
    At((278, 68, 36, 8), Text("Keyword", Align::Max)),
    At((117, 83, 148, 12), In(|f, v| quest::fill_at(f, v, 2, &[0], ""), "NONE", What::Value)),
    At((320, 83, 148, 12), Own(quest::external)),
    At((21, 85, 93, 9), Own(quest::fill::<2>)),
    At((281, 85, 33, 8), Text("Alias", Align::Max)),
    At((21, 103, 91, 9), Own(quest::fill::<3>)),
    At((117, 114, 148, 12), In(|f, v| quest::fill_at(f, v, 3, &[0], ""), "NONE", What::Value)),
    At((320, 114, 148, 12), In(|f, v| quest::fill_at(f, v, 3, &[1], ""), "NONE", What::Value)),
    At((42, 115, 70, 11), Own(quest::from_event)),
    At((278, 116, 36, 8), Text("Event Data", Align::Max)),
    At((189, 277, 50, 14), Press(Push::Ok)),
    At((273, 277, 50, 14), Press(Push::Cancel)),
    At((22, 138, 468, 120), In(quest::alias_conditions, "", What::Conds)),
];

static SCRIPTS_AT: [At; 1] = [At((7, 7, 233, 383), SCRIPTS)];

static VIEWS_AT: [At; 1] = [At((0, 0, 818, 420), Own(quest_tabs::views))];
static SCENES_AT: [At; 1] = [At((0, 0, 818, 420), Own(quest_tabs::scenes))];
#[rustfmt::skip]
static TALK_AT: [[At; 1]; 7] = [
    [At((0, 2, 816, 420), Own(quest_tabs::talk::<0>))],
    [At((0, 2, 816, 420), Own(quest_tabs::talk::<1>))],
    [At((0, 2, 816, 420), Own(quest_tabs::talk::<3>))],
    [At((0, 2, 816, 420), Own(quest_tabs::talk::<4>))],
    [At((0, 2, 816, 420), Own(quest_tabs::talk::<5>))],
    [At((0, 2, 816, 420), Own(quest_tabs::talk::<6>))],
    [At((0, 2, 816, 420), Own(quest_tabs::talk::<7>))],
];

/// In the order of the CK; the last one is of ours.
static PAGES: [Page; 15] = [
    Page { name: "Quest Data", cols: &[&[Place(&DATA)]] },
    Page { name: "Quest Stages", cols: &[&[Place(&STAGES_AT)]] },
    Page { name: "Quest Objectives", cols: &[&[Place(&OBJECTIVES_AT)]] },
    Page { name: "Quest Aliases", cols: &[&[Place(&ALIASES_AT)]] },
    Page { name: "Dialogue Views", cols: &[&[Place(&VIEWS_AT)]] },
    Page { name: "Player Dialogue", cols: &[&[Place(&TALK_AT[0])]] },
    Page { name: "Favor Dialogue", cols: &[&[Place(&TALK_AT[1])]] },
    Page { name: "Scenes", cols: &[&[Place(&SCENES_AT)]] },
    Page { name: "Combat", cols: &[&[Place(&TALK_AT[2])]] },
    Page { name: "Favors", cols: &[&[Place(&TALK_AT[3])]] },
    Page { name: "Detection", cols: &[&[Place(&TALK_AT[4])]] },
    Page { name: "Service", cols: &[&[Place(&TALK_AT[5])]] },
    Page { name: "Miscellaneous", cols: &[&[Place(&TALK_AT[6])]] },
    Page { name: "Scripts", cols: &[&[Place(&SCRIPTS_AT)]] },
    Page { name: "Story Manager", cols: &[&[CondsOf("Story Manager Conditions")]] },
];

#[rustfmt::skip]
static QUEST_AT: [At; 5] = [
    At((4, 4, 828, 444), Tabs(&PAGES)),
    At((8, 456, 50, 14), Press(Push::Ok)),
    At((64, 456, 50, 14), Press(Push::Cancel)),
    At((130, 458, 62, 11), Press(Push::All)),
    At((780, 456, 50, 14), Press(Push::Apply)),
];

pub static QUEST: Layout = Layout { sig: b"QUST", size: [836.0, 474.0], top: &[&[Place(&QUEST_AT)]], pages: &[] };
pub const REFERENCE_ALIAS: Dialog = Dialog { title: "Reference Alias", size: [717.0, 600.0], at: &Place(&REFERENCE_AT) };
pub const LOCATION_ALIAS: Dialog = Dialog { title: "Location Alias", size: [512.0, 295.0], at: &Place(&LOCATION_AT) };
