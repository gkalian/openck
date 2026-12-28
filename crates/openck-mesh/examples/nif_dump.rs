//! Debugging: `cargo run -p openck-mesh --example nif_dump -- <archive.bsa> <path in archive>`: the model's blocks,
//! node transforms and scene meshes.

use openck_data::bsa::Archive;
use openck_mesh::nif::{Nif, Parsed, parse_block, scene};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [archive, path] = args.as_slice() else {
        eprintln!("nif_dump <архив.bsa> <путь в архиве>");
        std::process::exit(2);
    };
    let a = Archive::open(archive).unwrap();
    let i = a.find(path).expect("нет файла в архиве");
    let nif = Nif::parse(&a.read(i).unwrap()).unwrap();
    for (n, b) in nif.blocks.iter().enumerate() {
        let name = |s: i32| {
            nif.string(s)
                .map(|b| String::from_utf8_lossy(b).into_owned())
        };
        match parse_block(b, nif.header.bs_version) {
            Ok(Some(Parsed::Node(x))) => println!(
                "{n:>4} {} {:?} flags {:#x} {:?} дети {:?}",
                b.type_name,
                name(x.av.net.name),
                x.av.flags,
                x.av.transform,
                x.children
            ),
            Ok(Some(Parsed::TriShape(x))) => println!(
                "{n:>4} {} {:?} {:?} верш {} треуг {} shader {} alpha {} skin {}",
                b.type_name,
                name(x.av.net.name),
                x.av.transform,
                x.num_vertices,
                x.num_triangles,
                x.shader,
                x.alpha,
                x.skin
            ),
            Ok(Some(p)) => println!("{n:>4} {} {p:?}", b.type_name),
            Ok(None) => println!(
                "{n:>4} {} ({} байт, не разбирается)",
                b.type_name,
                b.data.len()
            ),
            Err(e) => println!("{n:>4} {} ошибка: {e}", b.type_name),
        }
    }
    let sc = scene(&nif).unwrap();
    for m in &sc.meshes {
        println!(
            "меш {} (блок {}): {:?}, материал: {:?}, скрыт {}",
            m.name,
            m.block,
            m.world,
            m.material.as_ref().and_then(|m| m.base_texture()),
            m.hidden
        );
    }
}
