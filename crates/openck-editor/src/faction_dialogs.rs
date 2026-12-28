//! The window of a faction at the places of the CK (docs/ck/form-windows.md#фракция), in dialog units like those of
//! [`crate::dialogs`].

use eframe::egui::Align;
use openck_model::Path;
use openck_session::Form;

use crate::faction::{self, RANKS, RELATIONS};
use crate::forms::FormView;
use crate::layout::W::*;
use crate::layout::{At, Layout, Page, Push, What, of_chosen};

type Found = Option<(Path, &'static str)>;

fn relations(form: &Form, _: &FormView) -> Found {
    Some((form.list(RELATIONS.name)?, ""))
}

fn reaction(form: &Form, view: &FormView) -> Found {
    let at = form.list(RELATIONS.name)?;
    // A relation is one subrecord.
    crate::layout::chosen(form, view, &RELATIONS, &at).map(|p| (p, "Group Combat Reaction"))
}

fn ranks(form: &Form, _: &FormView) -> Found {
    Some((form.list(RANKS.name)?, ""))
}

fn insignia(form: &Form, view: &FormView) -> Found {
    Some((of_chosen(form, view, &RANKS, &form.list(RANKS.name)?, 3)?, ""))
}

fn stolen(form: &Form, _: &FormView) -> Found {
    Some((form.path(b"VENV")?, "Only Buys Stolen Items"))
}

fn unsold(form: &Form, _: &FormView) -> Found {
    Some((form.path(b"VENV")?, "Not Sell/Buy"))
}

#[rustfmt::skip]
static GENERAL: [At; 14] = [
    At((12, 22, 229, 209), Box("Interfaction Relations")),
    At((248, 22, 196, 210), Box("Members")),
    At((11, 7, 64, 11), B(b"DATA", "", 0, "Hidden from PC")),
    At((81, 7, 64, 11), B(b"DATA", "", 1, "Special Combat")),
    At((150, 7, 61, 11), B(b"DATA", "", 15, "Can Be Owner")),
    At((20, 33, 214, 102), In(relations, "Interfaction Relations", What::List(&RELATIONS))),
    At((252, 36, 183, 190), Own(faction::members)),
    At((20, 140, 127, 8), Text("Opposing/Affiliated Faction", Align::Min)),
    At((18, 150, 129, 12), El(&RELATIONS, 0)),
    At((20, 166, 79, 8), Text("Group Combat Reaction:", Align::Min)),
    At((40, 178, 27, 10), In(reaction, "Ally", What::Is(2))),
    At((40, 188, 35, 10), In(reaction, "Friend", What::Is(3))),
    At((40, 199, 39, 10), In(reaction, "Neutral", What::Is(0))),
    At((40, 211, 37, 10), In(reaction, "Enemy", What::Is(1))),
];

#[rustfmt::skip]
static RANKS_AT: [At; 9] = [
    At((53, 106, 110, 91), Box("Rank Titles")),
    At((205, 106, 113, 91), Box("Rank Insignia")),
    At((9, 8, 354, 87), In(ranks, "Ranks", What::List(&RANKS))),
    At((211, 119, 102, 17), In(insignia, "", What::Browse("Textures", "dds", "Add Image File"))),
    At((63, 124, 59, 9), Text("Male Title:", Align::Min)),
    At((61, 134, 93, 12), El(&RANKS, 1)),
    At((233, 140, 58, 51), In(insignia, "", What::Picture(b"INAM"))),
    At((63, 161, 73, 8), Text("Female Title:", Align::Min)),
    At((61, 171, 93, 12), El(&RANKS, 2)),
];

#[rustfmt::skip]
static CRIME: [At; 40] = [
    At((10, 8, 175, 42), Box("Ignore crimes against non-members")),
    At((11, 56, 441, 176), Box("")),
    At((323, 119, 101, 111), Box("Crime Gold")),
    At((123, 20, 49, 11), B(b"DATA", "", 13, "Pickpocket")),
    At((18, 21, 37, 11), B(b"DATA", "", 7, "Murder")),
    At((68, 21, 37, 11), B(b"DATA", "", 8, "Assault")),
    At((224, 23, 145, 11), B(b"DATA", "", 11, "Do not report crimes against members")),
    At((123, 33, 49, 11), B(b"DATA", "", 16, "Werewolf")),
    At((18, 34, 40, 11), B(b"DATA", "", 9, "Stealing")),
    At((68, 34, 44, 11), B(b"DATA", "", 10, "Trespass")),
    At((16, 56, 52, 11), B(b"DATA", "", 6, "Track Crime")),
    At((283, 74, 46, 17), Text("Shared Crime Faction List", Align::Max)),
    At((137, 75, 134, 14), When(faction::tracks, &Own(faction::jail))),
    At((334, 76, 106, 12), When(faction::tracks, &V(b"CRGR", "Shared Crime Faction List"))),
    At((13, 77, 105, 9), Text("Exterior Jail Marker", Align::Max)),
    At((137, 95, 134, 14), When(faction::tracks, &Own(faction::wait))),
    At((13, 96, 105, 9), Text("Follower Wait Marker", Align::Max)),
    At((302, 97, 67, 11), When(faction::tracks, &Own(faction::attacks))),
    At((302, 108, 34, 11), When(faction::tracks, &Own(faction::arrests))),
    At((137, 114, 134, 14), When(faction::tracks, &Own(faction::stolen_goods))),
    At((13, 115, 105, 9), Text("Stolen Goods Container", Align::Max)),
    At((336, 128, 64, 11), When(faction::tracks, &Own(faction::defaults))),
    At((137, 133, 134, 14), When(faction::tracks, &Own(faction::inventory))),
    At((13, 135, 105, 9), Text("Player Inventory Container", Align::Max)),
    At((371, 141, 31, 12), When(faction::own_gold, &F(b"CRVA", "Murder", "Murder"))),
    At((328, 145, 39, 8), Text("Murder", Align::Min)),
    At((138, 151, 133, 12), When(faction::tracks, &V(b"JOUT", "Jail Outfit"))),
    At((13, 153, 105, 9), Text("Jail Outfit", Align::Max)),
    At((371, 154, 31, 12), When(faction::own_gold, &F(b"CRVA", "Assault", "Assault"))),
    At((328, 159, 24, 8), Text("Assault", Align::Min)),
    At((371, 167, 32, 12), When(faction::own_gold, &F(b"CRVA", "Pickpocket", "Pickpocket"))),
    At((327, 170, 37, 8), Text("Pickpocket", Align::Min)),
    At((371, 180, 32, 12), When(faction::own_gold, &F(b"CRVA", "Trespass", "Trespass"))),
    At((328, 183, 30, 8), Text("Trespass", Align::Min)),
    At((329, 193, 34, 8), Text("Steal Mult.", Align::Min)),
    At((371, 193, 32, 12), When(faction::own_gold, &F(b"CRVA", "Steal Multiplier", "Steal Mult"))),
    At((371, 205, 32, 12), When(faction::own_gold, &F(b"CRVA", "Escape", "Escape"))),
    At((329, 206, 25, 8), Text("Escape", Align::Min)),
    At((329, 217, 31, 8), Text("Werewolf", Align::Min)),
    At((370, 217, 32, 12), When(faction::own_gold, &F(b"CRVA", "Werewolf", "Werewolf"))),
];

#[rustfmt::skip]
static VENDOR: [At; 22] = [
    At((7, 6, 431, 234), Box("")),
    At((11, 5, 36, 11), B(b"DATA", "", 14, "Vendor")),
    At((62, 18, 30, 12), When(faction::vendor, &F(b"VENV", "Start Hour", "Start Hour"))),
    At((170, 18, 30, 12), When(faction::vendor, &F(b"VENV", "End Hour", "End Hour"))),
    At((232, 36, 41, 17), Text("Merchant Container", Align::Max)),
    At((62, 44, 105, 12), When(faction::vendor, &Own(faction::location))),
    At((175, 44, 25, 12), When(faction::vendor, &Own(faction::view_location))),
    At((278, 37, 144, 49), When(faction::vendor, &Own(faction::merchant))),
    At((250, 58, 23, 9), Text("Cell", Align::Max)),
    At((62, 66, 105, 12), When(faction::vendor, &F(b"PLVD", "Radius", "Radius"))),
    At((239, 76, 34, 10), Text("Reference", Align::Max)),
    At((14, 87, 41, 17), Text("Vendor Buy/Sell List", Align::Max)),
    At((62, 90, 140, 12), When(faction::vendor, &V(b"VEND", "Vendor Buy/Sell List"))),
    At((281, 96, 127, 11), When(faction::vendor, &In(stolen, "Only Buys Stolen Items", What::Bit(0)))),
    At((62, 108, 52, 11), When(faction::vendor, &In(unsold, "Not Sell/Buy", What::Bit(0)))),
    At((18, 122, 72, 11), Own(faction::has_conditions)),
    At((11, 123, 419, 112), Box("")),
    At((22, 19, 38, 9), Text("Start Hour", Align::Min)),
    At((120, 19, 48, 9), Text("End Hour", Align::Min)),
    At((22, 45, 38, 9), Text("Location", Align::Min)),
    At((33, 68, 27, 8), Text("Radius", Align::Min)),
    At((17, 134, 407, 98), Own(faction::conditions)),
];

#[rustfmt::skip]
static FACTION_AT: [At; 9] = [
    At((35, 3, 169, 12), Id),
    At((8, 5, 21, 10), Text("ID", Align::Max)),
    At((35, 20, 169, 12), T(b"FULL", "Name", 1)),
    At((9, 21, 21, 10), Text("Name", Align::Max)),
    At((14, 40, 465, 262), Tabs(&PAGES)),
    At((104, 308, 50, 14), Press(Push::Ok)),
    At((286, 310, 50, 14), Press(Push::Cancel)),
    At((214, 21, 62, 11), Press(Push::All)),
    At((400, 310, 50, 14), Press(Push::Apply)),
];

static PAGES: [Page; 4] = [
    Page { name: "General", cols: &[&[Place(&GENERAL)]] },
    Page { name: "Ranks", cols: &[&[Place(&RANKS_AT)]] },
    Page { name: "Crime", cols: &[&[Place(&CRIME)]] },
    Page { name: "Vendor", cols: &[&[Place(&VENDOR)]] },
];

pub static FACTION: Layout = Layout { sig: b"FACT", size: [493.0, 330.0], top: &[&[Place(&FACTION_AT)]], pages: &[] };
