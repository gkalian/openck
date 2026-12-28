//! FaceGeom of the test set: our build against CK and Bethesda files.

use std::collections::{BTreeMap, HashMap};

use openck_data::DataFs;
use openck_facegen::check::{self, File};
use openck_facegen::geom::Builder;
use openck_mesh::nif::Nif;
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};

fn load() -> Option<(PluginSet, DataFs)> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let mut list = openck_testdata::PLUGINS.to_vec();
    list.extend(["ccBGSSSE001-Fish.esm", "ccBGSSSE025-AdvDSGS.esm"]);
    let names: Vec<(String, bool)> = openck_testdata::existing(&list)
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), true))
        .collect();
    let order = LoadOrder::build(&data, &names, &parse_ccc(&ccc)).unwrap();
    let (fs, _) = DataFs::for_game(root, &order).unwrap();
    Some((PluginSet::load(&data, &order).unwrap(), fs))
}

/// The node or mesh name is the first field of the block.
fn name(n: &Nif, i: usize) -> String {
    let at = i32::from_le_bytes(n.blocks[i].data[..4].try_into().unwrap());
    n.string(at)
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .unwrap_or_default()
}

/// A mesh with its blocks without block numbers: name → (type, bytes) of the mesh, skin, skin data, partition,
/// shader, textures, alpha.
fn shapes(n: &Nif) -> HashMap<String, Vec<(String, Vec<u8>)>> {
    let r = |b: &[u8], at: usize| i32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let mut out = HashMap::new();
    for (i, b) in n.blocks.iter().enumerate() {
        if !b.type_name.ends_with("TriShape") {
            continue;
        }
        let refs = [88, 92, 96].map(|at| r(&b.data, at));
        let mut d = b.data.clone();
        d[..4].fill(0);
        d[88..100].fill(0);
        let mut v = vec![(b.type_name.clone(), d)];
        let s = &n.blocks[refs[0] as usize];
        let mut d = s.data.clone();
        d[..12].fill(0);
        let count = r(&d, 12) as usize;
        for k in 0..count {
            let at = 16 + 4 * k;
            let bone = name(n, r(&d, at) as usize);
            let sum = bone
                .bytes()
                .fold(0u32, |a, c| a.wrapping_mul(31) + c as u32);
            d[at..at + 4].copy_from_slice(&sum.to_le_bytes());
        }
        v.push((s.type_name.clone(), d));
        for at in [0, 4] {
            let x = &n.blocks[r(&s.data, at) as usize];
            v.push((x.type_name.clone(), x.data.clone()));
        }
        let s = &n.blocks[refs[1] as usize];
        let mut d = s.data.clone();
        d[40..44].fill(0);
        v.push((s.type_name.clone(), d));
        let t = &n.blocks[r(&s.data, 40) as usize];
        v.push((t.type_name.clone(), t.data.clone()));
        if refs[2] >= 0 {
            let a = &n.blocks[refs[2] as usize];
            v.push((a.type_name.clone(), a.data.clone()));
        }
        out.insert(name(n, i), v);
    }
    out
}

/// Our file as written by the CK version Dwarfsphere was made with: a root without a name, the FaceTint
/// path with `data\textures`.
fn nameless(n: &Nif) -> Nif {
    let mut n = n.clone();
    n.header.strings.remove(0);
    n.header.max_string_length = n.header.strings.iter().map(Vec::len).max().unwrap() as u32;
    for x in &mut n.blocks {
        if x.type_name.ends_with("Node") || x.type_name.ends_with("TriShape") {
            let i = i32::from_le_bytes(x.data[..4].try_into().unwrap());
            x.data[..4].copy_from_slice(&(i - 1).to_le_bytes());
        }
        let old = br"data\Textures\";
        if x.type_name == "BSShaderTextureSet"
            && let Some(at) = x.data.windows(old.len()).position(|w| w == old)
        {
            x.data[at + 5] = b't';
        }
    }
    n
}

#[test]
fn build_all() {
    let Some((set, fs)) = load() else { return };
    let mut builder = Builder::new(&set, &fs);
    // Dwarfsphere was built by a CK version that made Argonian hair dynamic; the other files were not.
    // Per plugin and in total: how many files.
    let mut st: BTreeMap<(String, &str), usize> = BTreeMap::new();
    let mut other: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut ids: Vec<GlobalId> = set.forms().collect();
    ids.sort();
    let t = std::time::Instant::now();
    let mut building = std::time::Duration::ZERO;
    let (mut parts, mut parts_same) = (0, 0);
    for id in ids {
        let Some((_, r)) = set.winner(id) else {
            continue;
        };
        if r.sig().0 != *b"NPC_" {
            continue;
        }
        let path = check::path_of(&set, id, File::Geom).unwrap();
        let Some(bytes) = fs.read(&path).unwrap() else {
            continue;
        };
        let plugin = path.rsplit('/').nth(1).unwrap().to_string();
        let t = std::time::Instant::now();
        builder.dynamic_hair = plugin == "dwarfsphere.esp";
        // Bethesda files were built in a session where HDPTs were saved: extra parts in record order.
        builder.extras_as_saved = plugin != "dwarfsphere.esp";
        let nif = builder.build(id).unwrap_or_else(|e| panic!("{path}: {e}"));
        let ours = nif.to_bytes();
        building += t.elapsed();
        // What was written reads back, and the scene sees all meshes.
        assert_eq!(Nif::parse(&ours).unwrap(), nif, "{path}");
        let meshes = openck_mesh::nif::scene::scene(&nif).unwrap().meshes;
        let a = shapes(&nif);
        assert_eq!(meshes.len(), a.len());
        parts += a.len();
        let mut result = |k| *st.entry((plugin.clone(), k)).or_default() += 1;
        if ours == bytes {
            result("1 байт в байт");
            parts_same += a.len();
            continue;
        }
        let nameless = nameless(&nif);
        if nameless.to_bytes() == bytes {
            result("2 байт в байт, корень без имени");
            parts_same += a.len();
            continue;
        }
        let file = Nif::parse(&bytes).unwrap();
        let b = shapes(&file);
        let c = shapes(&nameless);
        let same = |n: &String| b.get(n).is_some_and(|x| *x == a[n] || *x == c[n]);
        parts_same += a.keys().filter(|n| same(n)).count();
        if a.len() == b.len() && a.keys().all(same) {
            result("3 части те же, порядок другой");
            continue;
        }
        result("4 части другие");
        for (n, x) in a.iter().filter(|(n, _)| !same(n)) {
            let diff = match b.get(n) {
                None => "нет".to_string(),
                Some(y) => {
                    let d = x.iter().zip(y).filter(|(x, y)| x != y);
                    d.map(|(_, y)| &y.0[..]).collect::<Vec<_>>().join("+")
                }
            };
            if plugin != "legacyorsinium.esm" {
                other.entry(diff).or_default().push(format!("{path} {n}"));
            }
        }
    }
    eprintln!(
        "всего {:?}, из них сборка {building:?}; части равны {parts_same} из {parts}",
        t.elapsed()
    );
    for ((p, k), n) in &st {
        eprintln!("{p:28} {k:40} {n}");
    }
    for (k, v) in &other {
        eprintln!("{k}: {} — {:?}", v.len(), &v[..v.len().min(3)]);
    }
    let count = |p: &str, k: &str| {
        let hit = |x: &(&(String, &str), &usize)| x.0.0 == p && x.0.1.starts_with(k);
        st.iter().filter(hit).map(|x| *x.1).sum::<usize>()
    };
    // Files written by the CK itself.
    assert_eq!(count("ccbgssse001-fish.esm", "1"), 10);
    assert_eq!(count("ccbgssse025-advdsgs.esm", "1"), 47);
    assert_eq!(count("dwarfsphere.esp", "2"), 46);
    // Overrides of the mods change how many heads of the game are the winners.
    if !openck_testdata::whole_set() {
        return;
    }
    assert_eq!(count("skyrim.esm", "1"), 2491);
    assert_eq!(count("skyrim.esm", "4"), 27);
    assert_eq!(count("dawnguard.esm", "1"), 220);
    assert_eq!(count("dragonborn.esm", "1"), 366);
}
