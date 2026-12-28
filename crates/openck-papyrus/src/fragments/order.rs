//! Order of quest stages and scene phases in VMAD, as the CK does it (docs/formats/papyrus.md, "VMAD").
//!
//! The CK keeps quest fragments in a hash table by stage number, and within a stage in a similar table by journal entry
//! number; scene fragments in a table by phase number. In VMAD they are written by walking the table slots. The hash is
//! CRC32 of the number's four bytes (initial value 0, no final XOR), the slot is the low bits of the hash; on a
//! collision
//! the new element takes the highest free slot, and the table doubles from 8 when full. Where colliding numbers end up
//! depends on the edit history, so the order cannot be repeated exactly; [`ck_order`] is the order of a table filled in
//! ascending order: this matches 83 % of quests and 96 % of scenes in the set.

/// CRC32 (polynomial 0xEDB88320) of the bytes of `v` with initial value 0 and no final XOR, like the CK key hash.
fn crc_u32(v: u32) -> u32 {
    let mut c = 0u32;
    for b in v.to_le_bytes() {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    c
}

/// The CK hash table with open addressing and chains in free slots: slot order only.
struct Table {
    slots: Vec<Option<u32>>,
    next: Vec<Option<usize>>,
    free: usize,
    size: usize,
}

impl Table {
    fn new() -> Self {
        Table { slots: Vec::new(), next: Vec::new(), free: 0, size: 0 }
    }

    fn home(&self, k: u32) -> usize {
        crc_u32(k) as usize & (self.slots.len() - 1)
    }

    fn grow(&mut self) {
        let old: Vec<u32> = self.slots.iter().flatten().copied().collect();
        let cap = if self.slots.is_empty() { 8 } else { self.slots.len() * 2 };
        self.slots = vec![None; cap];
        self.next = vec![None; cap];
        self.free = cap;
        self.size = 0;
        for k in old {
            self.insert(k);
        }
    }

    fn take_free(&mut self) -> usize {
        loop {
            self.free -= 1;
            if self.slots[self.free].is_none() {
                return self.free;
            }
        }
    }

    fn insert(&mut self, k: u32) {
        if self.size == self.slots.len() {
            self.grow();
        }
        let i = self.home(k);
        match self.slots[i] {
            None => {
                self.slots[i] = Some(k);
                self.next[i] = None;
            }
            Some(there) => {
                let f = self.take_free();
                let home = self.home(there);
                if home == i {
                    // The same slot: the new element joins the chain right after the head.
                    self.slots[f] = Some(k);
                    self.next[f] = self.next[i];
                    self.next[i] = Some(f);
                } else {
                    // The slot is taken by an element of another chain: that element moves to a free slot.
                    let mut p = home;
                    while self.next[p] != Some(i) {
                        p = self.next[p].expect("цепочка ведёт к занятому слоту");
                    }
                    self.slots[f] = Some(there);
                    self.next[f] = self.next[i];
                    self.next[p] = Some(f);
                    self.slots[i] = Some(k);
                    self.next[i] = None;
                }
            }
        }
        self.size += 1;
    }
}

/// Order of the numbers `keys` (without repeats) in a CK table filled in ascending order.
pub fn ck_order(keys: &[u32]) -> Vec<u32> {
    let mut sorted = keys.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut t = Table::new();
    for k in sorted {
        t.insert(k);
    }
    t.slots.into_iter().flatten().collect()
}

/// Where to insert a new number `new` among `have` (in their current order): right after the closest one that precedes
/// it
/// in [`ck_order`]; if there is none, at the start.
pub(crate) fn place(have: &[u32], new: u32) -> usize {
    let mut all = have.to_vec();
    all.push(new);
    let order = ck_order(&all);
    let at = order.iter().position(|k| *k == new).expect("новый номер в порядке есть");
    order[..at]
        .iter()
        .rev()
        .find_map(|k| have.iter().position(|h| h == k))
        .map_or(0, |i| i + 1)
}
