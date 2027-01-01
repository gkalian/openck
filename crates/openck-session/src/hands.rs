//! The list "Equip Type" of Event Data (docs/ck/animations.md#события-атак): what a race may hold in its two hands and the
//! set of clips each pair gets, in the order of the CK.

use openck_mesh::hkx::tables::EquipSet;

/// By the number of the type in the behavior.
const NAMES: [&str; 13] = ["H2H", "1HS", "1HD", "1HA", "1HM", "2HS", "2HA", "Bow", "Staff", "Spell", "Shield", "Torch", "CBow"];
/// The names the CK shows: wrong from the spell on, as its table has the crossbow before it. Its groups are in the order of
/// these, and the numbers of the groups come from that order.
const NAMES_IN_CK: [&str; 13] = ["H2H", "1HS", "1HD", "1HA", "1HM", "2HS", "2HA", "Bow", "Staff", "CBow", "Spell", "Shield", "Torch"];
/// Those that take both hands: two-handed weapons, the bow and the crossbow.
const BOTH: [usize; 4] = [5, 6, 7, 12];

/// A group of pairs that have the same set.
#[derive(Clone, Debug, PartialEq)]
pub struct Hands {
    /// `1HM/Shield 1HA/Shield`: right and left.
    pub name: String,
    /// The number of the set in the file.
    pub set: usize,
}

/// The set for a pair. The only set is always the one; of many the first whose conditions hold. One without conditions
/// does not count, and a variable other than the hands does not matter if the set has attacks.
fn set_of(sets: &[EquipSet], right: i32, left: i32) -> Option<usize> {
    let fits = |s: &EquipSet| {
        !s.needs.is_empty()
            && s.needs.iter().all(|(name, from, to)| match &name.to_ascii_lowercase()[..] {
                "irighthandtype" => (*from..=*to).contains(&right),
                "ilefthandtype" => (*from..=*to).contains(&left),
                _ => !s.attacks.is_empty(),
            })
    };
    sets.iter().position(fits).or((sets.len() == 1).then_some(0))
}

/// The groups of a race by its Equipment Flags (VNAM). The CK keeps them by the project and takes the flags of the first
/// race that has it, so NordRace loses the crossbow because of DefaultRace: that is not repeated.
pub fn hands_of(sets: &[EquipSet], flags: u32) -> Vec<Hands> {
    let may = |i: &usize| flags >> i & 1 != 0;
    let mut table = Table::default();
    for right in (0..NAMES.len()).filter(may) {
        for left in (0..NAMES.len()).filter(may) {
            let fits = if BOTH.contains(&right) { left == right } else { !BOTH.contains(&left) };
            if fits && let Some(i) = set_of(sets, right as i32, left as i32).filter(|i| !sets[*i].attacks.is_empty()) {
                table.insert((right as u32) << 16 | left as u32, i);
            }
        }
    }
    let mut out: Vec<(usize, Vec<u32>)> = Vec::new();
    for (pair, set) in table.entries() {
        match out.iter_mut().find(|h| h.0 == set) {
            Some(h) => h.1.push(pair),
            None => out.push((set, vec![pair])),
        }
    }
    let named = |pairs: &[u32], names: &[&str; 13]| {
        pairs.iter().map(|p| format!("{}/{}", names[(p >> 16) as usize], names[(p & 0xFFFF) as usize])).collect::<Vec<_>>().join(" ")
    };
    out.sort_by_key(|h| named(&h.1, &NAMES_IN_CK).to_lowercase());
    out.into_iter().map(|(set, pairs)| Hands { name: named(&pairs, &NAMES), set }).collect()
}

/// The CK keeps the pairs in a hash table, and its order is seen in the names of the groups.
#[derive(Default)]
struct Table {
    /// The key, the value and the next entry with the same place.
    slots: Vec<Option<(u32, usize, Option<usize>)>>,
    count: usize,
    free: usize,
}

impl Table {
    fn place(&self, key: u32) -> usize {
        let crc = key.to_le_bytes().iter().fold(0u32, |c, b| {
            (0..8).fold(c ^ u32::from(*b), |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 })
        });
        crc as usize & (self.slots.len() - 1)
    }

    fn insert(&mut self, key: u32, value: usize) {
        if self.count == self.slots.len() {
            let size = (self.count * 2).max(8);
            let old = std::mem::replace(&mut self.slots, vec![None; size]);
            (self.count, self.free) = (0, size);
            for (k, v, _) in old.into_iter().flatten() {
                self.insert(k, v);
            }
        }
        self.count += 1;
        let at = self.place(key);
        let Some(there) = self.slots[at] else {
            self.slots[at] = Some((key, value, None));
            return;
        };
        // There is one: the table is not full. They are taken from the end.
        while self.slots[self.free - 1].is_some() {
            self.free -= 1;
        }
        let free = self.free - 1;
        let home = self.place(there.0);
        if home == at {
            self.slots[free] = Some((key, value, there.2));
            self.slots[at] = Some((there.0, there.1, Some(free)));
            return;
        }
        // A guest from another chain moves on.
        self.slots[free] = Some(there);
        let mut before = home;
        while let Some((_, _, Some(next))) = self.slots[before]
            && next != at
        {
            before = next;
        }
        if let Some(s) = &mut self.slots[before] {
            s.2 = Some(free);
        }
        self.slots[at] = Some((key, value, None));
    }

    fn entries(&self) -> impl Iterator<Item = (u32, usize)> + '_ {
        self.slots.iter().flatten().map(|s| (s.0, s.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_mesh::hkx::tables::Attack;

    fn set(right: (i32, i32), left: (i32, i32), attacks: usize) -> EquipSet {
        let needs = vec![("iRightHandType".into(), right.0, right.1), ("iLeftHandType".into(), left.0, left.1)];
        EquipSet { name: String::new(), needs, attacks: vec![Attack { event: "a".into(), mirrored: false, clips: Vec::new() }; attacks] }
    }

    #[test]
    fn groups() {
        let whole = EquipSet { needs: Vec::new(), ..set((0, 0), (0, 0), 1) };
        // A wolf has hands only, and its one set has no conditions.
        assert_eq!(hands_of(std::slice::from_ref(&whole), 0x7FFF_E001), [Hands { name: "H2H/H2H".into(), set: 0 }]);
        // Of many, one without conditions is passed over, and one without attacks takes the pair away.
        let sets = [whole, set((7, 7), (7, 7), 0), set((0, 7), (0, 7), 1)];
        let got: Vec<_> = hands_of(&sets, 0b1010_0001).into_iter().map(|h| (h.name, h.set)).collect();
        assert_eq!(got, [("H2H/H2H 2HS/2HS".to_string(), 2)]);
    }

    /// The sets of DraugrRace that have attacks, and what the CK shows for it (2027-01-02), with the right names.
    #[test]
    fn groups_of_a_draugr() {
        let sets = [(3, 4, 0), (3, 4, 10), (3, 4, 9), (1, 1, 0), (1, 1, 9), (1, 1, 10), (6, 6, 6), (5, 5, 5), (0, 0, 0), (0, 0, 9)];
        let sets = sets.map(|(from, to, left)| set((from, to), (left, left), 1));
        let want = ["1HA/Spell 1HM/Spell", "1HA/H2H 1HM/H2H", "1HA/Shield 1HM/Shield", "1HS/Spell", "1HS/H2H", "1HS/Shield", "2HA/2HA", "2HS/2HS", "H2H/Spell", "H2H/H2H"];
        assert_eq!(hands_of(&sets, 0xFFFF_E6FF).into_iter().map(|h| h.name).collect::<Vec<_>>(), want);
    }
}
