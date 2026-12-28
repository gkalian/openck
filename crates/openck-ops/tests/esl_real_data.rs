//! ESL on real plugins: a check over the game set; the converter in a round trip: a light plugin's own forms
//! are spread outside the range (as in a regular plugin), the converter brings them back into range, and
//! each record equals the original in substance (allowing for the new numbers).

use std::collections::HashMap;

use openck_ops::esl::{check, convert, light_range, renumber};
use openck_esp::{FormId, Plugin, RecordFlags};
use openck_model::{Options, RecordValue, decode_opts};
use openck_plugins::{LoadOrder, PluginSet, parse_ccc};

fn game_set() -> Option<PluginSet> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let names: Vec<(String, bool)> = openck_testdata::existing(openck_testdata::PLUGINS)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    Some(PluginSet::load(&data, &order).unwrap())
}

#[test]
fn check_game_set() {
    let Some(set) = game_set() else { return };
    for p in 0..set.plugins.len() {
        let c = check(&set, p);
        eprintln!(
            "{}: своих {}, вне диапазона {}, влезает 1.71/1.70: {}/{}, уже light {}, новых ячеек {}, зависимых {}, NPC/INFO под перенумерацию {}/{}",
            set.plugins[p].entry.name,
            c.own,
            c.out_of_range.len(),
            c.fits_171,
            c.fits_170,
            c.already_light,
            c.new_cells.len(),
            c.dependents.len(),
            c.renumbered_npcs.len(),
            c.renumbered_infos.len()
        );
        if c.already_light {
            assert!(
                c.ready(),
                "{}: light, но номера вне диапазона",
                set.plugins[p].entry.name
            );
        }
    }
}

/// A record in "substance" form with FormIDs passed through `f`.
fn meaning(p: &Plugin, id: FormId, f: &dyn Fn(u32) -> u32) -> RecordValue {
    let localized = p.flags().has(RecordFlags::LOCALIZED);
    let rec = p
        .find_record(id)
        .unwrap_or_else(|| panic!("нет записи {id}"));
    let mut v = decode_opts(
        rec,
        &Options {
            localized,
            lookup: None,
        },
    )
    .unwrap()
    .unwrap();
    v.map_form_ids(f);
    v.canonical()
}

#[test]
fn convert_roundtrip() {
    let Some(set) = game_set() else { return };
    for name in [
        "ccQDRSSE001-SurvivalMode.esl",
        "ccBGSSSE037-Curios.esl",
        "_ResourcePack.esl",
    ] {
        let Some(p) = set.position(name) else {
            continue;
        };
        let orig = &set.plugins[p].plugin;
        let own_index = orig.masters().len() as u32;
        // Spread own numbers: object ID + 0x12000 (outside the light range).
        let mut spread = HashMap::new();
        orig.visit(|_, r| {
            if r.form_id().master_index() as u32 >= own_index {
                spread.insert(
                    r.form_id().0,
                    (own_index << 24) | (r.form_id().object_id() + 0x12000),
                );
            }
        });
        let mut wide = renumber(orig, &spread).unwrap();
        wide.header.header.flags.set(RecordFlags::ESL, false);
        let c = convert(&wide).unwrap();
        let back = Plugin::parse(c.plugin.to_bytes().into()).unwrap();
        assert!(back.is_light());
        assert_eq!(back.records().len(), orig.records().len(), "{name}");
        // orig → wide → ESL
        let total: HashMap<u32, u32> = spread
            .iter()
            .map(|(o, w)| (*o, c.renumbered.get(&FormId(*w)).map_or(*w, |n| n.0)))
            .collect();
        for (&o, &n) in &total {
            assert!(
                light_range(true).contains(&(n & 0x00FF_FFFF)),
                "{name}: {n:08X} вне диапазона"
            );
            let a = meaning(orig, FormId(o), &|id| *total.get(&id).unwrap_or(&id));
            let b = meaning(&back, FormId(n), &|id| id);
            assert_eq!(
                a.items, b.items,
                "{name}: {o:08X} → {n:08X} по смыслу другая"
            );
        }
        eprintln!(
            "{name}: {} своих форм разнесены и собраны обратно ({} перенумеровано), все записи равны по смыслу",
            total.len(),
            c.renumbered.len()
        );
    }
}

#[test]
fn convert_real_master() {
    let Some(set) = game_set() else { return };
    let name = "ccBGSSSE025-AdvDSGS.esm";
    let Some(p) = set.position(name) else { return };
    let orig = &set.plugins[p].plugin;
    let c = convert(orig).unwrap();
    let back = Plugin::parse(c.plugin.to_bytes().into()).unwrap();
    let own_index = back.masters().len() as u8;
    let idx = back.index();
    let localized = back.flags().has(RecordFlags::LOCALIZED);
    let mut refs = 0;
    for r in back.records() {
        if r.form_id().master_index() >= own_index {
            assert!(light_range(true).contains(&r.form_id().object_id()));
        }
        let Some(v) = decode_opts(
            r,
            &Options {
                localized,
                lookup: None,
            },
        )
        .unwrap() else {
            continue;
        };
        for f in v.form_refs() {
            if (f.id >> 24) as u8 == own_index {
                refs += 1;
                assert!(
                    idx.by_id.contains_key(&FormId(f.id)),
                    "{} {}: ссылка на {:08X} никуда",
                    r.sig(),
                    r.form_id(),
                    f.id
                );
            }
        }
    }
    let map = |id: u32| c.renumbered.get(&FormId(id)).map_or(id, |n| n.0);
    for r in orig.records() {
        let a = meaning(orig, r.form_id(), &map);
        let b = meaning(&back, FormId(map(r.form_id().0)), &|id| id);
        assert_eq!(a.items, b.items, "{}", r.form_id());
    }
    eprintln!(
        "{name}: перенумеровано {}, ссылок на свои формы {refs} — все ведут к записям; HEDR {:?}",
        c.renumbered.len(),
        back.hedr().map(|h| h.version())
    );
}
