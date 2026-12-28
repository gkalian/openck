//! Debugging: HEDR and the object ID range of plugins' own records, `cargo run -p openck-plugins --example esl_ranges
//! -- <file…>`.

use openck_esp::Plugin;

fn main() {
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    for name in std::env::args().skip(1) {
        let p = Plugin::open(data.join(&name)).unwrap();
        let own = p.masters().len() as u8;
        let ids: Vec<u32> = p
            .records()
            .iter()
            .filter(|r| r.form_id().master_index() >= own)
            .map(|r| r.form_id().object_id())
            .collect();
        let (min, max) = (ids.iter().min(), ids.iter().max());
        let below = ids.iter().filter(|&&i| i < 0x800).count();
        println!(
            "{name}: HEDR {:?}, light {}, своих {}, object ID {:X?}..{:X?}, ниже 0x800: {below}",
            p.hedr().map(|h| h.version()),
            p.is_light(),
            ids.len(),
            min,
            max
        );
    }
}
