//! Clean Plugin on the game set: ITM/UDR counts per plugin; cleaning a copy and analyzing again gives zero.

use openck_ops::clean::{Compare, analyze_with, clean};
use openck_data::{DataFs, PluginStrings};
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

#[test]
fn analyze_and_clean_game_set() {
    let Some(data) = openck_testdata::data_dir() else {
        return;
    };
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let mut set = PluginSet::load(&data, &order).unwrap();
    // String texts, to compare lstrings by text as xEdit does.
    let (fs, settings) = DataFs::for_game(root, &order).unwrap();
    let strings: Vec<Option<PluginStrings>> = order
        .entries
        .iter()
        .map(|e| PluginStrings::load(&fs, &e.name, &settings.language).ok())
        .collect();
    let resolve = |pl: usize, rec: [u8; 4], sub: [u8; 4], id: u32| {
        strings[pl]
            .as_ref()?
            .lookup(rec, sub, id)
            .map(<[u8]>::to_vec)
    };
    let cmp = Compare {
        lstrings: Some(&resolve),
    };
    for p in 0..set.plugins.len() {
        let t = std::time::Instant::now();
        let r = analyze_with(&set, p, &cmp);
        eprintln!(
            "{}: ITM {} (оставлено {}), UDR {}, удалённых навмешей {}, прочих удалённых {} — {:?}",
            set.plugins[p].entry.name,
            r.itm.len(),
            r.itm_kept.len(),
            r.udr.len(),
            r.deleted_navmesh.len(),
            r.deleted_other.len(),
            t.elapsed()
        );
        if r.itm.is_empty() && r.udr.is_empty() {
            continue;
        }
        let (cleaned, done) = clean(&set, &r).unwrap();
        assert_eq!(done.removed_itm, r.itm.len());
        assert_eq!(done.fixed_udr, r.udr.len());
        // Fixed UDRs: not deleted, disabled, enable parent is the player with the opposite state.
        let idx = cleaned.index();
        for h in &r.udr {
            let rec = cleaned.record_at(&idx.by_id[&h.local]).unwrap();
            assert!(!rec.header.flags.has(openck_esp::RecordFlags::DELETED));
            assert!(rec.header.flags.has(openck_ops::clean::INITIALLY_DISABLED));
            let f = rec.fields().unwrap();
            let xesp = f
                .iter()
                .find(|f| f.sig == openck_esp::Sig(*b"XESP"))
                .expect("XESP");
            assert_eq!(
                u32::from_le_bytes(xesp.data[..4].try_into().unwrap()) & 0xFF_FFFF,
                0x14
            );
            assert_eq!(xesp.data[4] & 1, 1);
            assert!(f.iter().any(|f| f.sig == openck_esp::Sig(*b"DATA")));
        }
        // Analyzing the clean copy again: no ITM, no UDR.
        let bytes = cleaned.to_bytes();
        let original = std::mem::replace(
            &mut set.plugins[p].plugin,
            openck_esp::Plugin::parse(bytes.into()).unwrap(),
        );
        set.plugins[p].index = set.plugins[p].plugin.index();
        let again = analyze_with(&set, p, &cmp);
        assert!(
            again.itm.is_empty(),
            "{}: после чистки ITM {}",
            set.plugins[p].entry.name,
            again.itm.len()
        );
        assert!(again.udr.is_empty());
        set.plugins[p].plugin = original;
        set.plugins[p].index = set.plugins[p].plugin.index();
    }
}
