//! The report File → Export → Form Component Data: what the shared parts of forms hold, a line per form
//! (docs/ck/reports.md#составные-части). Which type has which part is the CK's.

use openck_esp::{Field, Sig};
use openck_plugins::GlobalId;

use crate::Session;
use crate::folders::{find, u32_at};
use crate::reports::{ReportTable, hex};

const NONE: &str = "-NONE-";
const COLUMNS: [&str; 43] = [
    "Form Type", "Editor ID", "Numeric ID", "Aggression", "Confidence", "Energy", "Morality", "Package List", "Factions", "Level", "Health Offset",
    "Magicka", "Stamina", "SpeedMult", "Attack Damage", "World Model (Male)", "World Model (Female)", "Icon (Male)", "Icon (Female)",
    "Message Icon (Male)", "Message Icon (Female)", "Inventory", "Text Description", "Max Enchantment", "Enchanting", "Full Name", "Texture File",
    "Leveled List", "Model", "Flora Ingredient", "Spring Chance", "Summer Chance", "Fall Chance", "Winter Chance", "Quality", "Race", "Spell List",
    "Value", "Weight", "Reaction To Others", "Destructible Object", "ImageSpaceModifier",
    "Skin",
];
const QUALITY: [&str; 5] = ["Novice", "Apprentice", "Journeyman", "Expert", "Master"];

/// What stands in the world is not listed.
const WORLD: [&[u8; 4]; 5] = [b"CELL", b"WRLD", b"LAND", b"NAVM", b"TES4"];

fn half(d: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn text(x: Option<impl ToString>) -> String {
    x.map_or_else(String::new, |x| x.to_string())
}

fn or_none(list: Vec<String>) -> String {
    if list.is_empty() { NONE.into() } else { list.join(", ") }
}

impl Session {
    pub(crate) fn components(&mut self) -> ReportTable {
        let mut t = ReportTable::new(&COLUMNS);
        let mut sigs: Vec<Sig> = self.types().into_iter().map(|x| x.sig).filter(|s| !WORLD.contains(&&s.0)).collect();
        sigs.sort_by_key(|s| s.0);
        for sig in sigs {
            for g in self.forms_of(sig) {
                if let Some((p, f)) = self.shown_fields(g) {
                    t.add(Some(g), self.parts(g, sig, p, &f));
                }
            }
        }
        t
    }

    /// The cells of a form: empty where its type has no such part.
    fn parts(&self, g: GlobalId, sig: Sig, p: usize, f: &[Field]) -> Vec<String> {
        let s = &sig.0;
        let is = |list: &[&[u8; 4]]| list.contains(&s);
        let data = |sub: &[u8; 4]| find(f, sub).map_or(&[][..], |x| &x.data[..]);
        let string = |sub: &[u8; 4]| find(f, sub).map_or_else(String::new, |x| self.encoding.decode(&x.data));
        let form = |d: &[u8], at: usize| u32_at(d, at).filter(|&id| id != 0).map(|id| self.editor_id(self.set.to_global(p, openck_esp::FormId(id))));
        let link = |sub: &[u8; 4]| form(data(sub), 0).unwrap_or_else(|| NONE.into());
        let every = |sub: &[u8; 4], show: &dyn Fn(&[u8]) -> Option<String>| or_none(f.iter().filter(|x| &x.sig.0 == sub).filter_map(|x| show(&x.data)).collect());
        let when = |has: bool, x: &dyn Fn() -> String| if has { x() } else { String::new() };
        let npc = is(&[b"NPC_"]);
        let armor = is(&[b"ARMO"]);

        let mut out = vec![String::from_utf8_lossy(s).into_owned(), self.editor_id(g), hex(g)];
        for i in 0..4 {
            out.push(text(data(b"AIDT").get(i).filter(|_| npc)));
        }
        out.push(when(npc, &|| every(b"PKID", &|d| form(d, 0))));
        out.push(when(npc, &|| every(b"SNAM", &|d| Some(format!("{} - {}", form(d, 0)?, *d.get(4)? as i8)))));
        for at in [8, 20, 4, 6, 14] {
            out.push(text(half(data(b"ACBS"), at).filter(|_| npc)));
        }
        out.push(match s {
            b"WEAP" => text(half(data(b"DATA"), 8)),
            b"WATR" => text(half(data(b"DATA"), 0)),
            _ => String::new(),
        });
        for sub in [b"MOD2", b"MOD4", b"ICON", b"ICO2", b"MICO", b"MIC2"] {
            out.push(when(armor, &|| string(sub)));
        }
        out.push(when(is(&[b"NPC_", b"CONT"]), &|| every(b"CNTO", &|d| Some(format!("{} {}", u32_at(d, 4)? as i32, form(d, 0)?)))));
        let described: [&[u8; 4]; 15] = [
            b"AVIF", b"APPA", b"COLL", b"MESG", b"PERK", b"SCRL", b"SPEL", b"AMMO", b"CLAS", b"LSCR", b"ARMO", b"BOOK", b"WEAP", b"RACE", b"SHOU",
        ];
        out.push(when(is(&described), &|| {
            format!("{} characters", find(f, b"DESC").map_or(0, |x| self.text_of(p, sig, x).chars().count()))
        }));
        let enchanted = is(&[b"EXPL", b"ARMO", b"WEAP"]);
        out.push(when(enchanted, &|| half(data(b"EAMT"), 0).unwrap_or(0).to_string()));
        out.push(when(enchanted, &|| form(data(b"EITM"), 0).unwrap_or_default()));
        out.push(find(f, b"FULL").map_or_else(String::new, |x| format!("\"{}\"", self.text_of(p, sig, x))));
        let pictured: [&[u8; 4]; 16] = [
            b"AVIF", b"ALCH", b"APPA", b"MICN", b"NOTE", b"PERK", b"INGR", b"AMMO", b"CLAS", b"EYES", b"KEYM", b"BOOK", b"LIGH", b"MISC", b"WEAP", b"SLGM",
        ];
        out.push(when(is(&pictured), &|| string(b"ICON")));
        out.push(when(is(&[b"LVLN", b"LVLI", b"LVSP"]), &|| {
            every(b"LVLO", &|d| Some(format!("{} - {} ({})", form(d, 4)?, half(d, 0)?, half(d, 8)?)))
        }));
        // Here MODL is a form, not a path.
        out.push(when(!is(&[b"ARMO", b"ARMA"]), &|| string(b"MODL")));
        let grown = is(&[b"FLOR", b"TREE"]);
        let plant = form(data(b"PFIG"), 0);
        out.push(when(grown, &|| plant.clone().unwrap_or_else(|| NONE.into())));
        for i in 0..4 {
            out.push(when(grown, &|| match &plant {
                Some(_) => format!("{} %", data(b"PFPC").get(i).copied().unwrap_or(0)),
                None => "NA".into(),
            }));
        }
        out.push(when(is(&[b"APPA"]), &|| QUALITY.get(u32_at(data(b"QUAL"), 0).unwrap_or(0) as usize).copied().unwrap_or("").into()));
        out.push(when(is(&[b"NPC_", b"ARMA", b"ARMO"]), &|| link(b"RNAM")));
        out.push(when(is(&[b"NPC_", b"RACE"]), &|| every(b"SPLO", &|d| form(d, 0))));
        // A potion has a weight only, its price is not of this part.
        let value = self.item_value(g);
        out.push(when(value >= 0 && !is(&[b"ALCH"]), &|| value.to_string()));
        let weight = match s {
            b"CONT" => data(b"DATA").get(1..5).map(|x| f32::from_le_bytes(x.try_into().unwrap())),
            _ => Some(self.item_weight(g)).filter(|w| *w >= 0.0),
        };
        out.push(weight.map_or_else(String::new, |w| format!("{w:.2}")));
        out.push(when(is(&[b"FACT"]), &|| every(b"XNAM", &|d| Some(format!("{} {}", form(d, 0)?, u32_at(d, 4)? as i32)))));
        let broken: [&[u8; 4]; 21] = [
            b"ALCH", b"APPA", b"MSTT", b"PROJ", b"TACT", b"INGR", b"SCRL", b"AMMO", b"FLOR", b"FURN", b"KEYM", b"NPC_", b"ACTI", b"ARMO", b"BOOK", b"CONT",
            b"DOOR", b"LIGH", b"MISC", b"WEAP", b"SLGM",
        ];
        out.push(when(is(&broken), &|| match (u32_at(data(b"DEST"), 0), data(b"DEST").get(4)) {
            (Some(health), Some(stages)) => format!("{} {stages}", health as i32),
            _ => NONE.into(),
        }));
        out.push(when(is(&[b"CAMS", b"EXPL", b"HAZD"]), &|| form(data(b"MNAM"), 0).unwrap_or_default()));
        out.push(when(is(&[b"NPC_", b"RACE"]), &|| link(b"WNAM")));
        out
    }
}
