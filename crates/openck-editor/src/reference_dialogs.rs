//! The window of a reference at the places of the CK: the dialog 141 and those of its tabs, in dialog units like those
//! of [`crate::dialogs`]. Which of the tabs there are is decided by [`crate::reference::shown`].

use eframe::egui::Align;

use crate::items::SCRIPTS;
use crate::layout::W::*;
use crate::layout::{At, Layout, Page, Push, What};
use crate::dialogs::NAV;
use crate::reference::{self as knobs, *};

#[rustfmt::skip]
static PRIMITIVE_AT: [At; 16] = [
    At((122, 36, 115, 65), Box("Color")),
    At((2, 7, 57, 8), Text("Primitive type", Align::Min)),
    At((62, 5, 90, 12), When(knobs::trigger, &F(b"XPRM", "Type", "Primitive type"))),
    At((164, 6, 74, 10), Own(knobs::role)),
    At((2, 22, 57, 8), Text("Collision layer", Align::Min)),
    At((62, 20, 90, 12), Own(knobs::layer)),
    At((162, 23, 78, 9), Own(knobs::player_only)),
    At((140, 47, 41, 15), Byte(b"XPRM", "Color>Red")),
    At((140, 64, 41, 15), Byte(b"XPRM", "Color>Green")),
    At((140, 81, 41, 15), Byte(b"XPRM", "Color>Blue")),
    At((190, 47, 39, 23), Color(b"XPRM", "Color", "Color")),
    At((186, 76, 48, 12), Pick(b"XPRM", "Color")),
    At((130, 52, 8, 10), Text("R", Align::Min)),
    At((129, 68, 8, 10), Text("G", Align::Min)),
    At((129, 83, 8, 10), Text("B", Align::Min)),
    At((0, 0, 120, 106), Own(knobs::box_numbers)),
];

#[rustfmt::skip]
static LOCK_AT: [At; 7] = [
    At((19, 11, 204, 80), Box("")),
    At((27, 7, 50, 9), Own(knobs::lock)),
    At((62, 33, 78, 12), When(knobs::locked, &F(b"XLOC", "Level", "Level"))),
    At((163, 35, 50, 8), When(knobs::locked, &B(b"XLOC", "Flags", 2, "Leveled"))),
    At((24, 36, 34, 10), Text("Level", Align::Max)),
    At((62, 60, 142, 12), When(knobs::locked, &F(b"XLOC", "Key", "Key"))),
    At((24, 62, 34, 10), Text("Key", Align::Max)),
];

#[rustfmt::skip]
static OWNER_AT: [At; 6] = [
    At((9, 12, 109, 8), Text("NPC", Align::Min)),
    At((126, 12, 109, 8), Text("Faction", Align::Min)),
    At((9, 23, 109, 12), Own(knobs::owner_actor)),
    At((126, 23, 109, 12), Own(knobs::owner_faction)),
    At((126, 48, 109, 8), Text("Required Rank", Align::Min)),
    At((126, 59, 109, 12), Own(knobs::owner_rank)),
];

#[rustfmt::skip]
static MARKER_AT: [At; 9] = [
    At((3, 6, 236, 98), Box("")),
    At((11, 2, 70, 9), Own(knobs::marker)),
    At((32, 14, 199, 12), When(knobs::marked, &T(b"FULL", "Name", 1))),
    At((5, 16, 23, 10), Text("Name", Align::Max)),
    At((33, 32, 199, 12), When(knobs::marked, &F(b"TNAM", "Type", "Type"))),
    At((5, 34, 23, 10), Text("Type", Align::Max)),
    At((16, 91, 50, 8), When(knobs::marked, &B(b"FNAM", "", 0, "Visible"))),
    At((74, 91, 76, 8), When(knobs::marked, &B(b"FNAM", "", 1, "Can Travel To"))),
    At((155, 91, 82, 8), When(knobs::marked, &B(b"FNAM", "", 2, "\"Show All\" hidden"))),
];

#[rustfmt::skip]
static ROOM_AT: [At; 4] = [
    At((77, 5, 151, 12), Own(knobs::room_image)),
    At((8, 7, 66, 8), Text("Image Space", Align::Max)),
    At((77, 20, 151, 12), Own(knobs::room_light)),
    At((8, 22, 66, 8), Text("Lighting Template", Align::Max)),
];

#[rustfmt::skip]
static EXTENTS_AT: [At; 7] = [
    At((82, 10, 100, 9), Text("Bound Half Extents:", Align::Min)),
    At((87, 29, 61, 12), F(b"XMBO", "X", "X")),
    At((77, 31, 8, 9), Text("X", Align::Min)),
    At((87, 50, 61, 12), F(b"XMBO", "Y", "Y")),
    At((77, 52, 8, 9), Text("Y", Align::Min)),
    At((87, 72, 61, 12), F(b"XMBO", "Z", "Z")),
    At((77, 74, 8, 9), Text("Z", Align::Min)),
];

#[rustfmt::skip]
static LEVELED_ACTOR_AT: [At; 3] = [
    At((19, 11, 204, 80), Box("Leveled Creature Data")),
    At((108, 46, 88, 12), V(b"XLCM", "Level Modifier")),
    At((30, 48, 74, 10), Text("Level Modifier", Align::Max)),
];

#[rustfmt::skip]
static PERSIST_AT: [At; 2] = [
    At((103, 36, 125, 12), V(b"XLCN", "Persistence Location")),
    At((8, 38, 91, 8), Text("Persistence Location", Align::Max)),
];

#[rustfmt::skip]
static REF_TYPE_AT: [At; 2] = [
    At((109, 36, 125, 12), Own(knobs::ref_type)),
    At((5, 38, 100, 10), Text("Location Reference Type", Align::Max)),
];

#[rustfmt::skip]
static LIGHT_AT: [At; 5] = [
    At(ALL, Own(knobs::light)),
    At((20, 82, 100, 10), Head(HIDDEN, "Casts Shadows")),
    At((132, 82, 100, 10), Head(FULL_LOD, "Never Fades")),
    At((20, 92, 110, 10), Head(NO_LAND_LIGHT, "Doesn't light landscape")),
    At((132, 92, 108, 10), Head(INACCESSIBLE, "Doesn't light water")),
];

#[rustfmt::skip]
static EMITTANCE_AT: [At; 4] = [
    At((15, 13, 213, 8), Text("Interior Light", Align::Min)),
    At((15, 24, 213, 12), Own(knobs::light_inside)),
    At((15, 51, 213, 8), Text("Exterior Light", Align::Min)),
    At((15, 61, 213, 12), Own(knobs::light_outside)),
];

#[rustfmt::skip]
static NAVMESH_AT: [At; 6] = [
    At((8, 3, 225, 100), Box("NavMesh Generation Import Option Reference Overload")),
    At((18, 18, 150, 10), Own(knobs::inherit)),
    At((33, 40, 160, 9), When(knobs::overloads, &Radio(NAV, GEOMETRY, "Collision Geometry"))),
    At((33, 53, 160, 9), When(knobs::overloads, &Radio(NAV, 1 << 26, "Filter"))),
    At((33, 66, 160, 9), When(knobs::overloads, &Radio(NAV, 1 << 27, "Bound Box"))),
    At((33, 79, 160, 9), When(knobs::overloads, &Radio(NAV, 1 << 30, "Ground"))),
];

#[rustfmt::skip]
static LINKED_AT: [At; 2] = [
    At((8, 3, 227, 100), Box("References")),
    At((18, 16, 207, 82), Grid(&LINKED)),
];

#[rustfmt::skip]
static FROM_AT: [At; 2] = [
    At((8, 3, 227, 100), Box("References")),
    At((18, 16, 207, 82), Own(knobs::linked_from)),
];

#[rustfmt::skip]
static REFLECTED_AT: [At; 2] = [
    At((8, 3, 227, 100), Box("References")),
    At((18, 16, 207, 82), Own(knobs::reflected)),
];

#[rustfmt::skip]
static LIT_AT: [At; 2] = [
    At((8, 3, 227, 100), Box("References")),
    At((18, 16, 207, 82), Own(knobs::lit)),
];

#[rustfmt::skip]
static PARENTS_AT: [At; 2] = [
    At((5, 5, 233, 84), In(knobs::parents_at, "Activate Parents", What::Grid(&PARENTS))),
    At((82, 94, 130, 9), Own(knobs::parent_only)),
];

const ALL: (i16, i16, i16, i16) = (0, 0, 243, 106);

macro_rules! page {
    ($name:literal, $at:expr) => {
        Page { name: $name, cols: &[&[Place($at)]] }
    };
}

/// In an order that gives every type the CK's.
#[rustfmt::skip]
static PAGES: [Page; 32] = [
    page!("Teleport", &[At(ALL, Own(knobs::teleport))]),
    page!("Teleport Ref", &[At(ALL, Own(knobs::teleport_ref))]),
    page!("3D Data", &[At(ALL, Own(knobs::three_d))]),
    page!("Primitive", &PRIMITIVE_AT),
    page!("Bound Contents", &[At((8, 5, 227, 96), Own(knobs::bound_contents))]),
    page!("Marker Data", &MARKER_AT),
    page!("Patrol Data", &[At(ALL, Own(knobs::patrol))]),
    page!("Bound Data", &ROOM_AT),
    page!("Bound Half Extents", &EXTENTS_AT),
    page!("Ownership", &OWNER_AT),
    page!("Lock", &LOCK_AT),
    page!("Extra", &[At(ALL, Own(knobs::extra))]),
    page!("Spawn Container", &[At(ALL, Own(knobs::spawn_container))]),
    page!("Leveled Item", &[At(ALL, Own(knobs::leveled_item))]),
    page!("Light Data", &LIGHT_AT),
    page!("Lit Water", &LIT_AT),
    page!("Reflected by", &REFLECTED_AT),
    page!("Reflects", &[At((8, 5, 227, 96), Own(knobs::reflects))]),
    page!("Water Lights", &[At((8, 5, 227, 96), Own(knobs::water_lights))]),
    page!("Water Current", &[At(ALL, Own(knobs::currents))]),
    page!("Linked Ref", &LINKED_AT),
    page!("Linked From", &FROM_AT),
    page!("Activate Parents", &PARENTS_AT),
    page!("Enable Parent", &[At(ALL, Own(knobs::enable_parent))]),
    page!("Emittance", &EMITTANCE_AT),
    page!("MultiBound", &[At(ALL, Own(knobs::multibound))]),
    page!("Location Ref Type", &REF_TYPE_AT),
    page!("NavMesh Import Option", &NAVMESH_AT),
    page!("Attach Ref", &[At(ALL, Own(knobs::attach))]),
    page!("Scripts", &[At(ALL, SCRIPTS)]),
    page!("Leveled Actor", &LEVELED_ACTOR_AT),
    page!("Persist Location", &PERSIST_AT),
];

/// Those a reference to an actor can have.
#[rustfmt::skip]
static ACTOR_PAGES: [Page; 13] = [
    page!("3D Data", &[At(ALL, Own(knobs::three_d))]),
    page!("Leveled Actor", &LEVELED_ACTOR_AT),
    page!("Persist Location", &PERSIST_AT),
    page!("Ownership", &OWNER_AT),
    page!("Extra", &[At(ALL, Own(knobs::extra))]),
    page!("Linked Ref", &LINKED_AT),
    page!("Linked From", &FROM_AT),
    page!("Activate Parents", &PARENTS_AT),
    page!("Enable Parent", &[At(ALL, Own(knobs::enable_parent))]),
    page!("Emittance", &EMITTANCE_AT),
    page!("MultiBound", &[At(ALL, Own(knobs::multibound))]),
    page!("Location Ref Type", &REF_TYPE_AT),
    page!("Scripts", &[At(ALL, SCRIPTS)]),
];

/// Those the record of a placed projectile or hazard can have.
#[rustfmt::skip]
static SHOT_PAGES: [Page; 12] = [
    // Those the CK gives to every base it says nothing special of.
    page!("3D Data", &[At(ALL, Own(knobs::three_d))]),
    page!("Ownership", &OWNER_AT),
    page!("Extra", &[At(ALL, Own(knobs::extra))]),
    page!("Reflected by", &REFLECTED_AT),
    page!("Linked Ref", &LINKED_AT),
    page!("Linked From", &FROM_AT),
    page!("Activate Parents", &PARENTS_AT),
    page!("Enable Parent", &[At(ALL, Own(knobs::enable_parent))]),
    page!("Emittance", &EMITTANCE_AT),
    page!("MultiBound", &[At(ALL, Own(knobs::multibound))]),
    page!("Location Ref Type", &REF_TYPE_AT),
    page!("Scripts", &[At(ALL, SCRIPTS)]),
];

macro_rules! window {
    ($pages:expr) => {
        [
            At((58, 8, 136, 12), Id),
            At((5, 10, 50, 10), Text("Reference", Align::Max)),
            At((198, 10, 62, 10), Own(knobs::form_id)),
            At((58, 28, 138, 10), Own(knobs::base)),
            At((5, 28, 50, 10), Text("Base Object", Align::Max)),
            At((201, 26, 55, 14), Own(knobs::edit_base)),
            At((57, 44, 137, 12), V(b"XEZN", "Encounter Zone")),
            At((2, 46, 53, 10), Text("Encounter Zone", Align::Max)),
            At((7, 62, 249, 128), Tabs($pages)),
            At((5, 199, 80, 8), Own(knobs::no_fire)),
            At((5, 214, 80, 8), When(knobs::thing, &Head(NO_ACQUIRE, "No AI Acquire"))),
            At((5, 228, 82, 8), Head(DISABLED, "Initially Disabled")),
            At((5, 242, 84, 8), Own(knobs::local_map)),
            At((90, 198, 70, 8), When(knobs::door, &Head(INACCESSIBLE, "Inaccessible"))),
            At((90, 210, 70, 8), Own(knobs::open_by_default)),
            At((90, 222, 70, 8), When(knobs::movable, &Head(HIDDEN, "Motion Blur"))),
            At((90, 234, 70, 8), When(knobs::actor, &Head(HIDDEN, "Starts Dead"))),
            At((90, 246, 70, 8), When(knobs::respawns, &HeadNot(NO_RESPAWN, "Respawns"))),
            At((162, 198, 98, 8), When(knobs::outside, &Head(AUTO_WATER, "Reflected By Auto Water"))),
            At((162, 210, 98, 8), Own(knobs::sandbox)),
            At((162, 222, 98, 8), When(knobs::lod, &Head(FULL_LOD, "Is Full LOD"))),
            At((162, 234, 98, 8), Head(NO_SETTLE, "Don't Havok Settle")),
            At((8, 262, 50, 14), Press(Push::Apply)),
            At((66, 262, 50, 14), Press(Push::Ok)),
            At((124, 262, 50, 14), Press(Push::Cancel)),
            At((184, 264, 74, 11), Press(Push::All)),
        ]
    };
}

static REFERENCE_AT: [At; 26] = window!(&PAGES);
static ACTOR_AT: [At; 26] = window!(&ACTOR_PAGES);
static SHOT_AT: [At; 26] = window!(&SHOT_PAGES);

pub static REFERENCE: Layout = Layout { sig: b"REFR", size: [263.0, 283.0], top: &[&[Place(&REFERENCE_AT)]], pages: &[] };
pub static ACTOR: Layout = Layout { sig: b"ACHR", size: [263.0, 283.0], top: &[&[Place(&ACTOR_AT)]], pages: &[] };

static SHOT_TOP: [&[crate::layout::W]; 1] = [&[Place(&SHOT_AT)]];

const fn shot(sig: &'static [u8; 4]) -> Layout {
    Layout { sig, size: [263.0, 283.0], top: &SHOT_TOP, pages: &[] }
}

/// The placed projectiles and hazards.
pub static SHOTS: [Layout; 8] = [shot(b"PGRE"), shot(b"PMIS"), shot(b"PARW"), shot(b"PBAR"), shot(b"PBEA"), shot(b"PCON"), shot(b"PFLA"), shot(b"PHZD")];
