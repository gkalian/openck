//! `openck region` end to end: a plugin with RDOT → placement → references in the output file.
use std::path::Path;
use std::process::Command;

use openck_esp::{Field, FormId, Plugin, Record, RecordHeader, Sig};
use openck_world::region::objects::{NO_PARENT, Object};
use openck_world::region::{Area, Data, Region};

#[test]
fn region() {
    let Some(data) = openck_testdata::data_dir() else { return };
    let src = data.join("Dwarfsphere.esp");
    let before = std::fs::read(&src).unwrap();
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-region-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let mut p = Plugin::parse(before.clone().into()).unwrap();
    let id = p.object_ids().alloc().unwrap();
    let mut rows = Data { kind: 2, flags: 0, priority: 50, pad: 0, fields: vec![] };
    rows.set_objects(&[Object { object: 0x0005_AD9D, parent: NO_PARENT, unknown: [0; 2], density: 70.0, clustering: 0, slope: [0, 60], flags: 0, parent_radius: 0, radius: 256, height: [-1e6, 1e6], sink: [0.0; 2], size: 0.0, angle: [0, 0, 360], tail: [0; 6] }]);
    let area = Area::new(vec![[16384.0, -32768.0], [24576.0, -32768.0], [24576.0, -24576.0], [16384.0, -24576.0]]);
    let region = Region { head: vec![Field::new(Sig(*b"EDID"), b"OpenCKTestRegion\0".to_vec())], world: Some(0x3C), areas: vec![area], data: vec![rows], ..Region::default() };
    p.insert_record(Record::new(RecordHeader::new(Sig(*b"REGN"), id), region.encode())).unwrap();
    let file = d.join("Dwarfsphere.esp");
    std::fs::write(&file, p.to_bytes()).unwrap();
    let out = d.join("out.esp");
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_openck")).args(["--lang", "ru", "region"]).arg(&file).args(args).output().unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
    };
    let r = "OpenCKTestRegion";
    let (code, text) = run(&[r, "--seed", "5", "--avoid", "roads=200,water,refs", "-o", out.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{text}");
    let count = |p: &Plugin| p.records().iter().filter(|x| x.sig().0 == *b"REFR" && x.fields().unwrap().iter().any(|f| f.sig.0 == *b"NAME" && f.data[..] == FormId(0x0005_AD9D).0.to_le_bytes())).count();
    let made = count(&Plugin::parse(std::fs::read(&out).unwrap().into()).unwrap()) - count(&p);
    eprintln!("поставлено {made}");
    assert!(made > 5 && text.contains(&format!("поставлено {made}")), "{text}");
    for bad in [&[r, "--avoid", "горы"][..], &[r, "--seed", "x"], &["НетТакого"]] {
        assert_eq!(run(bad).0, Some(2), "{bad:?}");
    }
    std::fs::remove_dir_all(&d).unwrap();
    assert!(std::fs::read(&src).unwrap() == before);
}
