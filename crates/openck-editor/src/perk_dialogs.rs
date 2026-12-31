//! The window of a perk and the dialog Perk Entry at the places of the CK (docs/ck/form-windows.md#перк), in dialog units
//! like those of [`crate::dialogs`].

use eframe::egui::Align;

use crate::items::SCRIPTS;
use crate::layout::W::*;
use crate::layout::{At, Dialog, Layout, Push, W, What};
use crate::perk;

/// The controls of the functions by their numbers, from the left upper corner of the place under `Function Data`.
pub static PARAMETERS: [W; 16] = [
    Place(&[]),
    Place(&[
        At((0, 19, 27, 9), Text("Value =", Align::Min)),
        At((29, 17, 27, 12), In(perk::value, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 52, 9), Text("Value = Value +", Align::Min)),
        At((53, 17, 27, 12), In(perk::value, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 52, 9), Text("Value = Value *", Align::Min)),
        At((53, 17, 27, 12), In(perk::value, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 72, 9), Text("Value = Value + rand(", Align::Min)),
        At((73, 17, 27, 12), In(perk::first, "", What::Value)),
        At((103, 19, 3, 9), Text(",", Align::Min)),
        At((107, 17, 27, 12), In(perk::second, "", What::Value)),
        At((138, 19, 6, 9), Text(")", Align::Min)),
    ]),
    Place(&[
        At((0, 19, 52, 9), Text("Value = Value +", Align::Min)),
        At((53, 17, 93, 12), Own(perk::actor_value)),
        At((153, 19, 13, 9), Text("*", Align::Min)),
        At((173, 17, 27, 12), In(perk::mult, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 120, 9), Text("Value = Abs( Value )", Align::Min)),
    ]),
    Place(&[
        At((0, 19, 120, 9), Text("Value = -Abs( Value )", Align::Min)),
    ]),
    Place(&[
        At((0, 19, 59, 9), Text("Add Leveled List:", Align::Min)),
        At((60, 17, 93, 12), In(perk::value, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 45, 9), Text("Button Label", Align::Min)),
        At((47, 17, 50, 12), In(perk::button_label, "", What::Text(1))),
        At((0, 35, 93, 9), Text("Start Script", Align::Min)),
        At((100, 17, 127, 12), In(perk::script, "Run Immediately", What::Bit(0))),
        At((100, 33, 127, 12), In(perk::script, "Replace Default", What::Bit(1))),
        At((0, 50, 59, 9), Text("Apply Spell:", Align::Min)),
        At((60, 48, 93, 12), Own(perk::spell)),
        At((0, 63, 227, 98), Own(perk::code)),
    ]),
    Place(&[
        At((0, 19, 59, 9), Text("Select Spell:", Align::Min)),
        At((60, 17, 93, 12), In(perk::value, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 59, 9), Text("Enter Text:", Align::Min)),
        At((60, 17, 53, 12), In(perk::value, "", What::Text(1))),
    ]),
    Place(&[
        At((0, 19, 52, 9), Text("Value =", Align::Min)),
        At((53, 17, 93, 12), Own(perk::actor_value)),
        At((153, 19, 13, 9), Text("*", Align::Min)),
        At((173, 17, 27, 12), In(perk::mult, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 52, 9), Text("Value = Value *", Align::Min)),
        At((53, 17, 93, 12), Own(perk::actor_value)),
        At((153, 19, 13, 9), Text("*", Align::Min)),
        At((173, 17, 27, 12), In(perk::mult, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 52, 9), Text("Value *= 1 +", Align::Min)),
        At((53, 17, 93, 12), Own(perk::actor_value)),
        At((153, 19, 13, 9), Text("*", Align::Min)),
        At((173, 17, 27, 12), In(perk::mult, "", What::Value)),
    ]),
    Place(&[
        At((0, 19, 27, 9), Text("Text =", Align::Min)),
        At((29, 17, 133, 12), In(perk::value, "", What::Text(1))),
    ]),
];

#[rustfmt::skip]
static PERK_AT: [At; 29] = [
    At((28, 15, 138, 12), Id),
    At((231, 15, 58, 11), Text("Perk icon", Align::Min)),
    At((355, 15, 32, 32), Picture(b"ICON")),
    At((4, 17, 20, 10), Text("ID", Align::Max)),
    At((194, 28, 111, 12), Icon(b"ICON", "Perk icon")),
    At((311, 28, 27, 13), Browse(b"ICON")),
    At((28, 30, 139, 12), T(b"FULL", "Name", 1)),
    At((4, 32, 20, 10), Text("Name", Align::Max)),
    At((51, 45, 31, 10), B(b"DATA", "Trait", 0, "Trait")),
    At((115, 54, 70, 8), Text("Perk Description", Align::Min)),
    At((51, 55, 43, 10), B(b"DATA", "Playable", 0, "Playable")),
    At((113, 64, 275, 46), T(b"DESC", "Perk Description", 5)),
    At((51, 65, 38, 10), B(b"DATA", "Hidden", 0, "Hidden")),
    At((51, 76, 40, 14), F(b"DATA", "Level", "Level")),
    At((29, 79, 18, 8), Text("Level", Align::Min)),
    At((399, 82, 32, 8), Text("Next Perk", Align::Min)),
    At((399, 94, 71, 12), V(b"NNAM", "Next Perk")),
    At((51, 95, 40, 14), F(b"DATA", "Num Ranks", "Num Ranks")),
    At((11, 97, 36, 8), Text("Num Ranks", Align::Min)),
    At((10, 114, 48, 8), Text("Conditions", Align::Min)),
    At((10, 237, 39, 8), Text("Perk Entries", Align::Min)),
    At((309, 237, 52, 8), Text("Papyrus Scripts:", Align::Min)),
    At((7, 248, 293, 122), Grid(&perk::ENTRIES)),
    At((307, 248, 163, 122), SCRIPTS),
    At((186, 380, 50, 14), Press(Push::Ok)),
    At((241, 380, 50, 14), Press(Push::Cancel)),
    At((8, 124, 462, 110), Conds),
    At((7, 382, 60, 11), Press(Push::All)),
    At((297, 380, 50, 14), Press(Push::Apply)),
];

#[rustfmt::skip]
static ENTRY_AT: [At; 22] = [
    At((7, 26, 261, 32), Box("")),
    At((276, 26, 199, 32), Box("")),
    At((481, 26, 238, 175), Box("")),
    At((165, 6, 96, 14), In(perk::priority, "Priority", What::Value)),
    At((41, 7, 84, 12), Own(perk::rank)),
    At((18, 9, 17, 8), Text("Rank", Align::Min)),
    At((136, 9, 24, 8), Text("Priority", Align::Min)),
    At((12, 25, 35, 10), Own(|ui, _, f, v| perk::kind_of(ui, f, v, 0))),
    At((281, 25, 35, 10), Own(|ui, _, f, v| perk::kind_of(ui, f, v, 1))),
    At((486, 26, 51, 10), Own(|ui, _, f, v| perk::kind_of(ui, f, v, 2))),
    At((165, 38, 96, 14), In(perk::stage, "Stage", What::Value)),
    At((15, 39, 110, 12), In(perk::quest, "Quest", What::Value)),
    At((283, 39, 184, 12), In(perk::ability, "Ability", What::Value)),
    At((138, 41, 20, 8), Text("Stage", Align::Min)),
    At((489, 41, 84, 12), Own(perk::entry_point)),
    At((614, 41, 96, 12), Own(perk::functions)),
    At((580, 43, 28, 8), Text("Function", Align::Min)),
    At((487, 45, 230, 156), Own(perk::parameters)),
    At((9, 63, 55, 11), Text("Conditions", Align::Min)),
    At((7, 74, 470, 128), Own(perk::conditions)),
    At((309, 209, 50, 14), Press(Push::Ok)),
    At((365, 209, 50, 14), Press(Push::Cancel)),
];

pub static PERK: Layout = Layout { sig: b"PERK", size: [478.0, 397.0], top: &[&[Place(&PERK_AT)]], pages: &[] };
pub const ENTRY: Dialog = Dialog { title: "Perk Entry", size: [726.0, 230.0], at: &Place(&ENTRY_AT) };
