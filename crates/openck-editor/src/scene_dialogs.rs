//! The window of a scene and its dialogs at the places of the CK (docs/ck/form-windows.md#сцена), in dialog units like
//! those of [`crate::dialogs`].

use eframe::egui::Align;

use crate::items::SCRIPTS;
use crate::layout::W::*;
use crate::layout::{At, Dialog, Layout, Push, What};
use crate::scene;

#[rustfmt::skip]
static SCENE_AT: [At; 17] = [
    At((9, 9, 126, 404), Own(crate::scene_list::scenes)),
    At((473, 12, 53, 17), B(b"FNAM", "", 0, "Begin on quest start")),
    At((538, 13, 52, 17), B(b"FNAM", "", 1, "Stop quest on end")),
    At((168, 14, 103, 12), Id),
    At((357, 14, 103, 13), Own(scene::edit_behavior)),
    At((690, 14, 103, 13), Own(scene::edit_flags)),
    At((290, 15, 58, 13), Own(scene::edit_data)),
    At((155, 16, 10, 10), Text("ID", Align::Min)),
    At((595, 16, 87, 11), B(b"FNAM", "", 4, "Interruptible")),
    At((152, 37, 644, 352), Own(scene::board)),
    At((486, 390, 58, 14), B(b"FNAM", "", 2, "Show all text")),
    At((449, 391, 12, 13), Own(scene::zoom_in)),
    At((467, 391, 12, 13), Own(scene::zoom_out)),
    At((640, 398, 50, 14), Press(Push::Ok)),
    At((694, 398, 50, 14), Press(Push::Cancel)),
    At((748, 398, 50, 14), Press(Push::Apply)),
    At((152, 400, 60, 11), Press(Push::All)),
];

#[rustfmt::skip]
static PHASE_AT: [At; 10] = [
    At((33, 7, 255, 12), In(scene::phase_name, "Name", What::Text(1))),
    At((7, 8, 20, 10), Text("Name", Align::Min)),
    At((7, 23, 525, 293), Own(scene::phase_tabs)),
    At((13, 36, 132, 13), Own(|ui, _, f, v| scene::phase_end(ui, f, v, false))),
    At((173, 46, 223, 16), Own(scene::phase_about)),
    At((13, 47, 70, 13), Own(|ui, _, f, v| scene::phase_end(ui, f, v, true))),
    At((15, 205, 507, 103), Own(scene::phase_code)),
    At((480, 321, 50, 14), Press(Push::Cancel)),
    At((423, 322, 50, 14), Press(Push::Ok)),
    At((15, 72, 507, 130), Own(scene::phase_list)),
];

#[rustfmt::skip]
static DATA_AT: [At; 8] = [
    At((232, 7, 234, 224), SCRIPTS),
    At((7, 9, 21, 8), Text("Begin:", Align::Min)),
    At((7, 21, 207, 95), Own(scene::begin)),
    At((7, 124, 16, 8), Text("End:", Align::Min)),
    At((7, 136, 207, 95), Own(scene::end)),
    At((7, 241, 87, 11), B(b"FNAM", "", 3, "Repeat while true")),
    At((426, 372, 50, 14), Press(Push::Ok)),
    At((9, 268, 462, 100), When(scene::repeats, &Conds)),
];

#[rustfmt::skip]
static DIALOGUE_AT: [At; 29] = [
    At((7, 253, 15, 15), Own(scene::said_up)),
    At((25, 253, 15, 15), Own(scene::said_down)),
    At((16, 23, 135, 45), Box("")),
    At((156, 23, 150, 45), Box("Headtracking")),
    At((33, 7, 255, 12), In(scene::action_name, "Name", What::Text(1))),
    At((7, 8, 20, 10), Text("Name", Align::Min)),
    At((25, 23, 44, 10), In(scene::action_flags, "Looping", What::Bit(16))),
    At((229, 33, 72, 10), In(scene::action_flags, "Headtrack Player", What::Bit(17))),
    At((347, 33, 88, 12), Own(scene::actor)),
    At((159, 34, 63, 10), In(scene::action_flags, "Face Target", What::Bit(15))),
    At((326, 34, 19, 11), Text("Actor", Align::Min)),
    At((37, 41, 41, 12), When(scene::looping, &In(scene::least, "Min", What::Value))),
    At((101, 42, 43, 12), When(scene::looping, &In(scene::most, "Max", What::Value))),
    At((22, 43, 14, 10), Text("Min", Align::Min)),
    At((85, 43, 16, 10), Text("Max", Align::Min)),
    At((223, 47, 73, 12), When(scene::not_player, &Own(scene::target))),
    At((160, 50, 58, 8), Text("Headtrack Target", Align::Min)),
    At((347, 51, 88, 12), Own(scene::first_phase)),
    At((325, 54, 19, 11), Text("Start", Align::Min)),
    At((347, 74, 88, 12), Own(scene::last_phase)),
    At((324, 77, 19, 11), Text("End", Align::Min)),
    At((15, 73, 87, 14), Own(scene::all_before)),
    At((71, 91, 88, 12), In(scene::emotion, "Emotion Type", What::Value)),
    At((226, 92, 43, 12), In(scene::emotion_value, "Emotion Value", What::Value)),
    At((167, 93, 51, 8), Text("Emotion Value", Align::Max)),
    At((19, 94, 48, 10), Text("Emotion Type", Align::Max)),
    At((7, 116, 540, 134), Own(scene::said)),
    At((471, 260, 50, 14), Press(Push::Ok)),
    At((417, 260, 50, 14), Press(Push::Cancel)),
];

#[rustfmt::skip]
static TIMER_AT: [At; 13] = [
    At((7, 54, 328, 91), Own(scene::timer_code)),
    At((43, 7, 245, 12), In(scene::action_name, "Name", What::Text(1))),
    At((7, 8, 20, 10), Text("Name", Align::Min)),
    At((380, 21, 88, 12), Own(scene::actor)),
    At((43, 23, 59, 12), In(scene::seconds, "Seconds", What::Value)),
    At((7, 24, 32, 10), Text("Seconds", Align::Min)),
    At((353, 24, 19, 11), Text("Actor", Align::Min)),
    At((380, 38, 88, 12), Own(scene::first_phase)),
    At((354, 40, 19, 11), Text("Start", Align::Min)),
    At((380, 55, 88, 12), Own(scene::last_phase)),
    At((357, 57, 19, 11), Text("End", Align::Min)),
    At((362, 151, 50, 14), Press(Push::Ok)),
    At((418, 151, 50, 14), Press(Push::Cancel)),
];

#[rustfmt::skip]
static PACKAGE_AT: [At; 13] = [
    At((33, 7, 255, 12), In(scene::action_name, "Name", What::Text(1))),
    At((7, 8, 20, 10), Text("Name", Align::Min)),
    At((380, 21, 88, 12), Own(scene::actor)),
    At((353, 24, 19, 11), Text("Actor", Align::Min)),
    At((380, 38, 88, 12), Own(scene::first_phase)),
    At((354, 40, 19, 11), Text("Start", Align::Min)),
    At((380, 55, 88, 12), Own(scene::last_phase)),
    At((357, 57, 19, 11), Text("End", Align::Min)),
    At((7, 76, 540, 168), In(scene::packs, "", What::List(&scene::PACKAGES))),
    At((7, 250, 15, 15), Own(scene::package_up)),
    At((25, 250, 15, 15), Own(scene::package_down)),
    At((471, 260, 50, 14), Press(Push::Ok)),
    At((417, 260, 50, 14), Press(Push::Cancel)),
];

#[rustfmt::skip]
static BEHAVIOR_AT: [At; 11] = [
    At((451, 14, 34, 8), Own(|ui, _, f, v| scene::set_all_tick(ui, f, v, 3))),
    At((115, 15, 34, 8), Own(|ui, _, f, v| scene::set_all_tick(ui, f, v, 0))),
    At((208, 15, 34, 8), Own(|ui, _, f, v| scene::set_all_tick(ui, f, v, 1))),
    At((361, 15, 34, 8), Own(|ui, _, f, v| scene::set_all_tick(ui, f, v, 2))),
    At((425, 25, 76, 12), Own(|ui, _, f, v| scene::set_all_value(ui, f, v, 3))),
    At((90, 26, 76, 12), Own(|ui, _, f, v| scene::set_all_value(ui, f, v, 0))),
    At((181, 26, 76, 12), Own(|ui, _, f, v| scene::set_all_value(ui, f, v, 1))),
    At((333, 26, 76, 12), Own(|ui, _, f, v| scene::set_all_value(ui, f, v, 2))),
    At((7, 49, 575, 266), Own(scene::behavior)),
    At((531, 321, 50, 14), Press(Push::Cancel)),
    At((466, 322, 50, 14), Press(Push::Ok)),
];

#[rustfmt::skip]
static FLAGS_AT: [At; 3] = [
    At((7, 7, 320, 200), Own(scene::flags)),
    At((221, 214, 50, 14), Press(Push::Ok)),
    At((277, 214, 50, 14), Press(Push::Cancel)),
];

/// What the tab Scenes of a quest shows: the window without its own buttons.
pub fn on_tab() -> &'static [At] {
    &SCENE_AT[..13]
}

pub static SCEN: Layout = Layout { sig: b"SCEN", size: [807.0, 418.0], top: &[&[Place(&SCENE_AT)]], pages: &[] };
pub const PHASE: Dialog = Dialog { title: "Phase", size: [539.0, 342.0], at: &Place(&PHASE_AT) };
pub const DATA: Dialog = Dialog { title: "Scene Data", size: [483.0, 395.0], at: &Place(&DATA_AT) };
pub const DIALOGUE: Dialog = Dialog { title: "Dialogue Scene Action", size: [554.0, 281.0], at: &Place(&DIALOGUE_AT) };
pub const TIMER: Dialog = Dialog { title: "Timer Scene Action", size: [475.0, 172.0], at: &Place(&TIMER_AT) };
pub const PACKAGE: Dialog = Dialog { title: "Package Scene Action", size: [554.0, 281.0], at: &Place(&PACKAGE_AT) };
pub const BEHAVIOR: Dialog = Dialog { title: "Actor Behavior", size: [595.0, 343.0], at: &Place(&BEHAVIOR_AT) };
pub const ACTOR_FLAGS: Dialog = Dialog { title: "Actor Flags", size: [334.0, 235.0], at: &Place(&FLAGS_AT) };
