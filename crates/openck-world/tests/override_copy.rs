//! A copy of a master's record into a plugin: without foreign cell offsets and without foreign string IDs.

use openck_data::{DataFs, PluginStrings};
use openck_esp::{FormId, Sig};
use openck_plugins::{LoadOrder, PluginSet};
use openck_world::edit::copy_as_override;

#[test]
fn no_foreign_offsets_and_string_ids() {
    let Some(data) = openck_testdata::data_dir() else { return };
    if !data.join("Dwarfsphere.esp").is_file() {
        return;
    }
    let root = data.parent().unwrap();
    let all = LoadOrder::build(&data, &[("Dwarfsphere.esp".into(), true)], &[]).unwrap();
    let order = all.with_masters_of("Dwarfsphere.esp").unwrap();
    let set = PluginSet::load(&data, &order).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    let (from, to) = (set.position("Skyrim.esm").unwrap(), set.position("Dwarfsphere.esp").unwrap());
    let en = PluginStrings::load(&fs, "Skyrim.esm", "english").unwrap();
    let look = |_: usize, r: Sig, f: Sig, id: u32| en.lookup(r.0, f.0, id).map(<[u8]>::to_vec);
    let sky = &set.plugins[from].plugin;

    let tamriel = sky.find_record(FormId(0x3C)).unwrap();
    let has = |r: &openck_esp::Record| r.fields().unwrap().iter().any(|f| f.sig.0 == *b"OFST");
    assert!(has(tamriel));
    let copy = copy_as_override(&set, from, to, tamriel, Some(&look)).unwrap();
    assert!(!has(&copy));

    // Quest objectives and string settings: a non-localized copy gets the text, not a string ID.
    let (mut goals, mut settings) = (0, 0);
    for sig in [b"QUST", b"GMST"] {
        for e in &sky.top_group(Sig(*sig)).unwrap().entries {
            let openck_esp::Entry::Record(r) = e else { continue };
            let c = copy_as_override(&set, from, to, r, Some(&look)).unwrap();
            let (old, new) = (r.fields().unwrap(), c.fields().unwrap());
            for i in openck_defs::lstring_positions(*sig, old.iter().map(|f| (f.sig.0, &f.data[..]))) {
                let id = u32::from_le_bytes(old[i].data[..].try_into().unwrap());
                let text = look(from, r.sig(), old[i].sig, id).unwrap_or_default();
                assert_eq!(new[i].data.strip_suffix(b"\0").unwrap(), text, "{} {}", r.form_id(), old[i].sig);
                goals += (old[i].sig.0 == *b"NNAM") as usize;
                settings += (*sig == *b"GMST") as usize;
            }
        }
    }
    eprintln!("целей {goals}, настроек {settings}");
    assert!(goals > 1000 && settings > 500);
}
