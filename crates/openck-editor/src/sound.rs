//! Playing the sounds of the forms, and the buttons of the sound and world windows that work with files
//! (docs/ck/form-windows.md#эффекты-и-звук).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::Ui;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::{FormView, NONE};
use crate::i18n::tl;
use crate::layout::button;

/// The sound that is played: Windows reads it while it goes.
static NOW: Mutex<Vec<u8>> = Mutex::new(Vec::new());

#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(sound: *const u8, module: usize, flags: u32) -> i32;
}

/// Play a WAV file in place of what is played; an empty one is silence. `false`: Windows does not take it.
fn start(wav: Vec<u8>) -> bool {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(windows)]
    {
        // SAFETY: without a sound the function only stops the one that is played.
        unsafe { PlaySoundW(std::ptr::null(), 0, 0) };
        *now = wav;
        const ASYNC_FROM_MEMORY_NO_DEFAULT: u32 = 0x1 | 0x4 | 0x2;
        // SAFETY: the bytes stay in `NOW`, and they are changed only after the sound was stopped.
        now.is_empty() || unsafe { PlaySoundW(now.as_ptr(), 0, ASYNC_FROM_MEMORY_NO_DEFAULT) } != 0
    }
    #[cfg(not(windows))]
    {
        *now = wav;
        now.is_empty()
    }
}

/// The file to play: that of the chosen row, else the next one round, as the game takes any of them.
fn next(n: usize, row: usize, turn: &mut usize) -> Option<usize> {
    if row < n {
        return Some(row);
    }
    let i = turn.checked_rem(n)?;
    *turn = i + 1;
    Some(i)
}

fn play_form(s: &Session, form: &Form, view: &mut FormView) {
    let all = s.sound_paths(form);
    let row = if form.sig.0 == *b"SNDR" { view.row_of("Sounds") } else { NONE };
    let turn = view.rows.entry("Next sound").or_insert(0);
    let Some(i) = next(all.len(), row, turn) else { return view.fail(tl("There is no sound").into()) };
    match s.sound_wav(&all[i]).map(start) {
        Ok(true) => {}
        Ok(false) => view.fail(format!("{}: {}", tl("Windows does not play the file"), all[i])),
        Err(e) => view.fail(e.to_string()),
    }
}

/// A sound by its form: of a descriptor or of a marker.
pub fn play(s: &Session, view: &mut FormView, g: GlobalId) {
    match s.open_form(g) {
        Ok(f) => {
            // The row of the window is of another form.
            let row = view.rows.remove("Sounds");
            play_form(s, &f, view);
            view.rows.extend(row.map(|r| ("Sounds", r)));
        }
        Err(e) => view.fail(e.to_string()),
    }
}

pub fn stop() {
    TURN.fetch_add(1, Ordering::SeqCst);
    start(Vec::new());
}

/// The number of the sound that was asked for last: one that is unpacked too late is not played.
static TURN: AtomicUsize = AtomicUsize::new(0);

/// What a note of an animation does with a sound.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Said<'a> {
    Play(&'a str),
    Stop(&'a str),
}

/// A sequence of a model says `Sound: NAME [node]`, an animation `SoundPlay.NAME[.node]`, `SoundStop.NAME`.
fn said(note: &str) -> Option<Said<'_>> {
    if let Some(rest) = note.get(..6).filter(|h| h.eq_ignore_ascii_case("Sound:")).map(|_| &note[6..]) {
        return rest.split_whitespace().next().map(Said::Play);
    }
    let mut parts = note.trim().split('.');
    let head = parts.next()?.to_ascii_lowercase();
    let name = parts.next().filter(|n| !n.is_empty())?;
    match &head[..] {
        "soundplay" | "soundplayat" => Some(Said::Play(name)),
        "soundstop" | "soundrelease" => Some(Said::Stop(name)),
        _ => None,
    }
}

/// The sounds the notes name, by the name in lowercase.
pub fn voices<'a>(s: &Session, notes: impl Iterator<Item = &'a str>) -> HashMap<String, GlobalId> {
    let names = notes.filter_map(|n| if let Some(Said::Play(n)) = said(n) { Some(n.to_lowercase()) } else { None }).collect();
    s.sounds_named(&names)
}

/// Do what a note says. One sound is played at a time, the next one ends it. What cannot be played is not: a picture has
/// nowhere to complain.
pub fn hear(s: &Session, note: &str, voices: &HashMap<String, GlobalId>, last: &mut String) {
    match said(note) {
        Some(Said::Play(name)) => {
            let name = name.to_lowercase();
            let Some(form) = voices.get(&name).and_then(|g| s.open_form(*g).ok()) else { return };
            let all = s.sound_paths(&form);
            let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
            let Some(file) = turn.checked_rem(all.len()).and_then(|i| s.sound_file(&all[i]).ok()) else { return };
            *last = name;
            std::thread::spawn(move || {
                if let Ok(wav) = file.wav()
                    && TURN.load(Ordering::SeqCst) == turn
                {
                    start(wav);
                }
            });
        }
        Some(Said::Stop(name)) if last.eq_ignore_ascii_case(name) => stop(),
        _ => {}
    }
}

/// Play a WAV file that is in memory.
pub fn play_wav(wav: Vec<u8>) -> bool {
    TURN.fetch_add(1, Ordering::SeqCst);
    start(wav)
}

/// Play a file of the game or of a mod.
pub fn play_file(s: &Session, path: &str) -> Result<(), String> {
    TURN.fetch_add(1, Ordering::SeqCst);
    match s.sound_wav(path).map(start) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("{}: {path}", tl("Windows does not play the file"))),
        Err(e) => Err(e.to_string()),
    }
}

/// The button Play: what is in the window, applied or not.
pub fn play_button(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if button(ui, tl("Play")).clicked() {
        play_form(s, form, view);
    }
}

pub fn stop_button(ui: &mut Ui, _: &mut Session, _: &mut Form, _: &mut FormView) {
    stop_as(ui, "Stop playing");
}

pub fn stop_as(ui: &mut Ui, text: &'static str) {
    if button(ui, tl(text)).clicked() {
        stop();
    }
}

/// «Output Cell Ref Counts» of a world.
pub fn ref_counts(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if !button(ui, tl("Output Cell Ref Counts")).clicked() {
        return;
    }
    let name = format!("{}.txt", s.editor_id(form.form));
    let Some(to) = rfd::FileDialog::new().set_title(tl("Output Cell Ref Counts")).set_file_name(name).add_filter("Text File (Tab Delimited)", &["txt"]).save_file() else { return };
    let r = s.cell_ref_counts(form.form).and_then(|t| Ok(std::fs::write(to, t)?));
    view.note(r);
}

/// «Select Tree LOD Atlas»: the chosen file is copied to where the game looks for it.
pub fn tree_atlas(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if button(ui, tl("Select Tree LOD Atlas")).on_hover_text(tl("The chosen file is copied into the game folder at once")).clicked()
        && let Some(f) = rfd::FileDialog::new().set_directory(s.game.join("Data").join("Textures")).add_filter("Tree Billboard LOD Atlas", &["dds"]).pick_file()
    {
        view.note(s.set_tree_atlas(form.form, &f).map(|_| ()));
    }
}

pub fn tree_atlas_path(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let path = s.tree_atlas(form.form);
    let text = path.strip_prefix(&s.game).unwrap_or(&path).display().to_string();
    ui.disable();
    crate::layout::button_like(ui, &text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{folder, game, rec};

    /// Silence of a few samples, as a WAV file.
    fn wav() -> Vec<u8> {
        let fmt = [1u16.to_le_bytes(), 1u16.to_le_bytes()].concat();
        let rate = [8000u32.to_le_bytes(), 8000u32.to_le_bytes()].concat();
        let ends = [1u16.to_le_bytes(), 8u16.to_le_bytes()].concat();
        let body = [&b"WAVEfmt "[..], &16u32.to_le_bytes(), &fmt, &rate, &ends, b"data", &4u32.to_le_bytes(), &[128; 4]].concat();
        [&b"RIFF"[..], &(body.len() as u32).to_le_bytes(), &body].concat()
    }

    #[test]
    fn files_of_sounds() {
        let sounds = folder("sounds").join("Data").join("sound").join("fx");
        std::fs::create_dir_all(&sounds).unwrap();
        std::fs::write(sounds.join("a.wav"), wav()).unwrap();
        std::fs::write(sounds.join("bad.wav"), b"no sound").unwrap();
        let path = |p: &str| (b"ANAM", [p.as_bytes(), &[0]].concat());
        let records = vec![
            rec(b"SNDR", 0x801, "Two", vec![path("Data\\Sound\\FX\\A.wav"), path("Data\\Sound\\FX\\bad.wav")]),
            rec(b"SOUN", 0x802, "Marker", vec![(b"SDSC", 0x801u32.to_le_bytes().to_vec())]),
            rec(b"MUST", 0x803, "Track", vec![path("Data\\Music\\none.xwm")]),
        ];
        let s = game("sounds", records);
        let of = |g: u32| s.sound_paths(&s.open_form(GlobalId(g)).unwrap());
        assert_eq!(of(0x801), ["Data\\Sound\\FX\\A.wav", "Data\\Sound\\FX\\bad.wav"]);
        assert_eq!((of(0x802), of(0x803)), (of(0x801), vec!["Data\\Music\\none.xwm".to_string()]));
        assert_eq!(s.sound_wav(&of(0x801)[0]).unwrap(), wav());
        // The path may say `.xwm` where the file is a `.wav`, and the other way round.
        assert_eq!(s.sound_wav("FX\\a.xwm").unwrap(), wav());
        assert!(s.sound_wav(&of(0x801)[1]).is_err() && s.sound_wav(&of(0x803)[0]).is_err());
        std::fs::remove_dir_all(folder("sounds")).ok();
    }

    #[test]
    fn notes_name_sounds() {
        assert_eq!(said("Sound: DRSDrawbridgeOpen SoundNode"), Some(Said::Play("DRSDrawbridgeOpen")));
        assert_eq!(said("SoundPlay.WPNSwing"), Some(Said::Play("WPNSwing")));
        assert_eq!((said("soundPlay.A"), said("SoundPlayAt.B.Node01")), (Some(Said::Play("A")), Some(Said::Play("B"))));
        assert_eq!((said("SoundStop.A"), said("SoundStop.")), (Some(Said::Stop("A")), None));
        for no in ["start", "Sound:", "2_SoundPlay.A", "FootLeft", "", "Звук"] {
            assert_eq!(said(no), None, "{no}");
        }
        let s = game("voices", vec![rec(b"SNDR", 0x801, "Creak", vec![]), rec(b"SOUN", 0x802, "Creak", vec![]), rec(b"SOUN", 0x803, "Swing", vec![])]);
        let v = voices(&s, ["Sound: CREAK", "SoundPlay.Swing", "SoundPlay.None", "SoundStop.Creak"].into_iter());
        assert_eq!(v, HashMap::from([("creak".to_string(), GlobalId(0x801)), ("swing".to_string(), GlobalId(0x803))]));
        std::fs::remove_dir_all(folder("voices")).ok();
    }

    #[test]
    fn sounds_go_round() {
        let mut turn = 0;
        let all: Vec<_> = (0..4).map(|_| next(3, NONE, &mut turn)).collect();
        assert_eq!(all, [Some(0), Some(1), Some(2), Some(0)]);
        assert_eq!((next(3, 2, &mut turn), next(0, NONE, &mut turn)), (Some(2), None));
    }

    #[test]
    fn an_atlas_is_copied() {
        let mut s = game("atlas", vec![rec(b"WRLD", 0x801, "Land", vec![])]);
        let (g, from) = (GlobalId(0x801), folder("atlas").join("new.dds"));
        std::fs::write(&from, b"one").unwrap();
        let to = s.set_tree_atlas(g, &from).unwrap();
        assert!(to.ends_with("Data/Textures/Terrain/Land/Trees/LandTreeLOD.dds"));
        std::fs::write(&from, b"two").unwrap();
        s.set_tree_atlas(g, &from).unwrap();
        assert_eq!((std::fs::read(&to).unwrap(), std::fs::read(to.with_extension("dds.bak")).unwrap()), (b"two".to_vec(), b"one".to_vec()));
        // The atlas itself is not copied over itself.
        s.set_tree_atlas(g, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"two");
        std::fs::remove_dir_all(folder("atlas")).ok();
    }
}
