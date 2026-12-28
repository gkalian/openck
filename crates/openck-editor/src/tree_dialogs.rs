//! The windows of idle animations, of the nodes of the Story Manager and of the default objects at the places of the CK
//! (docs/ck/form-windows.md#анимации), in dialog units like those of [`crate::dialogs`].

use eframe::egui::Align;

use crate::layout::W::*;
use crate::layout::{At, Layout, Push, What};
use crate::{default_objects, idle, node};

#[rustfmt::skip]
static IDLE_AT: [At; 26] = [
    At((285, 144, 152, 37), Box("Looping Seconds")),
    At((251, 205, 334, 123), Box("Conditions")),
    At((7, 5, 235, 323), Own(idle::tree)),
    At((301, 18, 201, 12), Id),
    At((285, 20, 11, 10), Text("ID", Align::Max)),
    At((305, 47, 46, 11), Own(idle::flag::<1>)),
    At((372, 47, 44, 11), Own(idle::flag::<3>)),
    At((437, 47, 55, 11), Own(idle::flag::<2>)),
    At((321, 96, 181, 12), When(idle::single, &T(b"ENAM", "Anim Event", 1))),
    At((279, 98, 37, 10), Text("Anim Event", Align::Max)),
    At((458, 152, 44, 10), Text("Replay Delay", Align::Max)),
    At((335, 155, 37, 8), Text("Min", Align::Min)),
    At((389, 155, 39, 8), Text("Max", Align::Min)),
    At((291, 157, 40, 17), Own(idle::forever)),
    At((335, 165, 45, 12), Own(idle::seconds::<0>)),
    At((389, 165, 45, 12), Own(idle::seconds::<1>)),
    At((458, 165, 45, 12), F(b"DATA", "Replay Delay", "Replay Delay")),
    At((334, 333, 50, 14), Press(Push::Ok)),
    At((398, 333, 50, 14), Press(Push::Cancel)),
    At((61, 335, 52, 12), Own(idle::shift::<true>)),
    At((125, 335, 52, 12), Own(idle::shift::<false>)),
    At((260, 216, 317, 107), Conds),
    At((254, 74, 63, 10), Text("Behavior File", Align::Max)),
    At((321, 72, 181, 12), T(b"DNAM", "Behavior File", 1)),
    At((462, 333, 50, 14), Press(Push::Apply)),
    At((524, 335, 60, 11), Press(Push::All)),
];

#[rustfmt::skip]
static QUEST_NODE_AT: [At; 17] = [
    At((7, 0, 647, 144), Box("Node Properties")),
    At((165, 8, 478, 126), Box("Node Conditions")),
    At((39, 28, 115, 12), Own(node::id)),
    At((10, 30, 25, 10), Text("ID", Align::Min)),
    At((14, 44, 90, 12), When(node::node, &Own(node::count))),
    At((106, 43, 39, 12), When(node::counted, &V(b"MNAM", "Num quests to run"))),
    At((106, 71, 39, 12), When(node::quest, &In(node::hours, "", What::Value))),
    At((12, 73, 88, 10), Own(node::hours_label)),
    At((38, 104, 96, 10), When(node::node, &B(b"DNAM", "", 16, "Do all before repeating"))),
    At((38, 117, 96, 10), When(node::node, &B(b"DNAM", "", 17, "Shares Event"))),
    At((14, 58, 90, 12), When(node::node, &Own(node::limit))),
    At((105, 57, 39, 13), When(node::limited, &V(b"XNAM", "Max concurrent quests"))),
    At((35, 88, 44, 10), When(node::node, &One(b"DNAM", "", 1, 1, "Random"))),
    At((87, 88, 44, 10), When(node::node, &One(b"DNAM", "", 1, 0, "Stacked"))),
    At((38, 130, 106, 10), When(node::node, &B(b"DNAM", "", 1, "Warn if no child quest started"))),
    At((170, 18, 468, 113), Own(node::conditions)),
    At((580, 135, 60, 11), Press(Push::All)),
];

pub static QUEST_NODE: Layout = Layout { sig: b"SMQN", size: [661.0, 150.0], top: &[&[Place(&QUEST_NODE_AT)]], pages: &[] };

#[rustfmt::skip]
static BRANCH_NODE_AT: [At; 11] = [
    At((7, 0, 647, 144), Box("Node Properties")),
    At((165, 8, 478, 126), Box("Node Conditions")),
    At((39, 28, 115, 12), Own(node::id)),
    At((10, 30, 25, 10), Text("ID", Align::Min)),
    At((14, 58, 90, 12), When(node::node, &Own(node::limit))),
    At((105, 57, 39, 13), When(node::limited, &V(b"XNAM", "Max concurrent quests"))),
    At((35, 88, 44, 10), When(node::node, &One(b"DNAM", "", 1, 1, "Random"))),
    At((87, 88, 44, 10), When(node::node, &One(b"DNAM", "", 1, 0, "Stacked"))),
    At((38, 130, 106, 10), When(node::node, &B(b"DNAM", "", 1, "Warn if no child quest started"))),
    At((170, 18, 468, 113), Own(node::conditions)),
    At((580, 135, 60, 11), Press(Push::All)),
];

pub static BRANCH_NODE: Layout = Layout { sig: b"SMBN", size: [661.0, 150.0], top: &[&[Place(&BRANCH_NODE_AT)]], pages: &[] };

#[rustfmt::skip]
static EVENT_NODE_AT: [At; 11] = [
    At((7, 0, 647, 144), Box("Node Properties")),
    At((165, 8, 478, 126), Box("Node Conditions")),
    At((39, 28, 115, 12), Own(node::id)),
    At((10, 30, 25, 10), Text("ID", Align::Min)),
    At((14, 58, 90, 12), When(node::node, &Own(node::limit))),
    At((105, 57, 39, 13), When(node::limited, &V(b"XNAM", "Max concurrent quests"))),
    At((35, 88, 44, 10), When(node::node, &One(b"DNAM", "", 1, 1, "Random"))),
    At((87, 88, 44, 10), When(node::node, &One(b"DNAM", "", 1, 0, "Stacked"))),
    At((38, 130, 106, 10), When(node::node, &B(b"DNAM", "", 1, "Warn if no child quest started"))),
    At((170, 18, 468, 113), Own(node::conditions)),
    At((580, 135, 60, 11), Press(Push::All)),
];

pub static EVENT_NODE: Layout = Layout { sig: b"SMEN", size: [661.0, 150.0], top: &[&[Place(&EVENT_NODE_AT)]], pages: &[] };

#[rustfmt::skip]
static DEFAULTS_AT: [At; 8] = [
    At((84, 4, 82, 12), Own(default_objects::filter)),
    At((43, 6, 38, 10), Text("Type Filter", Align::Min)),
    At((7, 22, 211, 125), Own(default_objects::list)),
    At((228, 74, 128, 12), Own(default_objects::object)),
    At((157, 156, 50, 14), Press(Push::Cancel)),
    At((101, 156, 50, 14), Press(Push::Ok)),
    At((213, 156, 50, 14), Press(Push::Apply)),
    At((7, 158, 60, 11), Press(Push::All)),
];

pub static IDLE: Layout = Layout { sig: b"IDLE", size: [596.0, 351.0], top: &[&[Place(&IDLE_AT)]], pages: &[] };
pub static DEFAULTS: Layout = Layout { sig: b"DOBJ", size: [363.0, 178.0], top: &[&[Place(&DEFAULTS_AT)]], pages: &[] };
