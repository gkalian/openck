//! Comparing VMAD values with the declarations in the PEX: whether the property exists, the type is right, the form
//! fits.

use openck_conditions::Names;
use openck_esp::Sig;
use crate::pex::Library;

use crate::vmad::*;

/// The native Papyrus type for a form of a record of this type. ⚠ The table was built from vanilla script names
/// (`Scripts\*.pex`), not from engine code: a type not listed here is not checked.
pub fn native_type(sig: Sig) -> Option<&'static str> {
    Some(match &sig.0 {
        b"ACHR" | b"PLYR" => "Actor",
        b"REFR" | b"PGRE" | b"PMIS" | b"PARW" | b"PBAR" | b"PBEA" | b"PCON" | b"PFLA" | b"PHZD" => {
            "ObjectReference"
        }
        b"NPC_" => "ActorBase",
        b"ACTI" => "Activator",
        b"ALCH" => "Potion",
        b"AMMO" => "Ammo",
        b"ARMO" => "Armor",
        b"ARMA" => "ArmorAddon",
        b"ASTP" => "AssociationType",
        b"BOOK" => "Book",
        b"CELL" => "Cell",
        b"CLAS" => "Class",
        b"CONT" => "Container",
        b"DIAL" => "Topic",
        b"DOOR" => "Door",
        b"ECZN" => "EncounterZone",
        b"EFSH" => "EffectShader",
        b"ENCH" => "Enchantment",
        b"EQUP" => "EquipSlot",
        b"EXPL" => "Explosion",
        b"FACT" => "Faction",
        b"FLOR" => "Flora",
        b"FLST" => "FormList",
        b"FURN" => "Furniture",
        b"GLOB" => "GlobalVariable",
        b"HAZD" => "Hazard",
        b"HDPT" => "HeadPart",
        b"IDLE" => "Idle",
        b"IMAD" => "ImageSpaceModifier",
        b"INFO" => "TopicInfo",
        b"INGR" => "Ingredient",
        b"IPDS" => "ImpactDataSet",
        b"KEYM" => "Key",
        b"KYWD" => "Keyword",
        b"LCRT" => "LocationRefType",
        b"LCTN" => "Location",
        b"LIGH" => "Light",
        b"LVLI" => "LeveledItem",
        b"LVLN" => "LeveledActor",
        b"LVSP" => "LeveledSpell",
        b"MESG" => "Message",
        b"MGEF" => "MagicEffect",
        b"MISC" => "MiscObject",
        b"MUSC" => "MusicType",
        b"OTFT" => "Outfit",
        b"PACK" => "Package",
        b"PERK" => "Perk",
        b"PROJ" => "Projectile",
        b"QUST" => "Quest",
        b"RACE" => "Race",
        b"SCEN" => "Scene",
        b"SCRL" => "Scroll",
        b"SHOU" => "Shout",
        b"SLGM" => "SoulGem",
        b"SNDR" => "SoundDescriptor",
        b"SOUN" => "Sound",
        b"SPEL" => "Spell",
        b"STAT" => "Static",
        b"TACT" => "TalkingActivator",
        b"TREE" => "Tree",
        b"TXST" => "TextureSet",
        b"VTYP" => "VoiceType",
        b"WEAP" => "Weapon",
        b"WOOP" => "WordOfPower",
        b"WRLD" => "WorldSpace",
        b"WTHR" => "Weather",
        _ => return None,
    })
}

/// The record types of [`native_type`].
const SIGS: &[&[u8; 4]] = &[
    b"ACHR", b"REFR", b"NPC_", b"ACTI", b"ALCH", b"AMMO", b"ARMO", b"ARMA", b"ASTP", b"BOOK",
    b"CELL", b"CLAS", b"CONT", b"DIAL", b"DOOR", b"ECZN", b"EFSH", b"ENCH", b"EQUP", b"EXPL",
    b"FACT", b"FLOR", b"FLST", b"FURN", b"GLOB", b"HAZD", b"HDPT", b"IDLE", b"IMAD", b"INFO",
    b"INGR", b"IPDS", b"KEYM", b"KYWD", b"LCRT", b"LCTN", b"LIGH", b"LVLI", b"LVLN", b"LVSP",
    b"MESG", b"MGEF", b"MISC", b"MUSC", b"OTFT", b"PACK", b"PERK", b"PROJ", b"QUST", b"RACE",
    b"SCEN", b"SCRL", b"SHOU", b"SLGM", b"SNDR", b"SOUN", b"SPEL", b"STAT", b"TACT", b"TREE",
    b"TXST", b"VTYP", b"WEAP", b"WOOP", b"WRLD", b"WTHR",
];

/// All native types of the table and the base `Form`, `Alias`.
fn is_native(name: &str) -> bool {
    name.eq_ignore_ascii_case("Form")
        || SIGS
            .iter()
            .any(|s| native_type(Sig(**s)).is_some_and(|t| t.eq_ignore_ascii_case(name)))
}

/// Which records fit a property of type `ty`; empty means any form, `None` that it holds aliases. A script without a PEX
/// is taken for `Form`.
pub fn forms_of_type(lib: &Library, ty: &str) -> Option<Vec<Sig>> {
    if lib.extends(ty, "Alias") == Some(true) {
        return None;
    }
    let (chain, _) = lib.chain(ty);
    let Some(native) = chain.iter().find(|c| is_native(&c.name)).filter(|c| !c.name.eq_ignore_ascii_case("Form")) else {
        return Some(Vec::new());
    };
    let fits = |s: &&&[u8; 4]| native_type(Sig(***s)).is_some_and(|t| lib.extends(t, &native.name) == Some(true));
    Some(SIGS.iter().filter(fits).map(|s| Sig(**s)).collect())
}

/// VMAD type number for a simple Papyrus type; `None` means an object type.
fn simple_code(ty: &str) -> Option<u8> {
    Some(match ty.to_ascii_lowercase().as_str() {
        "string" => 2,
        "int" => 3,
        "float" => 4,
        "bool" => 5,
        _ => return None,
    })
}

/// Compare the properties of all VMAD scripts (and QUST aliases) with their PEX. A script without a PEX is skipped:
/// that is
/// already [`Problem::MissingScript`] from [`check`]. Removed properties and scripts are not compared.
pub fn check_properties(v: &Vmad, names: &dyn Names, lib: &Library) -> Vec<Problem> {
    let mut out = Vec::new();
    for s in v.all_scripts().filter(|s| !s.is_removed()) {
        let script = show(&s.name);
        let (chain, complete) = lib.chain(&script);
        if chain.is_empty() {
            continue;
        }
        for p in &s.properties {
            if p.flags == property_flag::REMOVED || matches!(p.value, Value::None(_)) {
                continue;
            }
            let property = show(&p.name);
            let Some(decl) = chain.iter().find_map(|c| c.property(&property)) else {
                if complete {
                    out.push(Problem::UnknownProperty {
                        script: script.clone(),
                        property,
                    });
                }
                continue;
            };
            let base = decl.base_type();
            let code = p.value.type_code();
            let want = simple_code(base).unwrap_or(1) + if decl.is_array() { 10 } else { 0 };
            if code != want {
                out.push(Problem::PropertyType {
                    script: script.clone(),
                    property,
                    declared: decl.ty.clone(),
                    stored: p.value.type_name(),
                });
                continue;
            }
            if code % 10 != 1 {
                continue;
            }
            let is_alias_type = lib.extends(base, "Alias");
            for o in p.value.objects() {
                if o.form == 0 {
                    continue;
                }
                match (o.is_alias(), is_alias_type) {
                    (true, Some(false)) | (false, Some(true)) => {
                        out.push(Problem::AliasType {
                            script: script.clone(),
                            property: property.clone(),
                            declared: decl.ty.clone(),
                            alias: o.is_alias(),
                        });
                        continue;
                    }
                    (true, _) => continue,
                    _ => {}
                }
                if !names.knows_types() {
                    continue;
                }
                let Some(sig) = names.sig(o.form) else {
                    continue; // MissingForm comes from check
                };
                let Some(form_type) = native_type(sig) else {
                    continue;
                };
                // The nearest native type of the declared one: for `MyActorScript extends Actor`, Actor.
                let (decl_chain, _) = lib.chain(base);
                let Some(native) = decl_chain.iter().find(|c| is_native(&c.name)) else {
                    continue;
                };
                if lib.extends(form_type, &native.name) == Some(false) {
                    out.push(Problem::FormType {
                        script: script.clone(),
                        property: property.clone(),
                        declared: decl.ty.clone(),
                        id: o.form,
                        sig,
                    });
                }
            }
        }
    }
    out
}
