//! How many sounds of the game open as WAV: `sound_probe <game folder> [step]`, every `step`-th descriptor.
use openck_session::{Active, OpenOptions, Session};

fn main() {
    let mut a = std::env::args().skip(1);
    let game = a.next().expect("the game folder").into();
    let step: usize = a.next().and_then(|x| x.parse().ok()).unwrap_or(40);
    let mut s = Session::open(&OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active: Active::New("Probe.esp".into()) }).unwrap();
    for sig in [b"SNDR", b"MUST"] {
        let (mut good, mut all) = (0, 0);
        for g in s.forms_of(openck_esp::Sig(*sig)).into_iter().step_by(step) {
            let f = s.open_form(g).unwrap();
            for p in s.sound_paths(&f).iter().take(1) {
                all += 1;
                match s.sound_wav(p) {
                    Ok(b) => good += usize::from(b.starts_with(b"RIFF")),
                    Err(e) => eprintln!("{e}"),
                }
            }
        }
        println!("{}: {good} из {all}", String::from_utf8_lossy(sig));
    }
}
