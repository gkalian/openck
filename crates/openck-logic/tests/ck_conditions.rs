//! CK sample (2026-12-05, `2026-12-04-edits`, pack-H.esp → cond-I.esp): response `73B8CF` got a new
//! condition
//! GetIsSex Female with OR (the CK put it **first**), GetInFaction's value 0 → 1, the third condition removed. The same
//! edit via
//! `conditions::edit` gives the same subrecords.
use openck_conditions::{Condition, flag};
use openck_esp::{FormId, Plugin};
use openck_logic::conditions;

#[test]
fn info_conditions_like_ck() {
    let Some(d) = openck_testdata::ck_sample("2026-12-04-edits") else { return };
    let (Ok(a), Ok(b)) = (Plugin::open(d.join("pack-H.esp")), Plugin::open(d.join("cond-I.esp"))) else { return };
    let id = FormId(0x0573_B8CF);
    let mut f = a.find_record(id).unwrap().fields().unwrap();
    conditions::edit(&mut f, 0, |v| {
        v.pop();
        v[0].value = 1f32.to_bits();
        v.insert(0, Condition { flags: flag::OR, value: 1f32.to_bits(), function: 70, params: [1, 0], ..Default::default() });
    })
    .unwrap();
    assert_eq!(f, b.find_record(id).unwrap().fields().unwrap());
}
