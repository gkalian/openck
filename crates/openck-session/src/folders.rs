//! Object Window folders: how the CK files the forms of a type under its node.
//!
//! The CK asks every form for a «folder path» and takes the part before its last `\` (docs/ck/object-window.md).
//! Most types give their model path, so the folders are the model's directories; some give a path of their own:
//! a spell its type, an actor `Actor|Preset\Race\Sex`, a location its parent locations. Types with no rule here
//! have no folders.

use openck_esp::{Field, FormId, Sig};
use openck_plugins::GlobalId;

use crate::Session;

/// How a type's forms are filed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// The directories of the model (MODL).
    Model,
    /// The armor's male world model (MOD2) without its first and last two parts (`Armor\Iron\Male\x.nif` → `Iron`).
    Armor,
    /// The spell type (`Ability`, `Lesser Power`…).
    Spell,
    /// Every scroll in `Scroll`.
    Scroll,
    /// `Actor` or `Preset` (CharGen face preset), the race, the sex.
    Actor,
    /// The parent locations, from the root.
    Location,
    /// `Male`, `Female` or `Unisex`, then `Head Part` or `Extra Part`.
    HeadPart,
    /// The quest's Object Window filter (FLTR).
    Quest,
    /// The package's template (a template is filed under itself).
    Package,
}

/// Types whose CK class takes the folder from its model (checked against the CK's tree: Explosion, Projectile and
/// the like have models but are filed by their Editor ID, which has no `\`, so they have no folders).
const MODEL: [&[u8; 4]; 27] = [
    b"BPTD", b"LVLN", b"TACT", b"AMMO", b"BOOK", b"INGR", b"KEYM", b"MISC", b"SLGM", b"WEAP", b"ALCH", b"ANIO", b"ARTO",
    b"MATO", b"ADDN", b"CAMS", b"IPCT", b"ACTI", b"CONT", b"DOOR", b"FLOR", b"FURN", b"GRAS", b"LIGH", b"MSTT", b"STAT",
    b"TREE",
];

/// Spell type names by SPIT type, as the CK's `sMagicType…` settings give them.
pub(crate) const SPELL_TYPES: [&str; 14] = [
    "Spell",
    "Disease",
    "Power",
    "Lesser Power",
    "Ability",
    "Poison",
    "Enchantment",
    "Potion",
    "Wortcraft",
    "Levelled Spell",
    "Addiction",
    "Voice Power",
    "Staff Enchantment",
    "Scroll",
];

/// How deep the CK follows parent locations: a location with this many ancestors or more (or a loop) has no folder.
const MAX_PARENTS: usize = 10;

fn rule(sig: Sig) -> Option<Rule> {
    Some(match &sig.0 {
        s if MODEL.contains(&s) => Rule::Model,
        b"ARMO" => Rule::Armor,
        b"SPEL" => Rule::Spell,
        b"SCRL" => Rule::Scroll,
        b"NPC_" => Rule::Actor,
        b"LCTN" => Rule::Location,
        b"HDPT" => Rule::HeadPart,
        b"QUST" => Rule::Quest,
        b"PACK" => Rule::Package,
        _ => return None,
    })
}

/// Whether forms of the type can have Object Window folders.
pub fn has_folders(sig: Sig) -> bool {
    rule(sig).is_some()
}

/// A model path as the CK keeps it: `\` between parts, without a leading `meshes\`.
pub(crate) fn model_path(path: &str) -> String {
    let path = path.trim_end_matches('\0').replace('/', "\\");
    let path = path.trim_start_matches('\\');
    match path.get(..7) {
        Some(head) if head.eq_ignore_ascii_case("meshes\\") => path[7..].to_string(),
        _ => path.to_string(),
    }
}

/// The folder of a folder path: the part before its last `\`.
fn folder(path: &str) -> String {
    path.rfind('\\').map_or_else(String::new, |i| path[..i].to_string())
}

/// The folder of a model path, as the Object Window groups it: without a leading `meshes\`, with `\` between parts.
pub fn model_folder(path: &str) -> String {
    folder(&model_path(path))
}

/// The folder path of an armor's world model: the part after the first `\`, cut at its last `\` twice.
fn armor_path(model: &str) -> String {
    let Some(i) = model.find('\\') else { return String::new() };
    let mut rest = &model[i + 1..];
    for _ in 0..2 {
        if let Some(j) = rest.rfind('\\').filter(|&j| j > 0) {
            rest = &rest[..j];
        }
    }
    format!("{rest}\\")
}

pub(crate) fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn find<'a>(fields: &'a [Field], sig: &[u8; 4]) -> Option<&'a Field> {
    fields.iter().find(|f| &f.sig.0 == sig)
}

impl Session {
    /// The folder of a form of type `sig` (record of plugin `p` with fields `fields`), empty if none.
    pub(crate) fn folder_of(&self, p: usize, sig: Sig, fields: &[Field]) -> String {
        let Some(rule) = rule(sig) else { return String::new() };
        let text = |s: &[u8; 4]| find(fields, s).map(|f| self.encoding.decode(&f.data));
        let path = match rule {
            Rule::Model => text(b"MODL").map(|m| model_path(&m)).unwrap_or_default(),
            Rule::Armor => text(b"MOD2").map(|m| armor_path(&model_path(&m))).unwrap_or_default(),
            Rule::Spell => {
                let ty = find(fields, b"SPIT").and_then(|f| u32_at(&f.data, 8));
                ty.and_then(|t| SPELL_TYPES.get(t as usize)).map_or_else(String::new, |n| format!("{n}\\"))
            }
            Rule::Scroll => "Scroll\\".into(),
            Rule::Actor => {
                let flags = find(fields, b"ACBS").and_then(|f| u32_at(&f.data, 0)).unwrap_or(0);
                let mut s = String::from(if flags & 4 != 0 { "Preset\\" } else { "Actor\\" });
                if let Some(race) = self.edid_at(p, find(fields, b"RNAM")) {
                    s.push_str(&race);
                    s.push('\\');
                }
                s.push_str(if flags & 1 != 0 { "Female\\" } else { "Male\\" });
                s
            }
            Rule::Location => self.location_path(p, fields),
            Rule::HeadPart => {
                let flags = find(fields, b"DATA").and_then(|f| f.data.first().copied()).unwrap_or(0);
                let (male, female) = (flags & 2 != 0, flags & 4 != 0);
                let sex = if !male && !female {
                    "Unisex\\"
                } else if !female {
                    "Male\\"
                } else {
                    "Female\\"
                };
                format!("{sex}{}", if flags & 8 != 0 { "Extra Part\\" } else { "Head Part\\" })
            }
            Rule::Quest => text(b"FLTR").unwrap_or_default(),
            Rule::Package => {
                let ty = find(fields, b"PKDT").and_then(|f| f.data.get(4).copied());
                match ty {
                    Some(18) => {
                        let template = find(fields, b"PKCU").and_then(|f| u32_at(&f.data, 4)).filter(|&t| t != 0);
                        match template.map(|t| self.edid_of(self.set.to_global(p, FormId(t)))) {
                            Some(Some(e)) if !e.is_empty() => format!("{e}\\"),
                            Some(Some(_)) => "(Unnamed template)\\".into(),
                            _ => "Custom\\".into(),
                        }
                    }
                    Some(19) => match text(b"EDID") {
                        Some(e) if !e.is_empty() => format!("{e}\\"),
                        _ => "(Unnamed template)\\".into(),
                    },
                    Some(0xFF) => "No type\\".into(),
                    _ => String::new(),
                }
            }
        };
        folder(&path)
    }

    /// Editor ID of the form a FormID field of plugin `p` points to.
    fn edid_at(&self, p: usize, field: Option<&Field>) -> Option<String> {
        let id = u32_at(&field?.data, 0).filter(|&id| id != 0)?;
        self.edid_of(self.set.to_global(p, FormId(id))).filter(|e| !e.is_empty())
    }

    /// Editor ID of the version of `g` the active plugin sees (the winner if it sees none).
    pub(crate) fn edid_of(&self, g: GlobalId) -> Option<String> {
        let (_, rec) = self.shown(g)?;
        let fields = rec.fields().ok()?;
        Some(find(&fields, b"EDID").map(|f| self.encoding.decode(&f.data)).unwrap_or_default())
    }

    /// Fields of the version of `g` the active plugin sees, with its plugin.
    pub(crate) fn shown_fields(&self, g: GlobalId) -> Option<(usize, Vec<Field>)> {
        let (p, rec) = self.shown(g)?;
        Some((p, rec.fields().ok()?))
    }

    /// `Root\…\Parent\` for a location: its ancestors' Editor IDs from the root; empty if it has none or too many.
    fn location_path(&self, p: usize, fields: &[Field]) -> String {
        let parent = |p: usize, fields: &[Field]| {
            let id = find(fields, b"PNAM").and_then(|f| u32_at(&f.data, 0)).filter(|&id| id != 0)?;
            self.shown_fields(self.set.to_global(p, FormId(id)))
        };
        let mut chain: Vec<String> = Vec::new();
        let mut next = parent(p, fields);
        while let Some((q, fs)) = next.take().filter(|_| chain.len() < MAX_PARENTS) {
            chain.push(find(&fs, b"EDID").map(|f| self.encoding.decode(&f.data)).unwrap_or_default());
            next = parent(q, &fs);
        }
        if chain.len() >= MAX_PARENTS {
            return String::new();
        }
        chain.iter().rev().map(|e| format!("{e}\\")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(model_folder("Meshes\\Architecture\\Riften\\Chest.nif"), "Architecture\\Riften");
        assert_eq!(model_folder("Barrel01.nif"), "");
        assert_eq!(folder(&armor_path("Armor\\Iron\\Male\\Cuirass_1.nif")), "Iron");
        assert_eq!(folder(&armor_path("Armor\\Iron\\Cuirass_1.nif")), "Iron");
        assert_eq!(folder(&armor_path("Clutter\\Ring.nif")), "Ring.nif");
        assert_eq!(folder(&armor_path("Ring.nif")), "");
        assert_eq!(folder(&armor_path("Armor\\A\\B\\C\\x.nif")), "A\\B");
        assert!(has_folders(Sig(*b"CONT")) && has_folders(Sig(*b"SPEL")) && !has_folders(Sig(*b"EXPL")));
    }
}
