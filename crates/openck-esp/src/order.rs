//! Top group order and inserting new ones (docs/formats/plugin.md#структура-файла).

use crate::{Entry, Group, GroupHeader, GroupType, Plugin, Sig};

/// The order in which the CK writes top groups. It matches the order in `Skyrim.esm` and the
/// `AddGroupOrder` list in xEdit (`wbDefinitionsTES5.pas`); `LENS` and `VOLI` are SSE types, at the end (as in
/// `Dragonborn.esm`). `PLYR` never occurs in files, but its slot is kept.
///
/// A quirk of `Skyrim.esm`: it has **two** `HAZD` top groups (after `PROJ` and before `SNDR`). New
/// records go into the first one, as in the DLC.
pub const TOP_GROUP_ORDER: [Sig; 120] = {
    const NAMES: [&[u8; 4]; 120] = [
        b"GMST", b"KYWD", b"LCRT", b"AACT", b"TXST", b"GLOB", b"CLAS", b"FACT", b"HDPT", b"HAIR",
        b"EYES", b"RACE", b"SOUN", b"ASPC", b"MGEF", b"SCPT", b"LTEX", b"ENCH", b"SPEL", b"SCRL",
        b"ACTI", b"TACT", b"ARMO", b"BOOK", b"CONT", b"DOOR", b"INGR", b"LIGH", b"MISC", b"APPA",
        b"STAT", b"SCOL", b"MSTT", b"PWAT", b"GRAS", b"TREE", b"CLDC", b"FLOR", b"FURN", b"WEAP",
        b"AMMO", b"NPC_", b"PLYR", b"LVLN", b"KEYM", b"ALCH", b"IDLM", b"COBJ", b"PROJ", b"HAZD",
        b"SLGM", b"LVLI", b"WTHR", b"CLMT", b"SPGD", b"RFCT", b"REGN", b"NAVI", b"CELL", b"WRLD",
        b"DIAL", b"QUST", b"IDLE", b"PACK", b"CSTY", b"LSCR", b"LVSP", b"ANIO", b"WATR", b"EFSH",
        b"EXPL", b"DEBR", b"IMGS", b"IMAD", b"FLST", b"PERK", b"BPTD", b"ADDN", b"AVIF", b"CAMS",
        b"CPTH", b"VTYP", b"MATT", b"IPCT", b"IPDS", b"ARMA", b"ECZN", b"LCTN", b"MESG", b"RGDL",
        b"DOBJ", b"LGTM", b"MUSC", b"FSTP", b"FSTS", b"SMBN", b"SMQN", b"SMEN", b"DLBR", b"MUST",
        b"DLVW", b"WOOP", b"SHOU", b"EQUP", b"RELA", b"SCEN", b"ASTP", b"OTFT", b"ARTO", b"MATO",
        b"MOVT", b"SNDR", b"DUAL", b"SNCT", b"SOPM", b"COLL", b"CLFM", b"REVB", b"LENS", b"VOLI",
    ];
    let mut out = [Sig([0; 4]); 120];
    let mut i = 0;
    while i < 120 {
        out[i] = Sig(*NAMES[i]);
        i += 1;
    }
    out
};

/// The type's place in [`TOP_GROUP_ORDER`]; unknown types come after all known ones.
pub fn top_group_rank(sig: Sig) -> usize {
    TOP_GROUP_ORDER
        .iter()
        .position(|&s| s == sig)
        .unwrap_or(TOP_GROUP_ORDER.len())
}

impl Plugin {
    /// The first top group of type `sig`, if any.
    pub fn top_group(&self, sig: Sig) -> Option<&Group> {
        self.entries.iter().find_map(|e| match e {
            Entry::Group(g) if is_top(g, sig) => Some(g),
            _ => None,
        })
    }

    /// The first top group of type `sig`; if there is none, an empty one is created at its place per
    /// [`TOP_GROUP_ORDER`] (before the first existing group with a higher rank). Existing
    /// groups are not reordered, even if the file has a different order.
    pub fn top_group_mut(&mut self, sig: Sig) -> &mut Group {
        let pos = match self
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Group(g) if is_top(g, sig)))
        {
            Some(p) => p,
            None => {
                let rank = top_group_rank(sig);
                let at = self
                    .entries
                    .iter()
                    .position(|e| match e {
                        Entry::Group(g) if g.header.group_type == GroupType::Top => {
                            top_group_rank(g.header.label_sig()) > rank
                        }
                        _ => false,
                    })
                    .unwrap_or(self.entries.len());
                self.entries.insert(
                    at,
                    Entry::Group(Group::new(GroupHeader::new(sig.0, GroupType::Top))),
                );
                at
            }
        };
        match &mut self.entries[pos] {
            Entry::Group(g) => g,
            Entry::Record(_) => unreachable!(),
        }
    }
}

fn is_top(g: &Group, sig: Sig) -> bool {
    g.header.group_type == GroupType::Top && g.header.label_sig() == sig
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FormId, Record, RecordHeader};

    fn plugin_with(tops: &[&[u8; 4]]) -> Plugin {
        Plugin {
            header: Record::new(RecordHeader::new(Sig::TES4, FormId(0)), vec![]),
            entries: tops
                .iter()
                .map(|t| Entry::Group(Group::new(GroupHeader::new(**t, GroupType::Top))))
                .collect(),
        }
    }

    fn labels(p: &Plugin) -> Vec<String> {
        p.entries
            .iter()
            .map(|e| match e {
                Entry::Group(g) => g.header.label_sig().to_string(),
                Entry::Record(r) => r.sig().to_string(),
            })
            .collect()
    }

    #[test]
    fn order_has_no_duplicates() {
        let mut v = TOP_GROUP_ORDER.to_vec();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), TOP_GROUP_ORDER.len());
    }

    #[test]
    fn new_group_goes_to_canonical_place() {
        let mut p = plugin_with(&[b"GMST", b"WEAP", b"CELL"]);
        p.top_group_mut(Sig::new(b"ARMO"));
        p.top_group_mut(Sig::new(b"VOLI"));
        p.top_group_mut(Sig::new(b"KYWD"));
        p.top_group_mut(Sig::new(b"ZZZZ"));
        assert_eq!(
            labels(&p),
            ["GMST", "KYWD", "ARMO", "WEAP", "CELL", "VOLI", "ZZZZ"]
        );
        // an existing one is not duplicated
        p.top_group_mut(Sig::new(b"WEAP"));
        assert_eq!(labels(&p).len(), 7);
    }
}
