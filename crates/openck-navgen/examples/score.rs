//! Similarity to the Bethesda navmesh: what share of its area is built (recall) and what share of our area it has
//! (precision). `cargo run --release -p openck-navgen --example score -- tune|test [parameter=value …]`
include!("../tests/common/mod.rs");

fn main() {
    let mut p = Params::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    for a in args.iter().filter(|a| !a.starts_with("only=")) {
        let Some((k, v)) = a.split_once('=') else {
            continue;
        };
        let v: f32 = v.parse().unwrap();
        match k {
            "cell" => p.cell = v,
            "ch" => p.cell_height = v,
            "height" => p.height = v,
            "radius" => p.radius = v,
            "climb" => p.climb = v,
            "slope" => p.slope = v,
            "error" => p.error = v,
            "min" => p.min_region = v as u16,
            "merge" => p.merge_region = v as u16,
            "off" => p.off = v,
            "edge" => p.edge = v,
            "tight" => p.tight = (v >= 0.0).then_some(v),
            "island" => p.island = v,
            "gap" => p.gap = v,
            "passage" => p.passage = v as usize,
            _ => panic!("{k}"),
        }
    }
    let half = usize::from(args.iter().any(|a| a == "test"));
    let Some(g) = Game::load() else { return };
    let step = args
        .iter()
        .find_map(|a| a.strip_prefix("step")?.parse().ok())
        .unwrap_or(1);
    // Individual cells: only=part of the name.
    if let Some(n) = args.iter().find_map(|a| a.strip_prefix("only=")) {
        let v: Vec<_> = g
            .world
            .interiors()
            .into_iter()
            .filter(|c| c.edid.contains(n) && !g.world.navmeshes_in(c.id).is_empty())
            .map(|c| c.id)
            .collect();
        println!("{}", g.score(&v, &p));
        return;
    }
    let s = if args.iter().any(|a| a == "ext") {
        g.exteriors(half, &p, step)
    } else {
        g.interiors(half, &p, step)
    };
    println!("{p:?}\n{s}");
}
