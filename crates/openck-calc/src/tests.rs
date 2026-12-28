use openck_esp::{Field, FormId, Record, RecordHeader, Sig};

use crate::{cost, leveled, modt, npc};

#[test]
fn largest_remainder() {
    // Weights and result: WinterholdJailFrostAtronach (120 points).
    let w = [2, 0, 1, 3, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 3];
    let d = npc::ck_distribute(120, &w, &[0; 15], 100);
    assert_eq!(d.iter().sum::<i32>(), 120);
    assert_eq!([d[0], d[2], d[3], d[9], d[14]], [22, 11, 32, 22, 33]);
    // The remainder goes one at a time down the list; on equal weights the later one first.
    assert_eq!(npc::ck_distribute(20, &[2, 2, 2], &[0; 3], 100), [6, 7, 7]);
    assert_eq!(npc::ck_distribute(20, &[0, 0], &[0; 2], 100), [0, 0]);
    assert_eq!(npc::ck_distribute(-5, &[1], &[3], 100), [3]);
    // Hit the cap: the excess is split evenly among the others.
    assert_eq!(npc::ck_distribute(40, &[1, 1], &[90, 0], 100), [100, 30]);
}

#[test]
fn npc_limits() {
    let mut i = npc::Input {
        level: 0,
        ..Default::default()
    };
    let s = npc::Settings::default();
    assert_eq!(npc::compute(&i, &s).skills, [15; 18]);
    i.level = u16::MAX;
    i.skill_weights[0] = 255;
    assert_eq!(npc::compute(&i, &s).skills[0], 100);
}

#[test]
fn costs() {
    let e = cost::Effect {
        flags: 0,
        base_cost: 14.0,
        magnitude: 8.0,
        duration: 1,
    };
    assert_eq!(cost::effect_cost(&e, true), 137);
    assert_eq!(cost::effect_cost(&e, false), 10);
    assert_eq!(cost::total(&[e, e], true), 274);
}

fn lvlo(level: u16, id: u32) -> Field {
    let mut d = level.to_le_bytes().to_vec();
    d.extend([0; 2]);
    d.extend(id.to_le_bytes());
    d.extend([1, 0, 0, 0]);
    Field::new(Sig(*b"LVLO"), d)
}

#[test]
fn leveled_keeps_owner() {
    let coed = Field::new(Sig(*b"COED"), vec![9; 12]);
    let mut r = Record::new(
        RecordHeader::new(Sig(*b"LVLI"), FormId(0x800)),
        vec![
            Field::new(Sig(*b"LLCT"), vec![3]),
            lvlo(5, 1),
            coed.clone(),
            lvlo(1, 2),
            lvlo(5, 3),
            Field::new(Sig(*b"MODL"), vec![0]),
        ],
    );
    assert!(leveled::sort(&mut r).unwrap());
    let f = r.fields().unwrap();
    assert_eq!(f[1..5], [lvlo(1, 2), lvlo(5, 1), coed, lvlo(5, 3)]);
    assert_eq!(f[5].sig, Sig(*b"MODL"));
    assert!(!leveled::sort(&mut r).unwrap());
}

#[test]
fn modt_roundtrip() {
    let m = modt::Modt {
        textures: vec![modt::hash(b"C:\\Data\\Textures/Clutter\\A_n.DDS"), modt::hash(b"clutter\\b.dds")],
        addons: vec![49],
    };
    assert_eq!(m.textures[0], modt::hash(b"textures\\clutter\\a_n.dds"));
    assert_eq!(m.textures[0].ext, *b"dds\0");
    assert_eq!(modt::Modt::decode(&m.encode()), Some(m.clone()));
    let b = m.encode();
    assert!((0..b.len()).all(|n| modt::Modt::decode(&b[..n]).is_none()));
    assert_eq!(modt::Modt::decode(&[2, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255]), None);
}
