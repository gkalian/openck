//! Conditions of responses and of the quest: `cargo run --release -p openck-dialogue --example why -- Dwarfsphere.esp
//! 0574FD95 …`

use openck_conditions::{EditorIds, SetNames, lists};
use openck_esp::FormId;
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let Some(data) = openck_testdata::data_dir() else { return };
    let ccc = std::fs::read_to_string(data.parent().unwrap().join("Skyrim.ccc")).unwrap_or_default();
    let all = LoadOrder::build(&data, &[(a[0].clone(), true)], &parse_ccc(&ccc)).unwrap();
    let order = all.with_masters_of(&a[0]).unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let ids = EditorIds::build(&set);
    let p = set.position(&a[0]).unwrap();
    let names = SetNames { set: &set, plugin: p, ids: &ids };
    for x in &a[1..] {
        let id = FormId(u32::from_str_radix(x, 16).unwrap());
        let r = set.plugins[p].plugin.find_record(id).unwrap();
        let f = r.fields().unwrap();
        println!("{} {id} {:?}", r.sig(), f.iter().map(|f| f.sig.to_string()).collect::<Vec<_>>());
        for l in lists(&f).unwrap() {
            println!("  --");
            l.conditions.iter().for_each(|c| println!("  {}", c.to_text(&names)));
        }
        f.iter().filter(|f| matches!(&f.sig.0, b"DNAM" | b"QNAM" | b"CNAM")).for_each(|f| println!("  {} {:02x?}", f.sig, f.data));
    }
}
