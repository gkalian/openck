//! Fuzzing the parsers, see README.md.
//!
//! `cargo run --profile fuzz -p openck-fuzz -- [seconds per target] [target…]`

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use bytes::Bytes;
use openck_data::DataFs;
use openck_esp::{Field, FormId, Plugin, Record, RecordHeader, Sig};

/// Tracks the largest allocation and the thread's memory in use: a broken counter must not allocate gigabytes.
struct Counting;

thread_local! {
    static PEAK: Cell<usize> = const { Cell::new(0) };
    static LIVE: Cell<isize> = const { Cell::new(0) };
}

fn grow(n: isize) {
    let _ = LIVE.try_with(|l| {
        l.set(l.get() + n);
        let _ = PEAK.try_with(|p| p.set(p.get().max(l.get().max(0) as usize)));
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        grow(l.size() as isize);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        grow(-(l.size() as isize));
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        grow(n as isize - l.size() as isize);
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// A stateful generator: the same run gives the same corruptions.
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const INTERESTING: [u32; 10] = [0, 1, 0x7F, 0x80, 0xFF, 0x7FFF, 0xFFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF];

fn mutate(seed: &[u8], r: &mut Rng) -> Vec<u8> {
    let mut v = seed.to_vec();
    for _ in 0..1 + r.below(4) {
        if v.is_empty() {
            break;
        }
        // Headers are corrupted more often: that is where the counters and offsets are.
        let at = match r.below(3) {
            0 => r.below(v.len().min(64)),
            1 => r.below(v.len().min(1024)),
            _ => r.below(v.len()),
        };
        match r.below(9) {
            0 => v[at] ^= 1 << r.below(8),
            1 => v[at] = r.next() as u8,
            2 | 3 => {
                let x = INTERESTING[r.below(INTERESTING.len())].to_le_bytes();
                let n = [1, 2, 4][r.below(3)].min(v.len() - at);
                v[at..at + n].copy_from_slice(&x[..n]);
            }
            4 => {
                let n = [1, 2, 4][r.below(3)].min(v.len() - at);
                let mut x = [0; 4];
                x[..n].copy_from_slice(&v[at..at + n]);
                let d = r.below(17) as u32;
                let y = u32::from_le_bytes(x).wrapping_add(d).wrapping_sub(8).to_le_bytes();
                v[at..at + n].copy_from_slice(&y[..n]);
            }
            5 => v.truncate(at),
            6 => {
                let n = r.below(v.len() - at).min(64);
                v.drain(at..at + n);
            }
            7 => {
                let n = r.below(v.len() - at).min(64);
                let c = v[at..at + n].to_vec();
                v.splice(at..at, c);
            }
            _ => {
                let n = r.below(16);
                let c: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
                v.splice(at..at, c);
            }
        }
    }
    v
}

type Run = fn(&[u8]);

struct Target {
    name: &'static str,
    seeds: Vec<Vec<u8>>,
    run: Run,
}

/// Corrupts the contents of one subrecord: parsing of the subrecords themselves stays correct.
fn mutate_field(seed: &[u8], r: &mut Rng) -> Vec<u8> {
    let (sig, mut f) = fields_of(seed);
    if f.is_empty() {
        return mutate(seed, r);
    }
    let i = r.below(f.len());
    f[i].data = mutate(&f[i].data, r).into();
    let mut out = sig.0.to_vec();
    openck_esp::encode_fields(&f, &mut out);
    out
}

fn fields_of(d: &[u8]) -> (Sig, Vec<Field>) {
    let sig = Sig(d.get(..4).map_or(*b"NPC_", |x| x.try_into().unwrap()));
    let body = Bytes::copy_from_slice(d.get(4..).unwrap_or(&[]));
    (sig, openck_esp::decode_fields(&body).unwrap_or_default())
}

fn hkx(d: &[u8]) {
    let Ok(h) = openck_mesh::hkx::Hkx::parse(d) else { return };
    let _ = (h.to_bytes(), openck_mesh::hkx::skeletons(&h), openck_mesh::hkx::behaviors(&h), openck_mesh::hkx::bindings(&h), openck_mesh::hkx::characters(&h));
    if let Ok(Some(g)) = openck_mesh::hkx::graph::Graph::read(&h) {
        let _ = (g.check(), g.reachable(), g.animations(), g.on_event("JumpStandingStart"));
    }
    // Editing a broken file: a refusal or a whole file, but no crash.
    let mut e = h.clone();
    for (k, o) in h.objects().into_iter().enumerate().take(400) {
        let p = (o.section, o.at);
        for f in openck_mesh::hkx::fields::of(&o.class).into_iter().flatten() {
            if let Ok(v) = e.field(p, f.name)
                && k % 3 == 0
            {
                let _ = e.set_field(p, f.name, &v);
            }
            if f.kind == openck_mesh::hkx::fields::Kind::Rows && k % 7 == 0 {
                let _ = e.push_row(p, f.name);
            }
        }
        if k % 5 == 0 {
            let _ = e.duplicate(p);
        }
    }
    let _ = e.add_event("Zz");
    if let Some(Ok(v)) = openck_mesh::hkx::Hkx::parse(&e.to_bytes()).ok().map(Ok::<_, ()>) {
        let _ = openck_mesh::hkx::graph::Graph::read(&v);
    }
    for a in openck_mesh::hkx::animations(&h).into_iter().flatten().filter(|a| a.tracks < 1000) {
        a.sample(a.duration * 0.5);
        a.sample_floats(f32::INFINITY);
    }
}

/// A Papyrus source: parsing, checking, building. The parent is its own library.
fn psc(d: &[u8]) {
    let mut lib = openck_papyrus::psc::Library::default();
    lib.set_text("Form", b"Scriptname Form\nInt Function GetFormID() native\n".to_vec());
    lib.set_text("Zz", d.to_vec());
    let _ = openck_papyrus::psc::check(&lib, "zz");
    let _ = openck_papyrus::psc::complete(&lib, "zz", d, d.len() as u32 / 2);
    if let Ok(p) = openck_papyrus::psc::compile(&lib, "zz", &openck_papyrus::psc::Stamp::default()) {
        openck_papyrus::pex::Pex::decode(&p.encode()).expect("свой PEX читается");
    }
    if let Ok(p) = openck_papyrus::psc::compile_with(&lib, "zz", &openck_papyrus::psc::Stamp::default(), true) {
        openck_papyrus::pex::Pex::decode(&p.encode()).expect("свой PEX с -op читается");
    }
}

/// An RDOT row.
fn rdot(d: &[u8]) {
    for r in d.as_chunks::<{ openck_world::region::objects::ROW }>().0 {
        let o = openck_world::region::objects::Object::decode(r).expect("строка нужной длины");
        assert_eq!(o.encode(), *r, "RDOT байт в байт");
    }
}

/// HKX straight from the archives: the fuzzing set does not take all of them.
fn havok() -> Vec<Vec<u8>> {
    let Some(data) = openck_testdata::data_dir() else { return Vec::new() };
    let mut out = Vec::new();
    for n in ["Skyrim - Animations.bsa", "Dwarfsphere.bsa"] {
        let Ok(a) = openck_data::bsa::Archive::open(data.join(n)) else { continue };
        let all: Vec<usize> = (0..a.files.len()).filter(|i| a.path_of(*i).to_ascii_lowercase().ends_with(b".hkx")).collect();
        // There are few graphs and the step skips them: they are taken separately.
        let graph = |i: &&usize| a.path_of(**i).to_ascii_lowercase().windows(9).any(|w| w == b"behaviors");
        let before = out.len();
        out.extend(all.iter().filter(graph).filter_map(|i| a.read(*i).ok()).filter(|b| b.len() <= 60_000).take(150));
        eprintln!("{n}: графов в образцах {}", out[before..].iter().filter(|b: &&Vec<u8>| openck_mesh::hkx::Hkx::parse(b).is_ok_and(|h| matches!(openck_mesh::hkx::graph::Graph::read(&h), Ok(Some(_))))).count());
        out.extend(all.iter().step_by((all.len() / 250).max(1)).filter_map(|i| a.read(*i).ok()).filter(|b| b.len() <= 60_000));
    }
    out
}

fn scripts() -> Vec<Vec<u8>> {
    const BODY: &str = "Int[] v\nForm Property F Auto\nInt Property P = 1 Auto\nFloat Function G(Int a = 2, Bool b = true)\n  v = new Int[4]\n  v[a + 1] = P * 3 - a\n  if b && a < 4 || !F\n    P += v.Length\n  elseif F.GetFormID() == 5\n    return -1.5\n  else\n    while a > 0\n      a -= 1\n      String s = \"x\" + a\n    endwhile\n  endif\n  return G(b = false, a = v.Find(2)) + (a as Float)\nEndFunction\n";
    let head = "Scriptname Zz extends Form\n";
    let state = "Event E()\nEndEvent\nAuto State S\nEvent E()\n  GoToState(\"\")\n  self.P = P % 3\nEndEvent\nEndState\n";
    let full = "Int Property Q\n Int Function Get()\n  return 0x1F\n EndFunction\n Function Set(Int x)\n EndFunction\nEndProperty\n";
    [BODY, state, full, &format!("{full}{state}{BODY}")].iter().map(|b| format!("{head}{b}").into_bytes()).collect()
}

/// A record: signature and decompressed body.
fn record(d: &[u8]) {
    let (sig, fields) = fields_of(d);
    let mut h = RecordHeader::new(sig, FormId(0x800));
    for version in [44, 30] {
        h.form_version = version;
        let rec = Record::new(h, fields.clone());
        for localized in [false, true] {
            if let Ok(Some(v)) = openck_model::decode(&rec, localized) {
                let _ = v.canonical();
                let _ = v.form_refs();
                let again = v.fields().expect("разобранное кодируется");
                assert_eq!(again, fields, "разбор и запись по схеме не вернули те же подзаписи");
            }
        }
    }
    let _ = openck_defs::lstring_positions(sig.0, fields.iter().map(|f| (f.sig.0, &f.data[..])));
    for f in &fields {
        match &f.sig.0 {
            b"VMAD" => {
                if let Ok(v) = openck_papyrus::vmad::Vmad::decode(&f.data, sig) {
                    let _ = v.all_scripts().count();
                    let _ = v.encode();
                }
            }
            b"NVNM" => {
                if let Ok(g) = openck_world::navmesh::Geometry::decode(&f.data) {
                    let _ = g.encode();
                    // Cell islands: the same navmesh twice (overlap gives hulls) and far apart in height (bounds only).
                    if g.triangles.len() <= 300 {
                        let t: Vec<[u16; 3]> = g.triangles.iter().map(|t| t.vertices).collect();
                        let far: Vec<[f32; 3]> = g.vertices.iter().map(|p| [p[0], p[1], p[2] + 1e5]).collect();
                        let _ = openck_world::navmesh::bounds::cell_islands(&[(&g.vertices, &t), (&g.vertices, &t)]);
                        let _ = openck_world::navmesh::bounds::cell_islands(&[(&g.vertices, &t), (&far, &t)]);
                    }
                }
            }
            b"NVMI" => {
                if let Ok(g) = openck_world::navmesh::NavmeshInfo::decode(&f.data) {
                    let _ = g.encode();
                }
            }
            b"MODT" => {
                let _ = openck_calc::modt::Modt::decode(&f.data);
            }
            _ => {}
        }
    }
    if let Ok(l) = openck_conditions::lists(&fields) {
        for c in l.iter().flat_map(|l| &l.conditions) {
            let t = c.to_text(&openck_conditions::NoNames);
            let _ = openck_conditions::Condition::parse(&t, &openck_conditions::NoNames);
            let _ = openck_conditions::check(c, &openck_conditions::NoNames);
        }
    }
    // An old record is either converted to version 44 or refused, but no panic.
    h.form_version = 30;
    let mut old = Record::new(h, fields.clone());
    let _ = openck_edit::forms::upgrade::upgrade(&mut old, false);
    let _ = openck_logic::perk::Perk::read(&fields).map(|p| (p.encode(), p.check()));
    let _ = openck_logic::package::Package::read(&fields).map(|p| (p.encode(), p.names()));
    let _ = openck_logic::conditions::bad_counts(&fields);
    if sig.0 == *b"LAND" {
        let l = openck_world::land::Land::decode(&fields);
        if let Some(h) = &l.heights {
            let zs = h.zs();
            // Normals from any heights (NaN, infinities, denormals): no panic.
            let _ = openck_world::land::normals::cell_normals(openck_world::land::normals::Kernel::Ck, |r, c| {
                zs.get((r.clamp(0, 32) * 33 + c.clamp(0, 32)) as usize).copied()
            });
        }
        let _ = l.encode();
    }
    if sig.0 == *b"REGN" {
        let _ = openck_world::region::Region::decode(&fields).encode();
    }
}

fn plugin(d: &[u8]) {
    let Ok(mut p) = Plugin::parse(Bytes::copy_from_slice(d)) else { return };
    assert_eq!(p.to_bytes(), d, "запись без правок не вернула те же байты");
    let _ = p.index();
    let _ = p.hedr();
    let _ = p.masters();
    let _ = p.object_ids();
    for r in p.records() {
        let _ = r.fields();
    }
    let _ = p.refresh_header(|_| true);
    let mut j = Vec::new();
    if openck_json::export(&p, &openck_json::ExportOptions::new("a.esp"), &mut j).is_ok() {
        let q = openck_json::import(&j[..]).expect("свой JSON читается");
        assert_eq!(q.to_bytes(), p.to_bytes(), "JSON туда-обратно");
    }
    let ids: Vec<FormId> = p.records().iter().map(|r| r.form_id()).take(4).collect();
    for id in ids {
        let _ = p.remove_record(id);
    }
    let _ = p.to_bytes();
}

fn nif(d: &[u8]) {
    if let Ok(n) = openck_mesh::nif::Nif::parse(d) {
        for (i, b) in n.blocks.iter().enumerate().take(200) {
            if let Ok(Some(openck_mesh::nif::animation::Part::Interpolator(_))) = openck_mesh::nif::animation::part(b) {
                openck_mesh::nif::animation::sample(&n, i as i32, 0.4);
            }
        }
    }
    let Ok(mut n) = openck_mesh::nif::Nif::parse(d) else { return };
    assert_eq!(n.to_bytes(), d, "NIF без правок");
    let _ = openck_mesh::nif::scene(&n);
    let _ = openck_calc::modt::Modt::of_nif(&n);
    let _ = openck_mesh::nif::collision::collision(&n);
    let _ = openck_mesh::nif::particles::systems(&n);
    for i in 0..n.blocks.len() {
        let _ = openck_mesh::nif::collision::rigid_body(&n, i);
        let _ = openck_mesh::nif::particles::effect(&n.blocks[i]);
        let _ = openck_mesh::nif::collision::shape(&n.blocks[i]);
    }
    for b in &n.blocks {
        let _ = openck_mesh::nif::parse_block(b, n.header.bs_version);
    }
    n.replace_texture_paths(|p| Some([p, b"x"].concat()));
    let _ = n.to_bytes();
}

fn bsa(d: &[u8]) {
    let p = std::env::temp_dir().join(format!(
        "openck-fuzz-{}-{:?}.bsa",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&p, d).unwrap();
    if let Ok(a) = openck_data::bsa::Archive::open(&p) {
        for i in 0..a.files.len().min(64) {
            let _ = a.path_of(i);
            let _ = a.read(i);
        }
        let _ = openck_data::bsa::ArchiveBuilder::from_archive(&a).map(|b| b.file_count());
    }
    let _ = std::fs::remove_file(p);
}

fn dds(d: &[u8]) {
    let Ok(x) = openck_mesh::dds::Dds::parse(d) else { return };
    for mip in 0..3 {
        let _ = x.decode(d, 0, mip);
    }
}

fn text(d: &[u8]) {
    let s = String::from_utf8_lossy(d);
    let _ = openck_data::Ini::parse(&s);
    let _ = openck_papyrus::fragments::Source::parse_bytes(d);
    let _ = openck_dialogue::quest::views::View::parse(d);
    let _ = openck_json::import(d);
    // PapyrusCompiler output: both as stdout and as stderr.
    let _ = openck_papyrus::parse(&s, &s);
}

fn strings(d: &[u8]) {
    for k in [openck_data::stringtable::Kind::Strings, openck_data::stringtable::Kind::DlStrings, openck_data::stringtable::Kind::IlStrings] {
        if let Ok(mut t) = openck_data::stringtable::StringTable::parse(k, d) {
            let _ = t.to_bytes();
            let _ = t.iter().count();
            t.set(7, b"text");
            t.compact();
            let _ = openck_data::stringtable::StringTable::parse(k, &t.to_bytes()).expect("сжатая таблица читается");
        }
    }
}

fn small(d: &[u8]) {
    if let Ok(t) = openck_facegen::tri::Tri::decode(d) {
        let _ = t.encode();
    }
    if let Ok(f) = openck_dialogue::voice::Fuz::decode(d) {
        let _ = openck_dialogue::voice::Audio::parse(&f.audio);
        assert_eq!(openck_dialogue::voice::Fuz::decode(&f.encode()).map_err(|_| ()), Ok(f));
    }
    if let Ok(a) = openck_dialogue::voice::Audio::parse(d) {
        let _ = a.seconds();
    }
    let _ = openck_lod::files::LodSettings::decode(d);
    let _ = openck_lod::files::decode_lst(d);
    let _ = openck_lod::files::decode_btt(d);
    let _ = openck_dialogue::seq::decode(d);
}

fn pex(d: &[u8]) {
    if let Ok(mut p) = openck_papyrus::pex::Pex::decode(d) {
        let _ = p.encode();
        let _ = p.flag_names(u32::MAX);
        p.canonicalize();
        let _ = p.encode();
    }
}

/// Files with an extension, of widely varying sizes, at most `max` bytes.
fn pick(fs: &DataFs, ext: &str, count: usize, max: usize) -> Vec<Vec<u8>> {
    let mut v: Vec<String> = fs
        .paths()
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .filter(|p| p.ends_with(ext))
        .collect();
    v.sort();
    let step = (v.len() / (count * 2)).max(1);
    v.iter()
        .step_by(step)
        .filter_map(|p| fs.read(p).ok()?)
        .filter(|b| b.len() <= max)
        .take(count)
        .collect()
}

/// A small real plugin: a few records of each kind of group.
fn small_plugin(p: &Plugin) -> Vec<u8> {
    fn cut(es: &[openck_esp::Entry], depth: usize) -> Vec<openck_esp::Entry> {
        let mut out = Vec::new();
        for e in es {
            if out.len() >= if depth == 0 { 60 } else { 2 } {
                break;
            }
            match e {
                openck_esp::Entry::Record(r) if r.encoded_len() > 1500 => {}
                openck_esp::Entry::Record(_) => out.push(e.clone()),
                openck_esp::Entry::Group(g) => {
                    let mut n = openck_esp::Group::new(g.header);
                    n.entries = cut(&g.entries, depth + 1);
                    out.push(openck_esp::Entry::Group(n));
                }
            }
        }
        out
    }
    let mut q = p.clone();
    q.entries = cut(&p.entries, 0);
    q.to_bytes()
}

fn targets(data: &Path) -> Vec<Target> {
    let names: Vec<String> = ["Skyrim - Meshes0.bsa", "Skyrim - Misc.bsa", "Skyrim - Interface.bsa", "Skyrim - Textures0.bsa", "Skyrim - Meshes1.bsa", "Skyrim - Voices_en0.bsa", "Dwarfsphere.bsa"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let fs = DataFs::open(data, &names).expect("архивы игры");
    let mut records: BTreeMap<Sig, Vec<Vec<u8>>> = BTreeMap::new();
    let mut plugins = Vec::new();
    for n in ["Skyrim.esm", "Dawnguard.esm", "Dwarfsphere.esp", "ccQDRSSE001-SurvivalMode.esl"] {
        let Ok(p) = Plugin::open(data.join(n)) else { continue };
        p.visit(|_, r| {
            let v = records.entry(r.sig()).or_default();
            if v.len() < 40
                && let Ok(b) = r.decompressed()
                && b.len() < 20_000
            {
                v.push([&r.sig().0[..], &b].concat());
            }
        });
        plugins.push(small_plugin(&p));
    }
    // We build a small archive ourselves: real ones are too large.
    let mut archives = Vec::new();
    for flags in [openck_data::bsa::presets::MESHES, openck_data::bsa::presets::TEXTURES, openck_data::bsa::presets::UNCOMPRESSED] {
        let mut b = openck_data::bsa::ArchiveBuilder::new(flags, 1);
        for (i, f) in pick(&fs, ".nif", 6, 8000).into_iter().enumerate() {
            b.add(format!("meshes\\d{}\\f{i}.nif", i % 2).as_bytes(), f).unwrap();
        }
        let mut o = Vec::new();
        b.write(&mut o).unwrap();
        archives.push(o);
    }
    let mut texts = pick(&fs, ".psc", 20, 20_000);
    texts.push(b"Starting assembly of Zz\r\nZz.pas(88) : error: Error reading argument 2: Unknown assembly argument\r\nC:\\a\\Zz.psc(3,7): x\r\n".to_vec());
    texts.extend(pick(&fs, ".xml", 20, 40_000));
    texts.push(b"[General]\nsLanguage=RUSSIAN\n[Archive]\nsResourceArchiveList=a.bsa, b.bsa\n".to_vec());
    if let Some(p) = plugins.last() {
        let p = Plugin::parse(Bytes::from(p.clone())).unwrap();
        let mut j = Vec::new();
        openck_json::export(&p, &openck_json::ExportOptions::new("a.esp"), &mut j).unwrap();
        texts.push(j);
    }
    let mut smalls = pick(&fs, ".tri", 12, 60_000);
    for (e, n) in [(".fuz", 12), (".lod", 4), (".lst", 4), (".btt", 8), (".seq", 4), (".wav", 2), (".xwm", 4)] {
        smalls.extend(pick(&fs, e, n, 60_000));
    }
    let mut st = pick(&fs, ".strings", 3, 80_000);
    st.extend(pick(&fs, ".dlstrings", 3, 80_000));
    st.extend(pick(&fs, ".ilstrings", 3, 80_000));
    vec![
        Target { name: "record", seeds: records.values().flatten().cloned().collect(), run: record },
        Target { name: "field", seeds: records.values().flatten().cloned().collect(), run: record },
        Target { name: "plugin", seeds: plugins, run: plugin },
        Target { name: "hkx", seeds: havok(), run: hkx },
        Target { name: "rdot", seeds: vec![vec![0; 52], (0..208).map(|i| i as u8).collect()], run: rdot },
        Target { name: "psc", seeds: scripts(), run: psc },
        Target { name: "nif", seeds: pick(&fs, ".nif", 300, 60_000), run: nif },
        Target { name: "bsa", seeds: archives, run: bsa },
        Target { name: "dds", seeds: pick(&fs, ".dds", 60, 60_000), run: dds },
        Target { name: "pex", seeds: pick(&fs, ".pex", 120, 20_000), run: pex },
        Target { name: "strings", seeds: st, run: strings },
        Target { name: "small", seeds: smalls, run: small },
        Target { name: "text", seeds: texts, run: text },
    ]
}

struct Found {
    message: String,
    input: Vec<u8>,
    count: usize,
}

static LAST: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn thread() -> String {
    format!("{:?}", std::thread::current().id())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let secs: u64 = args.first().and_then(|s| s.parse().ok()).unwrap_or(20);
    let only: Vec<&String> = args.iter().skip(1).collect();
    let Some(data) = openck_testdata::data_dir() else { return };
    std::panic::set_hook(Box::new(|i| {
        let at = i.location().map_or(String::new(), |l| format!("{}:{}", l.file().replace('\\', "/"), l.line()));
        let m = i.payload_as_str().unwrap_or("?").chars().take(160).collect::<String>();
        LAST.lock().unwrap().insert(thread(), format!("{at}: {m}"));
    }));
    let out = std::env::temp_dir().join("openck-fuzz");
    let mut total = 0;
    for t in targets(&data) {
        if !only.is_empty() && !only.iter().any(|o| *o == t.name) {
            continue;
        }
        assert!(!t.seeds.is_empty(), "{}: нет образцов", t.name);
        let found: Mutex<BTreeMap<String, Found>> = Mutex::new(BTreeMap::new());
        let end = Instant::now() + Duration::from_secs(secs);
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let runs: u64 = std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads)
                .map(|k| {
                    let (t, found) = (&t, &found);
                    // A stack like the Windows main thread's: deep recursion must be found.
                    std::thread::Builder::new()
                        .stack_size(1 << 20)
                        .spawn_scoped(s, move || {
                            let mut h = DefaultHasher::new();
                            (t.name, k).hash(&mut h);
                            let mut r = Rng(h.finish() | 1);
                            let mut n = 0;
                            while Instant::now() < end {
                                let seed = &t.seeds[r.below(t.seeds.len())];
                                let d = if t.name == "field" { mutate_field(seed, &mut r) } else { mutate(seed, &mut r) };
                                let base = LIVE.with(Cell::get);
                                PEAK.with(|p| p.set(base.max(0) as usize));
                                let at = Instant::now();
                                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (t.run)(&d)));
                                let took = at.elapsed();
                                let used = PEAK.with(Cell::get).saturating_sub(base.max(0) as usize);
                                n += 1;
                                let add = |key: String, message: String| {
                                    let mut f = found.lock().unwrap();
                                    let e = f.entry(key).or_insert_with(|| Found { message, input: d.clone(), count: 0 });
                                    e.count += 1;
                                    if d.len() < e.input.len() {
                                        e.input = d.clone();
                                    }
                                };
                                if res.is_err() {
                                    let m = LAST.lock().unwrap().get(&thread()).cloned().unwrap_or_default();
                                    let key = m.split(": ").next().unwrap_or("").to_string();
                                    add(key, m);
                                }
                                // Compressed data is expanded, so the margin is large.
                                if used > (64 << 20) + d.len() * 64 {
                                    add("память".into(), format!("{} МБ на вход {} байт", used >> 20, d.len()));
                                }
                                if took > Duration::from_secs(2) {
                                    add("время".into(), format!("{took:?} на вход {} байт", d.len()));
                                }
                            }
                            n
                        })
                        .unwrap()
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).sum()
        });
        let found = found.into_inner().unwrap();
        println!("{:8} образцов {}, запусков {runs}, находок {}", t.name, t.seeds.len(), found.len());
        for (i, f) in found.values().enumerate() {
            let p = out.join(format!("{}-{i}.bin", t.name));
            let _ = std::fs::create_dir_all(&out);
            let _ = std::fs::write(&p, &f.input);
            println!("   ×{} {} → {}", f.count, f.message, p.display());
        }
        total += found.len();
    }
    std::process::exit((total > 0) as i32);
}
