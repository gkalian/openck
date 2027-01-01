//! Binding fragments in a record's VMAD as the CK does: each fragment has `unknown` = 1 and the script = the fragment
//! file, fragment data version 2 (as in all 19,284 fragments of the set).

use openck_lang::tr;
use crate::vmad::{
    EventFragments, Fragment as VFragment, Fragments, PerkFragment, PerkFragments, PhaseFragment,
    QuestFragment, QuestFragments, SceneFragments, Script, Vmad,
};

use crate::fragments::{Kind, order};

/// The place of a new fragment with key `key` among fragments with keys `keys`, grouped by key. If the key already
/// exists, `inner` picks the place within the group by the positions of its fragments; otherwise the group goes in CK
/// order.
fn group_place(keys: &[u32], key: u32, inner: impl FnOnce(&[usize]) -> usize) -> usize {
    let pos: Vec<usize> = (0..keys.len()).filter(|&i| keys[i] == key).collect();
    if !pos.is_empty() {
        return inner(&pos);
    }
    let mut groups: Vec<u32> = Vec::new();
    for k in keys {
        if !groups.contains(k) {
            groups.push(*k);
        }
    }
    let j = order::place(&groups, key);
    match groups.get(j) {
        Some(next) => keys.iter().position(|k| k == next).unwrap_or(keys.len()),
        None => keys.len(),
    }
}

/// Where a fragment is bound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    /// INFO: start of the response.
    InfoBegin,
    /// INFO: end of the response.
    InfoEnd,
    PackageBegin,
    PackageEnd,
    PackageChange,
    SceneBegin,
    SceneEnd,
    /// A scene phase: `on_completion` means on completion, otherwise on start.
    Phase { phase: u32, on_completion: bool },
    /// A timer of a scene by the number of its action (`INAM`): it runs when the time is over.
    Timer { action: u32 },
    /// A quest stage and the journal entry index in it.
    Stage { stage: u32, log_entry: u32 },
    /// A perk entry point by index.
    PerkEntry { index: u32 },
}

impl Slot {
    pub fn kind(self) -> Kind {
        match self {
            Slot::InfoBegin | Slot::InfoEnd => Kind::Info,
            Slot::PackageBegin | Slot::PackageEnd | Slot::PackageChange => Kind::Package,
            Slot::SceneBegin | Slot::SceneEnd | Slot::Phase { .. } | Slot::Timer { .. } => Kind::Scene,
            Slot::Stage { .. } => Kind::Quest,
            Slot::PerkEntry { .. } => Kind::Perk,
        }
    }

    /// The event bit in `flags` of INFO, PACK, SCEN.
    fn event_bit(self) -> Option<u8> {
        Some(match self {
            Slot::InfoBegin | Slot::PackageBegin | Slot::SceneBegin => 1,
            Slot::InfoEnd | Slot::PackageEnd | Slot::SceneEnd => 2,
            Slot::PackageChange => 4,
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum BindError {
    #[error("{}", tr!("the record already has fragments in script {have}, but {want} is being attached",
        "у записи уже есть фрагменты в скрипте {have}, а привязываем к {want}"))]
    OtherFile { have: String, want: String },
    #[error("{}", tr!("the fragments of the record are of another type: {have:?}, the slot is for {want:?}",
        "фрагменты записи другого типа: {have:?}, слот для {want:?}"))]
    WrongKind { have: Kind, want: Kind },
}

fn empty(kind: Kind, file: &[u8]) -> Fragments {
    let ev = EventFragments {
        version: 2,
        flags: 0,
        file: file.to_vec(),
        fragments: Vec::new(),
    };
    match kind {
        Kind::Info => Fragments::Info(ev),
        Kind::Package => Fragments::Pack(ev),
        Kind::Scene => Fragments::Scene(SceneFragments {
            events: ev,
            phases: Vec::new(),
        }),
        Kind::Perk => Fragments::Perk(PerkFragments {
            version: 2,
            file: file.to_vec(),
            fragments: Vec::new(),
        }),
        Kind::Quest => Fragments::Quest(QuestFragments {
            version: 2,
            file: file.to_vec(),
            fragments: Vec::new(),
            aliases: Some(Vec::new()),
        }),
    }
}

fn file_mut(f: &mut Fragments) -> &mut Vec<u8> {
    match f {
        Fragments::Info(e) | Fragments::Pack(e) => &mut e.file,
        Fragments::Scene(s) => &mut s.events.file,
        Fragments::Perk(p) => &mut p.file,
        Fragments::Quest(q) => &mut q.file,
    }
}

/// Event: fragments follow bit order. Return the old function if the slot was taken.
fn set_event(e: &mut EventFragments, bit: u8, file: &[u8], function: &str) -> Option<String> {
    let at = (e.flags & (bit - 1)).count_ones() as usize;
    let f = VFragment {
        unknown: 1,
        script: file.to_vec(),
        function: function.as_bytes().to_vec(),
    };
    if e.flags & bit != 0 {
        let old = std::mem::replace(&mut e.fragments[at], f);
        Some(String::from_utf8_lossy(&old.function).into_owned())
    } else {
        e.flags |= bit;
        e.fragments.insert(at, f);
        None
    }
}

fn clear_event(e: &mut EventFragments, bit: u8) -> Option<String> {
    if e.flags & bit == 0 {
        return None;
    }
    let at = (e.flags & (bit - 1)).count_ones() as usize;
    e.flags &= !bit;
    let old = e.fragments.remove(at);
    Some(String::from_utf8_lossy(&old.function).into_owned())
}

/// Bind function `function` of script `file` to a record slot. Creates the fragment data and the script
/// entry in the VMAD list if they are missing. Returns the function that was in the slot before.
/// A new quest stage, journal entry and scene phase go where the CK hash table would put them
/// ([`crate::fragments::ck_order`]); other fragments do not move.
pub fn bind(vmad: &mut Vmad, slot: Slot, file: &str, function: &str) -> Result<Option<String>, BindError> {
    let kind = slot.kind();
    let fb = file.as_bytes();
    let fr = vmad.fragments.get_or_insert_with(|| empty(kind, fb));
    let have = Kind::of_fragments(fr);
    if have != kind {
        return Err(BindError::WrongKind { have, want: kind });
    }
    let cur = file_mut(fr);
    if cur.is_empty() {
        *cur = fb.to_vec();
    } else if !cur.eq_ignore_ascii_case(fb) {
        return Err(BindError::OtherFile {
            have: String::from_utf8_lossy(cur).into_owned(),
            want: file.into(),
        });
    }
    let fname = || function.as_bytes().to_vec();
    let old = match (fr, slot) {
        (Fragments::Info(e) | Fragments::Pack(e), s) => set_event(e, s.event_bit().unwrap(), fb, function),
        (Fragments::Scene(sc), Slot::Phase { .. } | Slot::Timer { .. }) => {
            let (phase, flags) = phase_key(slot);
            let new = PhaseFragment {
                flags,
                phase,
                unknown: 1,
                script: fb.to_vec(),
                function: fname(),
            };
            match sc.phases.iter_mut().find(|p| p.phase == phase && p.flags == flags) {
                Some(p) => Some(String::from_utf8_lossy(&std::mem::replace(p, new).function).into_owned()),
                None => {
                    // Timers stand before phases, each with numbers of their own.
                    let timers = sc.phases.iter().filter(|p| p.flags == 0).count();
                    let (from, of) = if flags == 0 { (0, &sc.phases[..timers]) } else { (timers, &sc.phases[timers..]) };
                    let keys: Vec<u32> = of.iter().map(|p| p.phase).collect();
                    // Within one phase, OnStart comes before OnCompletion.
                    let at = group_place(&keys, phase, |pos| if flags == 2 { pos[pos.len() - 1] + 1 } else { pos[0] });
                    sc.phases.insert(from + at, new);
                    None
                }
            }
        }
        (Fragments::Scene(sc), s) => set_event(&mut sc.events, s.event_bit().unwrap(), fb, function),
        (Fragments::Quest(q), Slot::Stage { stage, log_entry }) => {
            let new = QuestFragment {
                stage,
                log_entry,
                unknown: 1,
                script: fb.to_vec(),
                function: fname(),
            };
            match q.fragments.iter_mut().find(|f| f.stage == stage && f.log_entry == log_entry) {
                Some(f) => Some(String::from_utf8_lossy(&std::mem::replace(f, new).function).into_owned()),
                None => {
                    let keys: Vec<u32> = q.fragments.iter().map(|f| f.stage).collect();
                    let at = group_place(&keys, stage, |pos| {
                        let logs: Vec<u32> = pos.iter().map(|&i| q.fragments[i].log_entry).collect();
                        let j = order::place(&logs, log_entry);
                        pos.get(j).copied().unwrap_or(pos[pos.len() - 1] + 1)
                    });
                    q.fragments.insert(at, new);
                    None
                }
            }
        }
        (Fragments::Perk(p), Slot::PerkEntry { index }) => {
            let new = PerkFragment {
                index,
                unknown: 1,
                script: fb.to_vec(),
                function: fname(),
            };
            match p.fragments.iter().position(|f| f.index >= index) {
                Some(i) if p.fragments[i].index == index => {
                    Some(String::from_utf8_lossy(&std::mem::replace(&mut p.fragments[i], new).function).into_owned())
                }
                Some(i) => {
                    p.fragments.insert(i, new);
                    None
                }
                None => {
                    p.fragments.push(new);
                    None
                }
            }
        }
        _ => unreachable!("тип проверен выше"),
    };
    if vmad.script(file).is_none() {
        vmad.scripts.push(Script {
            name: fb.to_vec(),
            flags: 0,
            properties: Vec::new(),
        });
    }
    Ok(old)
}

/// The number and the flags of a fragment in the list of phases of a scene.
fn phase_key(slot: Slot) -> (u32, u8) {
    match slot {
        Slot::Phase { phase, on_completion } => (phase, if on_completion { 2 } else { 1 }),
        Slot::Timer { action } => (action, 0),
        _ => unreachable!("not of the list"),
    }
}

/// Unbind a fragment from a slot; return the function name. The script and the function in the PSC are not touched: the
/// caller removes them ([`crate::fragments::Source::remove_fragment`]) if the function is no longer needed anywhere.
pub fn unbind(vmad: &mut Vmad, slot: Slot) -> Option<String> {
    let name = |f: &[u8]| String::from_utf8_lossy(f).into_owned();
    let fr = vmad.fragments.as_mut()?;
    if Kind::of_fragments(fr) != slot.kind() {
        return None;
    }
    match (fr, slot) {
        (Fragments::Info(e) | Fragments::Pack(e), s) => clear_event(e, s.event_bit()?),
        (Fragments::Scene(sc), Slot::Phase { .. } | Slot::Timer { .. }) => {
            let (phase, flags) = phase_key(slot);
            let i = sc.phases.iter().position(|p| p.phase == phase && p.flags == flags)?;
            Some(name(&sc.phases.remove(i).function))
        }
        (Fragments::Scene(sc), s) => clear_event(&mut sc.events, s.event_bit()?),
        (Fragments::Quest(q), Slot::Stage { stage, log_entry }) => {
            let i = q.fragments.iter().position(|f| f.stage == stage && f.log_entry == log_entry)?;
            Some(name(&q.fragments.remove(i).function))
        }
        (Fragments::Perk(p), Slot::PerkEntry { index }) => {
            let i = p.fragments.iter().position(|f| f.index == index)?;
            Some(name(&p.fragments.remove(i).function))
        }
        _ => None,
    }
}
