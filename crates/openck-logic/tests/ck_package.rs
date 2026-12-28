//! CK sample (2026-12-05, `2026-12-04-edits`): ext-E.esp → pack-F.esp, one number changed in each of two
//! packages
//! (Energy 50 → 300, Patrol Radius 0 → 300). The CK changes only CNAM, the version counter in PKCU does not grow;
//! `set_value` gives the same bytes.
use openck_esp::{FormId, Plugin};
use openck_logic::package::{Package, Value};

#[test]
fn float_edit_like_ck() {
    let Some(d) = openck_testdata::ck_sample("2026-12-04-edits") else { return };
    let (Ok(a), Ok(b)) = (Plugin::open(d.join("ext-E.esp")), Plugin::open(d.join("pack-F.esp"))) else { return };
    // DwarfSphereQ01PIdle01 is input 29 (Energy), DwarfSphereQ01PPlayerToSalePlace is input 1 (Patrol Radius).
    for (id, n) in [(0x0576_E57Bu32, 29u8), (0x0576_E62A, 1)] {
        let mut p = Package::read(&a.find_record(FormId(id)).unwrap().fields().unwrap()).unwrap();
        p.set_value(n, &Value::Float(300.0)).unwrap();
        assert_eq!(p.encode(), b.find_record(FormId(id)).unwrap().fields().unwrap(), "{id:08X}");
    }
}

/// pack-G.esp → pack-H.esp: DwarfSphereQ01PPlayerToSalePlace's template PatrolStaticPathing was changed to
/// Skyrim.esm:0350A2. The CK
/// rebuilt the inputs from the template (6 → 4), the version and XNAM come from the template; `from_template` gives the
/// same bytes.
#[test]
fn template_switch_like_ck() {
    let Some(d) = openck_testdata::ck_sample("2026-12-04-edits") else { return };
    let (Ok(a), Ok(b)) = (Plugin::open(d.join("pack-G.esp")), Plugin::open(d.join("pack-H.esp"))) else { return };
    let Some(data) = openck_testdata::data_dir() else { return };
    let sky = Plugin::open(data.join("Skyrim.esm")).unwrap();
    let (id, tpl) = (FormId(0x0576_E62A), FormId(0x0003_50A2));
    let old = Package::read(&a.find_record(id).unwrap().fields().unwrap()).unwrap();
    let t = Package::read(&sky.find_record(tpl).unwrap().fields().unwrap()).unwrap();
    let got = Package::from_template(old.head.clone(), tpl, &t, old.tail.clone()).encode();
    assert_eq!(got, b.find_record(id).unwrap().fields().unwrap());
}
