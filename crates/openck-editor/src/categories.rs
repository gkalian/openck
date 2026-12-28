//! The type tree of the Object Window, as in the CK: categories with form types inside, names and order as the CK
//! shows them (checked against CK 1.7.99 screenshots, 2026-12-21, docs/ck/object-window.md).

use openck_esp::Sig;

/// A category: its name and its types (signature, CK name) in the CK's order.
pub struct Category {
    pub name: &'static str,
    pub types: &'static [(&'static [u8; 4], &'static str)],
}

pub static TREE: &[Category] = &[
    Category {
        name: "Actors",
        types: &[
            (b"NPC_", "Actor"),
            (b"AACT", "Actor Action"),
            (b"BPTD", "BodyPartData"),
            (b"LVLN", "LeveledCharacter"),
            (b"PERK", "Perk"),
            (b"TACT", "TalkingActivator"),
        ],
    },
    Category {
        name: "Audio",
        types: &[
            (b"ASPC", "Acoustic Space"),
            (b"MUST", "Music Track"),
            (b"MUSC", "Music Type"),
            (b"REVB", "Reverb Parameters"),
            (b"SNCT", "Sound Category"),
            (b"SNDR", "Sound Descriptor"),
            (b"SOUN", "Sound Marker"),
            (b"SOPM", "Sound Output Model"),
        ],
    },
    Category {
        name: "Character",
        types: &[
            (b"ASTP", "Association Type"),
            (b"CLAS", "Class"),
            (b"EQUP", "Equip Slot"),
            (b"FACT", "Faction"),
            (b"HDPT", "HeadPart"),
            (b"MOVT", "Movement Type"),
            (b"PACK", "Package"),
            (b"QUST", "Quest"),
            (b"RACE", "Race"),
            (b"RELA", "Relationship"),
            (b"SMEN", "SM Event Node"),
            (b"VTYP", "VoiceType"),
        ],
    },
    Category {
        name: "Items",
        types: &[
            (b"AMMO", "Ammo"),
            (b"ARMO", "Armor"),
            (b"ARMA", "ArmorAddon"),
            (b"BOOK", "Book"),
            (b"COBJ", "Constructible Object"),
            (b"INGR", "Ingredient"),
            (b"KEYM", "Key"),
            (b"LVLI", "LeveledItem"),
            (b"MISC", "MiscItem"),
            (b"OTFT", "Outfit"),
            (b"SLGM", "Soul Gem"),
            (b"WEAP", "Weapon"),
        ],
    },
    Category {
        name: "Magic",
        types: &[
            (b"DUAL", "Dual Cast Data"),
            (b"ENCH", "Enchantment"),
            (b"LVSP", "LeveledSpell"),
            (b"MGEF", "Magic Effect"),
            (b"ALCH", "Potion"),
            (b"SCRL", "Scroll"),
            (b"SHOU", "Shout"),
            (b"SPEL", "Spell"),
            (b"WOOP", "Word of Power"),
        ],
    },
    Category {
        name: "Miscellaneous",
        types: &[
            (b"ANIO", "AnimObject"),
            (b"ARTO", "Art Object"),
            (b"COLL", "Collision Layer"),
            (b"CLFM", "ColorForm"),
            (b"CSTY", "CombatStyle"),
            (b"FLST", "FormList"),
            (b"GLOB", "Global"),
            (b"IDLM", "IdleMarker"),
            (b"KYWD", "Keyword"),
            (b"LTEX", "LandTexture"),
            (b"LSCR", "LoadScreen"),
            (b"MATO", "Material Object"),
            (b"MESG", "Message"),
            (b"TXST", "TextureSet"),
        ],
    },
    Category {
        name: "SpecialEffect",
        types: &[
            (b"ADDN", "AddOnNode"),
            (b"CAMS", "CameraShot"),
            (b"DEBR", "Debris"),
            (b"EFSH", "EffectShader"),
            (b"EXPL", "Explosion"),
            (b"FSTP", "Footstep"),
            (b"FSTS", "Footstep Set"),
            (b"HAZD", "Hazard"),
            (b"IMGS", "Imagespace"),
            (b"IMAD", "Imagespace Modifier"),
            (b"IPCT", "ImpactData"),
            (b"IPDS", "ImpactDataSet"),
            (b"LENS", "LensFlare"),
            (b"MATT", "Material Type"),
            (b"PROJ", "Projectile"),
            (b"VOLI", "VolumetricLighting"),
        ],
    },
    Category {
        name: "WorldData",
        types: &[
            (b"CLMT", "Climate"),
            (b"ECZN", "Encounter Zone"),
            (b"LGTM", "Lighting Template"),
            (b"LCTN", "Location"),
            (b"LCRT", "Location Ref Type"),
            (b"SPGD", "Shader Particle Geometry"),
            (b"RFCT", "Visual Effect"),
            (b"WATR", "WaterType"),
            (b"WTHR", "Weather"),
        ],
    },
    Category {
        name: "WorldObjects",
        types: &[
            (b"ACTI", "Activator"),
            (b"CONT", "Container"),
            (b"DOOR", "Door"),
            (b"FLOR", "Flora"),
            (b"FURN", "Furniture"),
            (b"GRAS", "Grass"),
            (b"LIGH", "Light"),
            (b"MSTT", "MovableStatic"),
            (b"STAT", "Static"),
            (b"SCOL", "Static Collection"),
            (b"TREE", "Tree"),
        ],
    },
];

/// The tree category of a type and its CK name; `None` for types the CK's tree does not have (it edits them in
/// other windows: cells, worlds, dialogue, game settings…).
pub fn place(sig: Sig) -> Option<(&'static Category, &'static str)> {
    TREE.iter().find_map(|c| c.types.iter().find(|(s, _)| **s == sig.0).map(|(_, n)| (c, *n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_once_and_known() {
        let mut seen = std::collections::HashSet::new();
        for c in TREE {
            for (s, _) in c.types {
                assert!(seen.insert(**s), "{} twice", Sig(**s));
                assert!(openck_defs::record(**s).is_some(), "{} not in the schema", Sig(**s));
            }
        }
        assert_eq!(place(Sig(*b"WEAP")).map(|(c, n)| (c.name, n)), Some(("Items", "Weapon")));
        assert!(place(Sig(*b"CELL")).is_none());
    }
}
