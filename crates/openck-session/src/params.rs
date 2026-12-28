//! What the parameters of conditions are chosen from: stages of a quest, conditional variables of scripts, members of
//! the events of the Story Manager (docs/ck/form-windows.md#условия).

use openck_esp::Sig;
use openck_papyrus::pex::{Library, Pex, pex_path, property_flag};
use openck_papyrus::vmad::Vmad;
use openck_plugins::GlobalId;

use crate::folders::find;
use crate::{Form, Session};

/// What a member of an event is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    Ref,
    Form,
    Location,
    Value,
    Keyword,
}

use MemberKind::{Form as F, Keyword as K, Location as L, Ref as R, Value as V};

/// A member: what it is, its name, its code.
pub type EventMember = (MemberKind, &'static str, &'static [u8; 2]);

/// The members of the events as the CK names them.
#[rustfmt::skip]
const EVENTS: [(&[u8; 4], &[EventMember]); 30] = [
    (b"ADCR", &[(R, "Victim", b"R1"), (R, "Criminal", b"R2"), (F, "CrimeFaction", b"F1"), (V, "GoldValue", b"V1"), (V, "iCrimeType", b"V2")]),
    (b"ADIA", &[(L, "Location", b"L1"), (R, "Actor 1", b"R1"), (R, "Actor 2", b"R2")]),
    (b"AFAV", &[(L, "Location", b"L1"), (R, "Actor", b"R1")]),
    (b"AHEL", &[(L, "Location", b"L1"), (R, "Actor 1", b"R1"), (R, "Actor 2", b"R2")]),
    (b"AIPL", &[(R, "OwnerRef", b"R1"), (R, "OriginalContainer", b"R2"), (L, "Location", b"L1"), (F, "ObjectForm", b"F1"), (V, "AquireType", b"V1")]),
    (b"ARRT", &[(R, "ArestingGuard", b"R1"), (R, "Criminal", b"R2"), (L, "Location", b"L1"), (V, "iCrimeType", b"V1")]),
    (b"ASSU", &[(R, "Victim", b"R1"), (R, "Attacker", b"R2"), (L, "Location", b"L1"), (V, "Crime", b"V1")]),
    (b"BRIB", &[(R, "Actor", b"R1"), (V, "Gold Value", b"V1")]),
    (b"CAST", &[(R, "CastingActor", b"R1"), (R, "SpellTarget", b"R2"), (L, "Location", b"L1"), (F, "SpellForm", b"F1")]),
    (b"CHRR", &[(R, "NPC 1", b"R1"), (R, "NPC 2", b"R2"), (V, "Old Relationship", b"V1"), (V, "New Relationship", b"V2")]),
    (b"CLOC", &[(R, "Actor", b"R1"), (L, "Old Location", b"L1"), (L, "New Location", b"L2")]),
    (b"CRFT", &[(R, "Workbench", b"R1"), (L, "BenchLocation", b"L1"), (F, "CreatedObject", b"O1")]),
    (b"CURE", &[(F, "Infection", b"F1")]),
    (b"DEAD", &[(R, "Actor", b"R1"), (R, "Dead Actor", b"R2"), (L, "Location", b"L1")]),
    (b"ESJA", &[(L, "Location", b"L1"), (F, "pCrimeGroup", b"F1")]),
    (b"FLAT", &[(R, "Actor", b"R1")]),
    (b"INFC", &[(R, "Transmitting Actor", b"R1"), (F, "Infection", b"F1")]),
    (b"INTM", &[(R, "Actor", b"R1")]),
    (b"JAIL", &[(R, "hGuard", b"R1"), (F, "pCrimeGroup", b"F1"), (L, "Location", b"L1"), (V, "Crime Gold", b"V1")]),
    (b"KILL", &[(R, "Victim", b"R1"), (R, "Killer", b"R2"), (L, "Location", b"L1"), (V, "Crime Status", b"V1"), (V, "Relationship Rank to Killer Before Death", b"V2")]),
    (b"LEVL", &[(V, "New Level", b"V1")]),
    (b"LOCK", &[(R, "Actor", b"R1"), (R, "Lock Object", b"R2")]),
    (b"NVPE", &[(R, "Actor", b"R1"), (F, "Voice Power", b"F1")]),
    (b"PFIN", &[(R, "hCriminal", b"R1"), (R, "hGuard", b"R2"), (F, "pCrimeGroup", b"F1"), (V, "Crime Gold", b"V1")]),
    (b"PRFV", &[(R, "Actor", b"R1")]),
    (b"REMP", &[(R, "OwnerRef", b"R1"), (R, "ItemRef", b"R2"), (L, "Location", b"L1"), (F, "ObjectForm", b"F1"), (V, "RemoveType", b"V1")]),
    (b"SCPT", &[(K, "Keyword", b"K1"), (L, "Location", b"L1"), (R, "Ref 1", b"R1"), (R, "Ref 2", b"R2"), (V, "Value 1", b"V1"), (V, "Value 2", b"V2")]),
    (b"SKIL", &[(V, "Skill", b"V1")]),
    (b"STIJ", &[(L, "Location", b"L1"), (F, "pCrimeGroup", b"F1"), (V, "Crime Gold", b"V1"), (V, "Days Jail", b"V2")]),
    (b"TRES", &[(R, "Victim", b"R1"), (R, "Trespasser", b"R2"), (L, "Location", b"L1"), (V, "Crime", b"V1")]),
];

pub fn event_members(event: [u8; 4]) -> &'static [EventMember] {
    EVENTS.iter().find(|e| *e.0 == event).map_or(&[], |e| e.1)
}

impl Session {
    /// The numbers of the stages of a quest, in their order.
    pub fn stages_of(&self, quest: GlobalId) -> Vec<u16> {
        let Some((_, f)) = self.shown_fields(quest) else { return Vec::new() };
        f.iter().filter(|x| x.sig == Sig(*b"INDX")).filter_map(|x| Some(u16::from_le_bytes(x.data.get(..2)?.try_into().ok()?))).collect()
    }

    /// The event the conditions of a form are checked for: of its quest, or of the node of the Story Manager.
    pub fn event_for(&self, form: &Form) -> Option<[u8; 4]> {
        let quest = match &form.sig.0 {
            b"QUST" => return event(form.bytes(b"ENAM")),
            b"SMEN" | b"SMBN" | b"SMQN" => {
                let all = self.story().ok()?;
                return all.event_of(form.form);
            }
            b"INFO" => self.quest_of_info(form.form),
            b"PACK" => form.link(b"QNAM"),
            b"SCEN" => form.link(b"PNAM"),
            _ => None,
        }?;
        let (_, f) = self.shown_fields(quest)?;
        // The other ENAM are of the aliases and come after the first stage.
        let head = f.iter().take_while(|x| x.sig != Sig(*b"INDX") && x.sig != Sig(*b"ANAM"));
        event(head.filter(|x| x.sig == Sig(*b"ENAM")).map(|x| x.data.to_vec()).next())
    }

    /// The conditional variables of the scripts of a form; of a reference, those of its base too.
    pub fn conditional_variables(&self, g: GlobalId) -> Vec<String> {
        let base = self.set.winner(g).filter(|(_, r)| crate::is_placed(r.sig())).and_then(|(p, r)| {
            let f = r.fields().ok()?;
            let id = u32::from_le_bytes(find(&f, b"NAME")?.data.get(..4)?.try_into().ok()?);
            Some(self.set.to_global(p, openck_esp::FormId(id)))
        });
        let lib = Library::new(&self.fs);
        let mut out: Vec<String> = Vec::new();
        for g in std::iter::once(g).chain(base) {
            let (Some(sig), Some((_, f))) = (self.sig_of(g), self.shown_fields(g)) else { continue };
            let Some(v) = find(&f, b"VMAD").and_then(|x| Vmad::decode(&x.data, sig).ok()) else { continue };
            for script in &v.scripts {
                for part in lib.chain(&String::from_utf8_lossy(&script.name)).0 {
                    let Some(p) = self.fs.read(&pex_path(&part.name)).ok().flatten().and_then(|b| Pex::decode(&b).ok()) else { continue };
                    let on = |flags| p.flag_names(flags).iter().any(|n| n.eq_ignore_ascii_case("conditional"));
                    for o in &p.objects {
                        let own = o.variables.iter().filter(|x| on(x.user_flags)).map(|x| x.name);
                        // The variable of an auto property may have the flag only on the property.
                        let auto = o.properties.iter().filter(|x| x.flags & property_flag::AUTO != 0 && on(x.user_flags)).filter_map(|x| x.auto_var);
                        for name in own.chain(auto).map(|n| p.text(n)) {
                            if !out.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                                out.push(name);
                            }
                        }
                    }
                }
            }
        }
        out.sort_by_key(|x| x.to_lowercase());
        out
    }
}

fn event(b: Option<Vec<u8>>) -> Option<[u8; 4]> {
    b.and_then(|b| b.get(..4)?.try_into().ok()).filter(|e| *e != [0; 4])
}
