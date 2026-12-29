//! Scripts attached to a form (`VMAD`) for the form windows: what properties a script has and what may stand in them.

use openck_esp::Sig;
use openck_lang::{pick, tr};
use openck_papyrus::pex::Library;
use openck_papyrus::vmad::{Object, Value, Vmad, forms_of_type};
use openck_plugins::GlobalId;

use crate::{Form, Result, Session, other};

/// What a property holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropKind {
    String,
    Int,
    Float,
    Bool,
    /// Forms of these types; none listed means any.
    Form(Vec<Sig>),
    Alias,
}

/// A property as its script declares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropInfo {
    pub name: String,
    /// As in the source: `Quest[]`.
    pub ty: String,
    pub doc: String,
    pub kind: PropKind,
    pub array: bool,
}

impl PropInfo {
    /// The value the property gets when it is first edited.
    pub fn empty(&self) -> Value {
        match (&self.kind, self.array) {
            (PropKind::String, false) => Value::String(Vec::new()),
            (PropKind::Int, false) => Value::Int(0),
            (PropKind::Float, false) => Value::Float(0.0),
            (PropKind::Bool, false) => Value::Bool(0),
            (PropKind::Form(_), false) => Value::Object(Object::form(0)),
            (PropKind::Alias, false) => Value::Object(Object { form: 0, alias: 0, unused: 0 }),
            (PropKind::String, true) => Value::Strings(Vec::new()),
            (PropKind::Int, true) => Value::Ints(Vec::new()),
            (PropKind::Float, true) => Value::Floats(Vec::new()),
            (PropKind::Bool, true) => Value::Bools(Vec::new()),
            (PropKind::Form(_) | PropKind::Alias, true) => Value::Objects(Vec::new()),
        }
    }

    /// Whether a stored value is of the declared type.
    pub fn fits(&self, v: &Value) -> bool {
        self.empty().type_code() == v.type_code()
    }
}

impl Form {
    /// The scripts of the form, with FormIDs global; empty if there are none.
    pub fn vmad(&self) -> Result<Vmad> {
        let Some(path) = self.path(b"VMAD") else { return other(tr!("{} cannot have scripts",
            "у {} не бывает скриптов", self.sig)) };
        let here = self.value.items.iter().any(|it| it.path().is_some_and(|p| *p == path));
        match self.bytes(b"VMAD") {
            Some(b) => match Vmad::decode(&b, self.sig) {
                Ok(v) if v.encode() == b => Ok(v),
                Ok(_) => other(pick("the scripts are not written the way the CK writes them",
                    "скрипты записаны не так, как их пишет CK")),
                Err(e) => other(e.to_string()),
            },
            None if here => other(pick("the VMAD subrecord is not decoded", "подзапись VMAD не разбирается")),
            None => Ok(Vmad { version: 5, object_format: 2, ..Vmad::default() }),
        }
    }

    /// Write the scripts; nothing attached leaves no subrecord.
    pub fn set_vmad(&mut self, v: &Vmad) -> Result<()> {
        if v.scripts.is_empty() && v.fragments.is_none() && v.tail.is_empty() {
            return self.set_bytes(b"VMAD", None);
        }
        self.set_bytes(b"VMAD", Some(&v.encode()))
    }
}

impl Session {
    /// The properties of a script and its parents that the editor may set. `false` if a compiled script is missing.
    pub fn script_props(&self, script: &str) -> (Vec<PropInfo>, bool) {
        let lib = Library::new(&self.fs);
        let (chain, whole) = lib.chain(script);
        let mut out: Vec<PropInfo> = Vec::new();
        for p in chain.iter().flat_map(|c| &c.properties) {
            if p.read_only || p.has_flag("hidden") || out.iter().any(|x| x.name.eq_ignore_ascii_case(&p.name)) {
                continue;
            }
            let kind = match p.ty.to_ascii_lowercase().as_str() {
                "string" => PropKind::String,
                "int" => PropKind::Int,
                "float" => PropKind::Float,
                "bool" => PropKind::Bool,
                _ => match forms_of_type(&lib, p.base_type()) {
                    Some(sigs) => PropKind::Form(sigs),
                    None => PropKind::Alias,
                },
            };
            out.push(PropInfo { name: p.name.clone(), ty: p.ty.clone(), doc: p.doc.clone(), kind, array: p.is_array() });
        }
        out.sort_by_key(|p| p.name.to_lowercase());
        (out, whole)
    }

    /// The form of one of the types with this editor ID, as Auto-Fill looks for it.
    pub fn form_named(&mut self, sigs: &[Sig], name: &str) -> Option<GlobalId> {
        sigs.iter().find_map(|&sig| self.rows(sig).iter().find(|r| r.edid.eq_ignore_ascii_case(name)).map(|r| r.form))
    }

    /// What Auto-Fill of the CK puts into a property: a form or, failing that, an alias of the quest `owner` belongs to
    /// (its number is the second one). The name may begin with `p`, that of an alias also with `Alias_`.
    pub fn auto_fill(&mut self, p: &PropInfo, owner: GlobalId) -> Option<(GlobalId, i16)> {
        if p.array {
            return None;
        }
        let short = p.name.strip_prefix(['p', 'P']).filter(|n| !n.is_empty());
        let sigs = match &p.kind {
            PropKind::Form(sigs) => sigs,
            PropKind::Alias => {
                let quest = self.quest_with(owner)?;
                let all = self.aliases_of(&self.open_form(quest).ok()?);
                let location = match p.ty.to_ascii_lowercase().as_str() {
                    "referencealias" => Some(false),
                    "locationalias" => Some(true),
                    _ => None,
                };
                let bare = p.name.get(..6).filter(|x| x.eq_ignore_ascii_case("Alias_")).map(|_| &p.name[6..]);
                let found = [Some(&p.name[..]), bare, short].into_iter().flatten().find_map(|n| all.iter().find(|a| a.name.eq_ignore_ascii_case(n)))?;
                return location.is_none_or(|l| l == found.location).then_some((quest, found.id as i16));
            }
            _ => return None,
        };
        let sigs = sigs.clone();
        let g = self.form_named(&sigs, &p.name).or_else(|| self.form_named(&sigs, short?))?;
        Some((g, -1))
    }

    /// The quest a form is a part of.
    fn quest_with(&self, g: GlobalId) -> Option<GlobalId> {
        let link: &[u8; 4] = match &self.sig_of(g)?.0 {
            b"QUST" => return Some(g),
            b"INFO" => return self.quest_of_info(g),
            b"SCEN" => b"PNAM",
            b"DIAL" | b"PACK" => b"QNAM",
            _ => return None,
        };
        self.open_form(g).ok()?.ids(link).into_iter().find(|q| q.0 != 0)
    }

    /// A form by a FormID or, among `sigs`, an editor ID as typed.
    pub fn form_typed(&mut self, sigs: &[Sig], text: &str) -> Option<GlobalId> {
        let t = text.trim();
        // The player is not in the files.
        let player = t.eq_ignore_ascii_case("PlayerRef") || u32::from_str_radix(t, 16) == Ok(0x14);
        if player && sigs.contains(&Sig(*b"REFR")) {
            return Some(GlobalId(0x14));
        }
        let hex = t.trim_start_matches("0x");
        if hex.len() == 8
            && let Ok(id) = u32::from_str_radix(hex, 16)
        {
            let g = GlobalId(id);
            let sig = self.set.winner(g).map(|(_, r)| r.sig());
            return sig.filter(|x| sigs.is_empty() || sigs.contains(x)).map(|_| g);
        }
        self.form_named(sigs, t)
    }
}
