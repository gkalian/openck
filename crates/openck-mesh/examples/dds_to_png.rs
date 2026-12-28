//! Debugging: `cargo run -p openck-mesh --example dds_to_png -- <archive.bsa> <path in archive> <out.png> [mip]` —
//! decode a texture and save it as PNG (RGBA, no filter compression).

use std::io::Write;

use flate2::{Compression, write::ZlibEncoder};
use openck_data::bsa::Archive;
use openck_mesh::dds::Dds;

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (archive, path, png) = match args.as_slice() {
        [a, p, o, ..] => (a, p, o),
        _ => {
            eprintln!("dds_to_png <архив.bsa> <путь в архиве> <выход.png> [мип]");
            std::process::exit(2);
        }
    };
    let mip: u32 = args.get(3).map_or(0, |m| m.parse().unwrap());
    let a = Archive::open(archive).unwrap();
    // The exact path or the first file whose path contains this substring.
    let i = a.find(path).or_else(|| {
        let p = path.to_lowercase();
        (0..a.files.len()).find(|&i| {
            String::from_utf8_lossy(&a.path_of(i))
                .to_lowercase()
                .contains(&p)
        })
    });
    let i = i.expect("нет файла в архиве");
    let path = &String::from_utf8_lossy(&a.path_of(i)).into_owned();
    let bytes = a.read(i).unwrap();
    let d = Dds::parse(&bytes).unwrap();
    let img = d.decode(&bytes, 0, mip).unwrap();
    let mut raw = Vec::with_capacity(img.rgba.len() + img.height as usize);
    for row in img.rgba.chunks_exact(img.width as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(&raw).unwrap();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&img.width.to_be_bytes());
    ihdr.extend_from_slice(&img.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z.finish().unwrap());
    chunk(&mut out, b"IEND", &[]);
    std::fs::write(png, out).unwrap();
    println!(
        "{path}: {:?} {}×{}, мип {mip} → {png}",
        d.format, img.width, img.height
    );
}
