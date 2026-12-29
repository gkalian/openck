//! Merging plugins of a set into one: a common master list, renumbering own forms when numbers
//! collide, translating all references, overrides by load order (the later one wins), a new TES4.
//! Moving files named by the plugin name and FormID (voice, FaceGen) and the contents of the members'
//! archives: [`assets`].
//!
//! The rules are in docs/formats/merge.md.

pub mod assets;
mod build;
pub mod strings;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};

use openck_esp::{FormId, Plugin, RecordFlags, Sig};
use openck_lang::{pick, tr};
use openck_plugins::{GlobalId, PluginSet};

pub use build::{merge, merge_localized};
pub use strings::{LocalStrings, Mode};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Esl(#[from] crate::esl::Error),
    #[error(transparent)]
    Data(#[from] openck_data::Error),
    #[error(transparent)]
    Bsa(#[from] openck_data::bsa::Error),
    #[error("{}", tr!("input/output: {_0}", "ввод-вывод: {_0}"))]
    Io(#[from] std::io::Error),
    #[error("{}", tr!("nothing to merge: at least two plugins are needed", "нечего сливать: нужно хотя бы два плагина"))]
    TooFew,
    #[error("{}", tr!("{_0}: a localized plugin (strings in .strings) is merged with merge_localized",
        "{_0}: локализованный плагин (строки в .strings) — сливать через merge_localized"))]
    Localized(String),
    #[error("{}", tr!("{_0}: localized, but there are no string tables in Data",
        "{_0}: локализованный, но таблиц строк в Data нет"))]
    NoStrings(String),
    #[error("{}", tr!("{_0} is not in the loaded plugins", "{_0} нет в наборе"))]
    NotInSet(String),
    #[error("{}", tr!("too many own forms: no object IDs are left", "слишком много своих форм: object ID кончились"))]
    OutOfIds,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Merge settings.
#[derive(Clone, Debug)]
pub struct Options {
    /// The result's file name, for example `MyMerge.esp`.
    pub name: String,
    /// Set the ESM flag.
    pub esm: bool,
    /// SNAM (description). `None` means "Merge: A, B".
    pub description: Option<String>,
}

/// An overridden version of a form: its edits are lost, a later member's record won.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub form: GlobalId,
    pub sig: Sig,
    /// The member whose record stayed.
    pub winner: usize,
    /// Members whose records of this form are overridden (in load order).
    pub losers: Vec<usize>,
    /// A form of a master (not a member) that several members edited. Otherwise a later member
    /// edits an earlier member's form, which is a normal override.
    pub master_form: bool,
    /// Records of all versions are identical: nothing to lose.
    pub identical: bool,
    /// The versions were merged rather than replaced (NAVI: the navmeshes of all members).
    pub combined: bool,
}

/// A renumbered form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renumbered {
    pub member: usize,
    pub sig: Sig,
    /// Object ID in the member and in the result.
    pub old: u32,
    pub new: u32,
}

/// Where a member's master index points in the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// The result's master with this index.
    Master(u32),
    /// Another (or the same) member.
    Member(usize),
}

/// The merge result.
#[derive(Clone, Debug)]
pub struct Merged {
    pub name: String,
    pub plugin: Plugin,
    /// Members (indices in the set) in load order.
    pub members: Vec<usize>,
    /// The result's masters (indices in the set) in load order.
    pub masters: Vec<usize>,
    pub renumbered: Vec<Renumbered>,
    pub conflicts: Vec<Conflict>,
    /// Plugins of the set outside the merge that have a member among their masters: they must switch the master to the
    /// result and translate FormIDs.
    pub dependents: Vec<String>,
    /// What is worth checking after merging (NAVI with different NVPP and so on).
    pub warnings: Vec<String>,
    /// String tables, if the result is localized (`merge_localized`); write them with `LocalStrings::write`.
    pub strings: Option<LocalStrings>,
    /// (member, object ID) → object ID in the result, for all own forms of the members.
    objects: HashMap<(usize, u32), u32>,
    /// For a member: its master index → where it points in the result.
    targets: HashMap<usize, Vec<Target>>,
    /// For a member: whether it is light (object ID is 12 bits).
    light: HashSet<usize>,
}

impl Merged {
    /// The "this file" index in the result.
    pub fn own_index(&self) -> u32 {
        self.masters.len() as u32
    }

    /// Object ID in the result of an own form of member `member`.
    pub fn new_object(&self, member: usize, object: u32) -> Option<u32> {
        self.objects.get(&(member, object)).copied()
    }

    /// A FormID in the records of member `member` (local) → FormID in the result. Zero does not change.
    /// A master index larger than the number of masters ("this file" in some Bethesda files) counts as
    /// own if such an own form exists; otherwise the number stays as it was.
    pub fn map_local(&self, member: usize, id: u32) -> u32 {
        if id == 0 {
            return 0;
        }
        let own = self.own_index() << 24;
        let Some(t) = self.targets.get(&member) else {
            return id;
        };
        let mi = (id >> 24) as usize;
        let obj = id & 0x00FF_FFFF;
        let to_member = |m: usize| {
            let o = if self.light.contains(&m) {
                obj & 0xFFF
            } else {
                obj
            };
            own | self.new_object(m, o).unwrap_or(o)
        };
        match t.get(mi) {
            Some(Target::Master(i)) => (i << 24) | obj,
            Some(Target::Member(m)) => to_member(*m),
            None if mi == t.len() => to_member(member),
            None => match self.new_object(member, obj) {
                Some(n) => own | n,
                None => id,
            },
        }
    }

    /// A global FormID of the set → a local FormID of the result; `None` means the form is not from the result's
    /// masters and not from the members.
    pub fn map_global(&self, set: &PluginSet, g: GlobalId) -> Option<u32> {
        for &m in &self.members {
            if let Some(l) = set.to_local(m, g) {
                return Some(self.map_local(m, l.0));
            }
        }
        None
    }
}

/// Whether a form is the plugin's own: the master index is not less than the number of masters.
pub(crate) fn is_own(id: FormId, masters: usize) -> bool {
    id.master_index() as usize >= masters
}

pub(crate) fn localized(p: &Plugin) -> bool {
    p.flags().has(RecordFlags::LOCALIZED)
}

/// A summary for the log: how many conflicts of each kind.
pub fn conflict_summary(m: &Merged) -> BTreeMap<&'static str, usize> {
    let mut out = BTreeMap::new();
    for c in &m.conflicts {
        let k = match (c.master_form, c.identical) {
            _ if c.combined => pick("NAVI: the navmeshes of the source plugins are joined",
                "NAVI: навмеши участников объединены"),
            (true, false) => pick("a form of a master, the edits differ", "форма мастера, правки разные"),
            (true, true) => pick("a form of a master, the edits are the same", "форма мастера, правки одинаковые"),
            (false, _) => pick("a form of a source plugin, edited by a later one",
                "форма участника, правит поздний участник"),
        };
        *out.entry(k).or_default() += 1;
    }
    out
}
