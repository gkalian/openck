//! Comparing variants of the CK normals rule with LAND saved by the CK.
//!
//!     cargo run --release -p openck-world --example normals_ck -- <plugin> [sample.esp]
//!
//! Without a sample: all LAND points of the plugin. With a sample (the same plugin edited in the CK): separately the
//! points
//! whose own height or a neighbour's height changed ("under the brush"), and the other points of the edited cells.
//! The game folder comes from `OPENCK_SKYRIM_DIR`. The variants follow the CK code
//! (docs/formats/land.md#vnml--нормали).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use openck_world::land::format::*;
use openck_esp::Plugin;
use openck_plugins::{GlobalId, LoadOrder, PluginSet, parse_ccc};
use openck_world::{CellKind, World};

#[derive(Clone, Copy, Debug)]
enum Unit {
    Exact,
    Fast,
}
#[derive(Clone, Copy, Debug)]
enum Seam {
    /// The average of the packed values, fraction dropped (the old rule).
    Packed,
    /// As in the CK code: the sum of normalized unpacked values divided by the count, ×127, truncated.
    Unit,
}
#[derive(Clone, Copy, Debug)]
enum Renorm {
    None,
    Once,
    Loop,
}

/// Fast square root table: the mantissa of √x by the 7 top mantissa bits of x and the exponent parity.
fn table() -> [u32; 256] {
    let mut t = [0; 256];
    for i in 0..128u32 {
        t[i as usize] = f32::from_bits((0x3f80 | i) << 16).sqrt().to_bits() & 0x7fffff;
        t[128 + i as usize] = f32::from_bits((0x4000 | i) << 16).sqrt().to_bits() & 0x7fffff;
    }
    t
}

fn fast_sqrt(t: &[u32; 256], x: f32) -> f32 {
    if x == 0.0 {
        return 0.0;
    }
    let b = x.to_bits();
    let e = ((b >> 23) as u16).wrapping_sub(0x7f) as i16;
    let mut m = b & 0x7fffff;
    if e & 1 != 0 {
        m |= 0x800000;
    }
    f32::from_bits(t[(m >> 16) as usize] | (((e >> 1) + 0x7f) as u32) << 23)
}

fn unit(t: &[u32; 256], u: Unit, v: [f32; 3]) -> [f32; 3] {
    let l2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    let s = match u {
        Unit::Exact => {
            if l2 == 0.0 {
                0.0
            } else {
                1.0 / l2.sqrt()
            }
        }
        Unit::Fast => {
            if l2 == 0.0 {
                0.0
            } else {
                1.0 / fast_sqrt(t, l2)
            }
        }
    };
    v.map(|x| x * s)
}

fn pack(v: [f32; 3]) -> [i32; 3] {
    v.map(|x| (x * 127.0) as i32)
}

/// Unpacking as the CK does when reading: /127 and exact normalization.
fn unpack(n: [i32; 3]) -> [f32; 3] {
    let v = n.map(|x| x as f32 / 127.0);
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l <= 0.0 { [0.0; 3] } else { v.map(|x| x * (1.0 / l)) }
}

#[derive(Clone, Copy, Debug)]
struct Variant {
    face: Unit,
    sum: Unit,
    seam: Seam,
    renorm: Renorm,
}

/// The normal of world point (gx, gy); `z(dx, dy)` is the neighbour's height, `None` means no point.
fn normal(t: &[u32; 256], v: Variant, gx: i32, gy: i32, z: &impl Fn(i32, i32) -> Option<f32>) -> [i32; 3] {
    const RING: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
    let z0 = z(0, 0).unwrap_or(0.0);
    let edge = |(x, y): (i32, i32)| [x as f32 * SPACING, y as f32 * SPACING, z(x, y).unwrap_or(z0) - z0];
    let face = |a: [f32; 3], b: [f32; 3]| {
        unit(t, v.face, [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]])
    };
    let (sx, sy) = (gx.rem_euclid(16) == 0, gy.rem_euclid(16) == 0);
    let mut sums = [[[0f32; 3]; 2]; 2];
    let mut used = [[false; 2]; 2];
    // ZZ_ORDER: ring goes around starting from the east; rows/rows2 go through squares by rows (SW, SE, NW, NE), the
    // two
    // triangles of a square in one or the other order.
    let order = std::env::var("ZZ_ORDER").unwrap_or("ring".into());
    let cells: [usize; 4] = if order == "ring" { [0, 2, 4, 6] } else { [4, 6, 2, 0] };
    for i in cells {
        let (a, m, b) = (RING[i], RING[i + 1], RING[(i + 2) % 8]);
        let (a, b) = if order == "rows2" { (b, a) } else { (a, b) };
        let (qx, qy) = (usize::from(sx && m.0 > 0), usize::from(sy && m.1 > 0));
        used[qx][qy] = true;
        let q = &mut sums[qx][qy];
        let mut add = |p, r| {
            let n = face(edge(p), edge(r));
            (0..3).for_each(|k| q[k] += n[k]);
        };
        if (gx + gy).rem_euclid(2) == 0 {
            add(a, m);
            add(m, b);
        } else {
            add(a, b);
        }
    }
    let parts: Vec<[i32; 3]> = (0..4)
        .filter(|i| used[i / 2][i % 2])
        .map(|i| pack(unit(t, v.sum, sums[i / 2][i % 2])))
        .collect();
    let mut n = if parts.len() == 1 {
        parts[0]
    } else {
        match v.seam {
            Seam::Packed => {
                let mut s = [0i32; 3];
                parts.iter().for_each(|p| (0..3).for_each(|k| s[k] += p[k]));
                s.map(|x| (x as f32 / parts.len() as f32) as i32)
            }
            Seam::Unit => {
                let mut s = [0f32; 3];
                parts.iter().for_each(|p| {
                    let u = unpack(*p);
                    (0..3).for_each(|k| s[k] += u[k]);
                });
                pack(s.map(|x| x / parts.len() as f32))
            }
        }
    };
    let times = match v.renorm {
        Renorm::None => 0,
        Renorm::Once => 1,
        Renorm::Loop => 4,
    };
    for _ in 0..times {
        let next = pack(unpack(n));
        if next == n {
            break;
        }
        n = next;
    }
    n
}

/// The best variant: faces with the fast root, the sum exact, the seam as in the code, normalization repeated.
const BEST: usize = 17;

type Key = (GlobalId, i32, i32);

fn heights_of(set: &PluginSet, world: &World, want: &HashSet<Key>) -> HashMap<Key, Vec<f32>> {
    let mut zs = HashMap::new();
    for &(w, x, y) in want {
        let Some(c) = world.cell_at(w, x, y) else { continue };
        let Some(l) = world.land_of(c) else { continue };
        let (_, rec) = set.winner(l).unwrap();
        if let Some(h) = Land::decode(&rec.fields().unwrap()).heights {
            zs.insert((w, x, y), h.zs());
        }
    }
    zs
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let target = args.first().cloned().unwrap_or("legacyorsinium.esm".into());
    let sample = args.get(1).map(PathBuf::from);
    let data = openck_testdata::data_dir().expect("OPENCK_SKYRIM_DIR");
    let root = data.parent().unwrap();
    let ccc = std::fs::read_to_string(root.join("Skyrim.ccc")).unwrap_or_default();
    let all = LoadOrder::build(&data, &[(target.clone(), true)], &parse_ccc(&ccc)).unwrap();
    let order = all.with_masters_of(&target).unwrap();
    let open = |alt: Option<&PathBuf>| {
        let list = order
            .entries
            .iter()
            .map(|e| {
                let path = match alt {
                    Some(a) if e.name.eq_ignore_ascii_case(&target) => a.clone(),
                    _ => data.join(&e.name),
                };
                (e.clone(), Plugin::open(path).unwrap())
            })
            .collect();
        PluginSet::from_plugins(list).unwrap()
    };
    let set = open(sample.as_ref());
    let p = set.position(&target).unwrap();
    let world = World::build(&set).unwrap();
    let mut mine = Vec::new();
    let mut want = HashSet::new();
    for part in world.lands.values() {
        if part.plugin != p || part.deleted {
            continue;
        }
        if let Some(CellKind::Exterior { world: w, x, y }) = world.cells.get(&part.cell).map(|c| c.kind) {
            mine.push((w, x, y));
            for a in -1..=1 {
                for b in -1..=1 {
                    want.insert((w, x + a, y + b));
                }
            }
        }
    }
    let zs = heights_of(&set, &world, &want);
    // Old heights (before the edit), only with a sample.
    let before = sample.as_ref().map(|_| {
        let o = open(None);
        let wo = World::build(&o).unwrap();
        heights_of(&o, &wo, &want)
    });
    let z_at = |w: GlobalId, gx: i32, gy: i32, m: &HashMap<Key, Vec<f32>>| -> Option<f32> {
        let (x, c) = (gx.div_euclid(32), gx.rem_euclid(32));
        let (y, r) = (gy.div_euclid(32), gy.rem_euclid(32));
        // A point on the edge is in two cells; the one that has it is used.
        m.get(&(w, x, y))
            .map(|v| v[r as usize * SIDE + c as usize])
            .or_else(|| if c == 0 { m.get(&(w, x - 1, y)).map(|v| v[r as usize * SIDE + 32]) } else { None })
            .or_else(|| if r == 0 { m.get(&(w, x, y - 1)).map(|v| v[32 * SIDE + c as usize]) } else { None })
    };
    let t = table();
    let mut variants = Vec::new();
    for face in [Unit::Exact, Unit::Fast] {
        for sum in [Unit::Exact, Unit::Fast] {
            for seam in [Seam::Packed, Seam::Unit] {
                for renorm in [Renorm::None, Renorm::Once, Renorm::Loop] {
                    variants.push(Variant { face, sum, seam, renorm });
                }
            }
        }
    }
    // (variant, group) → (exact, total)
    let mut st: BTreeMap<(usize, &str), (usize, usize)> = BTreeMap::new();
    let mut cells = 0;
    for &(w, x, y) in &mine {
        let Some(c) = world.cell_at(w, x, y) else { continue };
        let Some(l) = world.land_of(c) else { continue };
        let (_, rec) = set.winner(l).unwrap();
        let Some(stored) = Land::decode(&rec.fields().unwrap()).normals else { continue };
        if !zs.contains_key(&(w, x, y)) {
            continue;
        }
        // Under the brush: the height of the point or of a 3 × 3 neighbour differs from before the edit.
        let brushed = |gx: i32, gy: i32| -> Option<bool> {
            let b = before.as_ref()?;
            Some((-1..=1).any(|dy| {
                (-1..=1).any(|dx| z_at(w, gx + dx, gy + dy, &zs) != z_at(w, gx + dx, gy + dy, b))
            }))
        };
        let mut changed = before.is_none();
        let mut todo = Vec::new();
        for r in 0..SIDE as i32 {
            for cc in 0..SIDE as i32 {
                let (gx, gy) = (x * 32 + cc, y * 32 + r);
                let g = match brushed(gx, gy) {
                    None => "все",
                    Some(true) => {
                        changed = true;
                        "под кистью"
                    }
                    Some(false) => "прочие",
                };
                todo.push((r, cc, gx, gy, g));
            }
        }
        if !changed {
            continue;
        }
        cells += 1;
        for (r, cc, gx, gy, g) in todo {
            let want = stored[(r * 33 + cc) as usize].map(|b| b as i8 as i32);
            let z = |dx: i32, dy: i32| z_at(w, gx + dx, gy + dy, &zs);
            for (i, v) in variants.iter().enumerate() {
                let got = normal(&t, *v, gx, gy, &z);
                let e = st.entry((i, g)).or_default();
                e.1 += 1;
                e.0 += (got == want) as usize;
                if i == BEST && got != want && std::env::var_os("ZZ_MISS").is_some() {
                    let own = before.as_ref().map(|b| z_at(w, gx, gy, &zs) != z_at(w, gx, gy, b));
                    println!(
                        "промах {g} ({x},{y}) r{r} c{cc} шов {} своя высота другая {own:?}: CK {want:?}, у нас {got:?}, z {:?}",
                        gx.rem_euclid(16) == 0 || gy.rem_euclid(16) == 0,
                        z(0, 0)
                    );
                }
            }
        }
    }
    println!("{target}: ячеек {cells}");
    for ((i, g), (ok, all)) in &st {
        println!("{:?} {g}: {:.1} % из {all}", variants[*i], 100.0 * *ok as f64 / (*all).max(1) as f64);
    }
}
