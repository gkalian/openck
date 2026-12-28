//! The windows of sound and music at the places of the CK (docs/ck/form-windows.md#эффекты-и-звук), in dialog units like
//! those of [`crate::dialogs`].

use eframe::egui::Align;

use crate::knobs;
use crate::layout::W::*;
use crate::layout::{At, Layout, Push, What};

#[rustfmt::skip]
static MARKER_AT: [At; 8] = [
    At((28, 7, 161, 12), Id),
    At((8, 9, 12, 10), Text("ID", Align::Max)),
    At((28, 29, 162, 12), V(b"SDSC", "Sound Descriptor")),
    At((22, 57, 50, 14), Press(Push::Ok)),
    At((102, 57, 50, 14), Press(Push::Cancel)),
    At((7, 79, 60, 11), Press(Push::All)),
    At((82, 77, 50, 14), Own(crate::sound::play_button)),
    At((147, 77, 50, 14), Press(Push::Apply)),
];

#[rustfmt::skip]
static CATEGORY_AT: [At; 17] = [
    At((57, 7, 142, 12), Id),
    At((28, 9, 25, 10), Text("ID", Align::Max)),
    At((28, 24, 25, 10), Text("Name", Align::Max)),
    At((57, 24, 142, 12), T(b"FULL", "Name", 1)),
    At((220, 7, 80, 14), Own(crate::categorize::sounds)),
    At((220, 23, 80, 14), Own(crate::categorize::categories)),
    At((57, 46, 142, 12), V(b"PNAM", "Parent")),
    At((258, 60, 40, 14), Own(|ui, _, f, v| knobs::share(ui, f, v, b"VNAM"))),
    At((179, 63, 75, 8), Text("Static Volume Multiplier:", Align::Min)),
    At((7, 67, 92, 10), B(b"FNAM", "", 0, "Mute When Submerged")),
    At((7, 78, 98, 10), B(b"FNAM", "", 1, "Should Appear on Menu")),
    At((77, 91, 40, 14), When(knobs::in_menu, &Own(|ui, _, f, v| knobs::share(ui, f, v, b"UNAM")))),
    At((8, 93, 62, 8), Text("Default Menu Value:", Align::Min)),
    At((17, 109, 50, 14), Press(Push::Ok)),
    At((71, 109, 50, 14), Press(Push::Cancel)),
    At((180, 98, 60, 11), Press(Push::All)),
    At((127, 96, 50, 14), Press(Push::Apply)),
];

#[rustfmt::skip]
static OUTPUT_AT: [At; 51] = [
    At((6, 51, 299, 125), Box("")),
    At((30, 227, 253, 117), Box("Curve")),
    At((37, 7, 148, 12), Id),
    At((205, 7, 51, 10), One(b"MNAM", "", -1, 0, "Uses HRTF")),
    At((6, 9, 25, 10), Text("ID", Align::Max)),
    At((205, 18, 93, 10), One(b"MNAM", "", -1, 1, "Defined Speaker Output")),
    At((114, 25, 12, 12), When(knobs::has_speakers, &Own(knobs::sources))),
    At((25, 26, 76, 8), Text("Source Input Channels:", Align::Min)),
    At((57, 40, 12, 12), When(knobs::has_speakers, &Own(knobs::input))),
    At((6, 41, 50, 8), Text("Input Channel:", Align::Min)),
    At((68, 58, 21, 8), Text("L", Align::Center)),
    At((146, 58, 21, 8), Text("C", Align::Center)),
    At((225, 58, 21, 8), Text("R", Align::Center)),
    At((62, 68, 33, 14), When(knobs::has_speakers, &In(|f, v| knobs::output(f, v, 0), "", What::Value))),
    At((140, 68, 33, 14), When(knobs::has_speakers, &In(|f, v| knobs::output(f, v, 2), "", What::Value))),
    At((219, 68, 33, 14), When(knobs::has_speakers, &In(|f, v| knobs::output(f, v, 1), "", What::Value))),
    At((67, 92, 21, 8), Text("RL", Align::Center)),
    At((224, 92, 21, 8), Text("RR", Align::Center)),
    At((61, 102, 33, 14), When(knobs::has_speakers, &In(|f, v| knobs::output(f, v, 4), "", What::Value))),
    At((218, 102, 33, 14), When(knobs::has_speakers, &In(|f, v| knobs::output(f, v, 5), "", What::Value))),
    At((67, 126, 21, 8), Text("BL", Align::Center)),
    At((224, 126, 21, 8), Text("BR", Align::Center)),
    At((61, 136, 33, 14), When(knobs::has_speakers, &In(|f, v| knobs::output(f, v, 6), "", What::Value))),
    At((218, 136, 33, 14), When(knobs::has_speakers, &In(|f, v| knobs::output(f, v, 7), "", What::Value))),
    At((145, 146, 21, 8), Text("LFE", Align::Center)),
    At((139, 156, 33, 14), When(knobs::has_speakers, &In(|f, v| knobs::output(f, v, 3), "", What::Value))),
    At((25, 181, 127, 10), B(b"NAM1", "Flags", 0, "Attenuates With Distance")),
    At((73, 195, 161, 15), When(knobs::attenuates, &Track(b"ANAM", "Min Distance", 0.0, 1024.0))),
    At((236, 195, 47, 14), When(knobs::attenuates, &F(b"ANAM", "Min Distance", "Min Distance"))),
    At((31, 198, 44, 8), Text("Min Distance:", Align::Min)),
    At((73, 214, 161, 15), When(knobs::attenuates, &Track(b"ANAM", "Max Distance", 0.0, 40960.0))),
    At((236, 214, 47, 14), When(knobs::attenuates, &F(b"ANAM", "Max Distance", "Max Distance"))),
    At((31, 217, 46, 8), Text("Max Distance:", Align::Min)),
    At((211, 238, 47, 14), When(knobs::attenuates, &F(b"ANAM", "Curve>0", ""))),
    At((48, 239, 161, 15), When(knobs::attenuates, &Track(b"ANAM", "Curve>0", 0.0, 100.0))),
    At((48, 259, 161, 15), When(knobs::attenuates, &Track(b"ANAM", "Curve>1", 0.0, 100.0))),
    At((211, 259, 47, 14), When(knobs::attenuates, &F(b"ANAM", "Curve>1", ""))),
    At((48, 279, 161, 15), When(knobs::attenuates, &Track(b"ANAM", "Curve>2", 0.0, 100.0))),
    At((211, 280, 47, 14), When(knobs::attenuates, &F(b"ANAM", "Curve>2", ""))),
    At((48, 299, 161, 15), When(knobs::attenuates, &Track(b"ANAM", "Curve>3", 0.0, 100.0))),
    At((211, 302, 47, 14), When(knobs::attenuates, &F(b"ANAM", "Curve>3", ""))),
    At((48, 319, 161, 15), When(knobs::attenuates, &Track(b"ANAM", "Curve>4", 0.0, 100.0))),
    At((211, 324, 47, 14), When(knobs::attenuates, &F(b"ANAM", "Curve>4", ""))),
    At((73, 351, 161, 15), Own(|ui, _, f, v| knobs::REVERB_SEND.slide(ui, f, v))),
    At((236, 351, 47, 14), Own(|ui, _, f, v| knobs::REVERB_SEND.number(ui, f, v))),
    At((21, 354, 54, 8), Text("Reverb Send %:", Align::Min)),
    At((21, 371, 106, 10), B(b"NAM1", "Flags", 1, "Allows Rumble")),
    At((205, 376, 50, 14), Press(Push::Ok)),
    At((255, 376, 50, 14), Press(Push::Cancel)),
    At((7, 397, 60, 11), Press(Push::All)),
    At((130, 376, 50, 14), Press(Push::Apply)),
];

#[rustfmt::skip]
static REVERB_AT: [At; 44] = [
    At((182, 3, 70, 8), Text("Presets:", Align::Min)),
    At((24, 11, 145, 12), Id),
    At((180, 11, 131, 12), Own(knobs::presets)),
    At((3, 13, 15, 10), Text("ID", Align::Max)),
    At((84, 43, 161, 15), Own(|ui, _, f, v| knobs::REVERB[0].slide(ui, f, v))),
    At((249, 43, 47, 14), Own(|ui, _, f, v| knobs::REVERB[0].number(ui, f, v))),
    At((4, 46, 74, 8), Text("Reverb Amp:", Align::Max)),
    At((84, 63, 161, 15), Own(|ui, _, f, v| knobs::REVERB[1].slide(ui, f, v))),
    At((249, 63, 47, 14), Own(|ui, _, f, v| knobs::REVERB[1].number(ui, f, v))),
    At((4, 66, 74, 8), Text("Decay Time(ms):", Align::Max)),
    At((84, 83, 161, 15), Own(|ui, _, f, v| knobs::REVERB[2].slide(ui, f, v))),
    At((249, 83, 47, 14), Own(|ui, _, f, v| knobs::REVERB[2].number(ui, f, v))),
    At((4, 86, 74, 8), Text("Reverb Delay (ms):", Align::Max)),
    At((83, 103, 161, 15), Own(|ui, _, f, v| knobs::REVERB[3].slide(ui, f, v))),
    At((249, 103, 47, 14), Own(|ui, _, f, v| knobs::REVERB[3].number(ui, f, v))),
    At((3, 106, 74, 8), Text("Room Filter:", Align::Max)),
    At((83, 123, 161, 15), Own(|ui, _, f, v| knobs::REVERB[4].slide(ui, f, v))),
    At((249, 123, 47, 14), Own(|ui, _, f, v| knobs::REVERB[4].number(ui, f, v))),
    At((3, 126, 74, 8), Text("Room HF Filter:", Align::Max)),
    At((84, 143, 161, 15), Own(|ui, _, f, v| knobs::REVERB[5].slide(ui, f, v))),
    At((249, 143, 47, 14), Own(|ui, _, f, v| knobs::REVERB[5].number(ui, f, v))),
    At((4, 146, 74, 8), Text("HF Reference (Hz):", Align::Max)),
    At((84, 163, 161, 15), Own(|ui, _, f, v| knobs::REVERB[6].slide(ui, f, v))),
    At((249, 163, 47, 14), Own(|ui, _, f, v| knobs::REVERB[6].number(ui, f, v))),
    At((4, 166, 74, 8), Text("Decay HF Ratio:", Align::Max)),
    At((84, 183, 161, 15), Own(|ui, _, f, v| knobs::REVERB[7].slide(ui, f, v))),
    At((249, 183, 47, 14), Own(|ui, _, f, v| knobs::REVERB[7].number(ui, f, v))),
    At((4, 186, 74, 8), Text("Reflections:", Align::Max)),
    At((84, 203, 161, 15), Own(|ui, _, f, v| knobs::REVERB[8].slide(ui, f, v))),
    At((249, 203, 47, 14), Own(|ui, _, f, v| knobs::REVERB[8].number(ui, f, v))),
    At((4, 206, 74, 8), Text("Reflect Delay (ms):", Align::Max)),
    At((84, 223, 161, 15), Own(|ui, _, f, v| knobs::REVERB[9].slide(ui, f, v))),
    At((249, 223, 47, 14), Own(|ui, _, f, v| knobs::REVERB[9].number(ui, f, v))),
    At((4, 226, 74, 8), Text("Diffusion %:", Align::Max)),
    At((84, 243, 161, 15), Own(|ui, _, f, v| knobs::REVERB[10].slide(ui, f, v))),
    At((249, 243, 47, 14), Own(|ui, _, f, v| knobs::REVERB[10].number(ui, f, v))),
    At((4, 246, 74, 8), Text("Density %:", Align::Max)),
    At((29, 269, 155, 13), Own(crate::reverb::test_button)),
    At((185, 269, 28, 13), Own(crate::reverb::play_button)),
    At((214, 269, 28, 13), Own(crate::reverb::stop_button)),
    At((31, 300, 50, 14), Press(Push::Ok)),
    At((178, 300, 50, 14), Press(Push::Cancel)),
    At((84, 302, 60, 11), Press(Push::All)),
    At((234, 300, 50, 14), Press(Push::Apply)),
];

#[rustfmt::skip]
static ACOUSTIC_AT: [At; 12] = [
    At((27, 7, 161, 12), Id),
    At((7, 9, 12, 10), Text("ID", Align::Max)),
    At((73, 32, 87, 12), V(b"BNAM", "Environment Type (reverb)")),
    At((15, 34, 55, 9), Text("Enviroment type", Align::Min)),
    At((15, 53, 83, 17), Text("Use Sounds From Region: (Interiors Only)", Align::Min)),
    At((104, 55, 90, 12), V(b"RDAT", "Use Sound from Region (Interiors Only)")),
    At((73, 78, 132, 17), Sound(b"SNAM", "Ambient Sound")),
    At((15, 83, 57, 8), Text("Looping Sound:", Align::Min)),
    At((109, 154, 50, 14), Press(Push::Ok)),
    At((163, 154, 50, 14), Press(Push::Cancel)),
    At((7, 175, 60, 11), Press(Push::All)),
    At((7, 154, 50, 14), Press(Push::Apply)),
];

#[rustfmt::skip]
static MUSIC_AT: [At; 22] = [
    At((28, 7, 255, 12), Id),
    At((8, 9, 12, 10), Text("ID", Align::Max)),
    At((200, 24, 69, 10), B(b"FNAM", "", 1, "Abrupt Transition")),
    At((16, 28, 27, 8), Text("Priority:", Align::Min)),
    At((200, 36, 79, 10), B(b"FNAM", "", 0, "Plays One Selection")),
    At((13, 38, 24, 51), Own(knobs::priority)),
    At((39, 44, 40, 14), F(b"PNAM", "Priority", "Priority")),
    At((200, 48, 57, 10), B(b"FNAM", "", 2, "Cycle Tracks")),
    At((149, 49, 40, 14), V(b"WNAM", "Fade Duration")),
    At((99, 52, 48, 8), Text("Fade Duration:", Align::Min)),
    At((200, 60, 83, 10), When(knobs::cycles, &B(b"FNAM", "", 3, "Maintain Track Order"))),
    At((149, 66, 40, 14), When(knobs::ducks, &Own(|ui, _, f, v| knobs::DUCKING.number(ui, f, v)))),
    At((103, 69, 44, 8), Text("Ducking (dB):", Align::Min)),
    At((200, 72, 82, 10), B(b"FNAM", "", 5, "Ducks Current Track")),
    At((200, 84, 63, 10), B(b"FNAM", "", 6, "Doesn't Queue")),
    At((10, 97, 273, 103), Ids(b"TNAM", "Tracks")),
    At((10, 204, 15, 15), Move(b"TNAM", "Tracks", true)),
    At((29, 204, 15, 15), Move(b"TNAM", "Tracks", false)),
    At((153, 206, 50, 14), Press(Push::Ok)),
    At((233, 206, 50, 14), Press(Push::Cancel)),
    At((7, 234, 60, 11), Press(Push::All)),
    At((47, 206, 50, 14), Press(Push::Apply)),
];

#[rustfmt::skip]
static FOOTSTEP_AT: [At; 10] = [
    At((43, 15, 121, 12), Id),
    At((18, 16, 18, 10), Text("ID", Align::Max)),
    At((43, 39, 121, 14), T(b"ANAM", "Tag", 1)),
    At((23, 42, 13, 8), Text("Tag", Align::Min)),
    At((16, 62, 24, 19), Text("Impact Set", Align::Max)),
    At((43, 65, 121, 12), V(b"DATA", "Impact Data Set")),
    At((42, 98, 50, 14), Press(Push::Ok)),
    At((117, 98, 50, 14), Press(Push::Cancel)),
    At((7, 120, 60, 11), Press(Push::All)),
    At((147, 118, 50, 14), Press(Push::Apply)),
];

#[rustfmt::skip]
static FOOTSTEP_SET_AT: [At; 10] = [
    At((28, 10, 263, 13), Id),
    At((11, 12, 13, 10), Text("ID", Align::Max)),
    At((28, 29, 60, 8), Text("Movement States:", Align::Min)),
    At((28, 40, 263, 12), Own(knobs::movement_state)),
    At((28, 56, 36, 8), Text("Footsteps:", Align::Min)),
    At((28, 67, 263, 79), Own(knobs::footsteps)),
    At((99, 154, 50, 14), Press(Push::Ok)),
    At((177, 154, 50, 14), Press(Push::Cancel)),
    At((7, 156, 60, 11), Press(Push::All)),
    At((233, 154, 50, 14), Press(Push::Apply)),
];

pub static MARKER: Layout = Layout { sig: b"SOUN", size: [204.0, 96.0], top: &[&[Place(&MARKER_AT)]], pages: &[] };
pub static CATEGORY: Layout = Layout { sig: b"SNCT", size: [316.0, 130.0], top: &[&[Place(&CATEGORY_AT)]], pages: &[] };
pub static OUTPUT: Layout = Layout { sig: b"SOPM", size: [312.0, 412.0], top: &[&[Place(&OUTPUT_AT)]], pages: &[] };
pub static REVERB: Layout = Layout { sig: b"REVB", size: [322.0, 322.0], top: &[&[Place(&REVERB_AT)]], pages: &[] };
pub static ACOUSTIC: Layout = Layout { sig: b"ASPC", size: [220.0, 190.0], top: &[&[Place(&ACOUSTIC_AT)]], pages: &[] };
pub static MUSIC: Layout = Layout { sig: b"MUSC", size: [316.0, 249.0], top: &[&[Place(&MUSIC_AT)]], pages: &[] };
pub static FOOTSTEP: Layout = Layout { sig: b"FSTP", size: [204.0, 137.0], top: &[&[Place(&FOOTSTEP_AT)]], pages: &[] };
pub static FOOTSTEP_SET: Layout = Layout { sig: b"FSTS", size: [307.0, 175.0], top: &[&[Place(&FOOTSTEP_SET_AT)]], pages: &[] };
