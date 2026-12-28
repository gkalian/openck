//! A sound heard through a reverb as its window has it: the buttons Test, Play and Stop of the Reverb Settings window
//! (docs/ck/form-windows.md#эффекты-и-звук). As in the CK, it is the reverb of XAudio2 that is heard: the sound goes to
//! the speakers and, as loud as its output model says, through the effect.

use eframe::egui::Ui;
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::forms::FormView;
use crate::i18n::tl;
use crate::layout::{button, choose_new};

/// The reverb as the effect takes it (`XAUDIO2FX_REVERB_PARAMETERS`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Room {
    reflections_delay: u32,
    reverb_delay: u8,
    diffusion: u8,
    low_gain: u8,
    high_gain: u8,
    hf_reference: f32,
    room: f32,
    room_hf: f32,
    reflections: f32,
    reverb: f32,
    decay: f32,
    density: f32,
}

impl Room {
    /// From `DATA` of a REVB: the units of I3DL2, then those of the effect by the rules of its header.
    fn of(d: &[u8]) -> Option<Room> {
        let word = |i: usize| Some(f32::from(u16::from_le_bytes([*d.get(i)?, *d.get(i + 1)?])));
        let byte = |i: usize| d.get(i).map(|b| f32::from(*b));
        // Whole decibels.
        let db = |i: usize| d.get(i).map(|b| f32::from(*b as i8));
        let (decay, ratio) = (word(0)? / 1000.0, byte(8)? / 100.0);
        let gain = |x: f32| (8 + (x as i32).clamp(-8, 0)) as u8;
        let bend = 4.0 * ratio.max(0.01).log10();
        let (low_gain, high_gain) = if ratio >= 1.0 { (gain(-bend), 8) } else { (8, gain(bend)) };
        Some(Room {
            reflections_delay: (byte(9)? * 1.2).clamp(1.0, 299.0) as u32,
            reverb_delay: byte(10)?.min(84.0) as u8,
            diffusion: (byte(11)? * 0.15) as u8,
            low_gain,
            high_gain,
            hf_reference: word(2)?,
            room: db(4)?,
            room_hf: db(5)?,
            reflections: db(6)?,
            reverb: db(7)?,
            decay: if ratio >= 1.0 { decay * ratio } else { decay },
            density: byte(12)?,
        })
    }

    /// The packed structure of XAudio 2.9. The effect refuses numbers past its bounds.
    fn bytes(&self) -> Vec<u8> {
        let mut out = 100f32.to_le_bytes().to_vec(); // only the reverb: the sound itself goes past it
        out.extend(self.reflections_delay.to_le_bytes());
        // The delays of the rear and the side speakers, the places of the speakers.
        out.extend([self.reverb_delay, 5, 5, 6, 6, 27, 27, self.diffusion, self.diffusion]);
        out.extend([self.low_gain, 4, self.high_gain, 6]);
        let (room, room_hf) = (self.room.clamp(-100.0, 0.0), self.room_hf.clamp(-100.0, 0.0));
        let gains = [self.reflections.clamp(-100.0, 20.0), self.reverb.clamp(-100.0, 20.0)];
        for x in [self.hf_reference.clamp(20.0, 20000.0), room, room_hf, gains[0], gains[1], self.decay.max(0.1), self.density.min(100.0), 100.0] {
            out.extend(x.to_le_bytes());
        }
        out.extend(0u32.to_le_bytes());
        out
    }
}

/// The format and the samples of a WAV file.
fn samples(wav: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut rest = wav.strip_prefix(b"RIFF")?.get(4..)?.strip_prefix(b"WAVE")?;
    let mut format = None;
    while let Some((head, body)) = rest.split_at_checked(8) {
        let size = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
        let data = &body[..size.min(body.len())];
        match &head[..4] {
            b"fmt " if data.len() >= 16 => {
                let mut f = data.to_vec();
                f.resize(f.len().max(18), 0);
                format = Some(f);
            }
            b"data" => return Some((format?, data.to_vec())),
            _ => {}
        }
        rest = body.get(size + size % 2..).unwrap_or_default();
    }
    None
}

#[cfg(windows)]
mod player {
    //! XAudio 2.9 of Windows by its tables of methods. It is loaded when it is needed: without it all else works.

    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::Mutex;

    type Ptr = *mut c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: Ptr, flags: u32) -> Ptr;
        fn GetProcAddress(module: Ptr, name: *const u8) -> Ptr;
    }

    #[repr(C, packed)]
    struct Effect {
        object: Ptr,
        on: i32,
        channels: u32,
    }
    /// A number of something and where it lies: a chain of effects, a list of voices to send to.
    #[repr(C, packed)]
    struct Several {
        count: u32,
        first: *const c_void,
    }
    #[repr(C, packed)]
    struct Send {
        flags: u32,
        voice: Ptr,
    }
    #[repr(C, packed)]
    struct Buffer {
        flags: u32,
        bytes: u32,
        data: *const u8,
        /// The part that is played and the one that is repeated: all of it, once.
        parts: [u32; 5],
        context: Ptr,
    }

    /// The method number `i` of an object.
    ///
    /// # Safety
    /// `object` is alive, and `F` is the type of that method.
    unsafe fn method<F: Copy>(object: Ptr, i: usize) -> F {
        unsafe { std::mem::transmute_copy(&*(*object.cast::<*const Ptr>()).add(i)) }
    }

    struct Player {
        engine: Ptr,
        master: Ptr,
        reverb: Ptr,
        source: Ptr,
        /// What the source reads.
        data: Vec<u8>,
    }
    // SAFETY: XAudio2 may be called from any thread, and the lock lets in one at a time.
    unsafe impl std::marker::Send for Player {}

    static PLAYER: Mutex<Option<Player>> = Mutex::new(None);

    fn ok(hr: i32, what: &str) -> Result<(), String> {
        if hr < 0 { Err(format!("XAudio2 {what}: {hr:08X}")) } else { Ok(()) }
    }

    impl Player {
        fn new(room: &[u8]) -> Result<Player, String> {
            const SYSTEM32: u32 = 0x800;
            let name: Vec<u16> = "xaudio2_9.dll\0".encode_utf16().collect();
            // SAFETY: the signatures are those of xaudio2.h and xaudio2fx.h; what is pointed at lives through the calls,
            // the reverb is held by its voice, and the voices and the engine live as long as the program.
            unsafe {
                let dll = LoadLibraryExW(name.as_ptr(), null_mut(), SYSTEM32);
                let (create, effect) = (GetProcAddress2(dll, c"XAudio2Create"), GetProcAddress2(dll, c"CreateAudioReverb"));
                if create.is_null() || effect.is_null() {
                    return Err("xaudio2_9.dll".into());
                }
                let create: unsafe extern "system" fn(*mut Ptr, u32, u32) -> i32 = std::mem::transmute(create);
                let effect: unsafe extern "system" fn(*mut Ptr) -> i32 = std::mem::transmute(effect);
                let mut p = Player { engine: null_mut(), master: null_mut(), reverb: null_mut(), source: null_mut(), data: Vec::new() };
                ok(create(&mut p.engine, 0, 1), "Create")?;
                let release = |x: Ptr| method::<unsafe extern "system" fn(Ptr) -> u32>(x, 2)(x);
                type Master = unsafe extern "system" fn(Ptr, *mut Ptr, u32, u32, u32, *const u16, *const c_void, i32) -> i32;
                const GAME_EFFECTS: i32 = 6;
                let made = (|| {
                    ok(method::<Master>(p.engine, 7)(p.engine, &mut p.master, 0, 0, 0, null(), null(), GAME_EFFECTS), "CreateMasteringVoice")?;
                    let mut fx = null_mut();
                    ok(effect(&mut fx), "CreateAudioReverb")?;
                    let one = Effect { object: fx, on: 1, channels: 2 };
                    let chain = Several { count: 1, first: (&raw const one).cast() };
                    type Submix = unsafe extern "system" fn(Ptr, *mut Ptr, u32, u32, u32, u32, *const Several, *const Several) -> i32;
                    let hr = method::<Submix>(p.engine, 6)(p.engine, &mut p.reverb, 2, 48000, 0, 0, null(), &chain);
                    release(fx);
                    ok(hr, "CreateSubmixVoice")?;
                    p.set(room)
                })();
                if let Err(e) = made {
                    // The voices go with the engine.
                    release(p.engine);
                    return Err(e);
                }
                Ok(p)
            }
        }

        fn set(&self, room: &[u8]) -> Result<(), String> {
            type Set = unsafe extern "system" fn(Ptr, u32, *const c_void, u32, u32) -> i32;
            // SAFETY: the voice is alive, the parameters are copied by the call.
            ok(unsafe { method::<Set>(self.reverb, 6)(self.reverb, 0, room.as_ptr().cast(), room.len() as u32, 0) }, "SetEffectParameters")
        }

        fn stop(&mut self) {
            let source = std::mem::replace(&mut self.source, null_mut());
            if !source.is_null() {
                // SAFETY: the voice is alive; the call returns when nothing reads its data any more.
                unsafe { method::<unsafe extern "system" fn(Ptr)>(source, 18)(source) };
            }
        }

        fn play(&mut self, format: &[u8], data: Vec<u8>, send: f32) -> Result<(), String> {
            self.stop();
            self.data = data;
            let to = [Send { flags: 0, voice: self.master }, Send { flags: 0, voice: self.reverb }];
            let sends = Several { count: 2, first: to.as_ptr().cast() };
            let channels = u32::from(format[2]).max(1);
            let levels = vec![send; 2 * channels as usize];
            let bytes = self.data.len() as u32;
            let buffer = Buffer { flags: 0x40, bytes, data: self.data.as_ptr(), parts: [0; 5], context: null_mut() };
            type Source = unsafe extern "system" fn(Ptr, *mut Ptr, *const u8, u32, f32, Ptr, *const Several, *const Several) -> i32;
            type Matrix = unsafe extern "system" fn(Ptr, Ptr, u32, u32, *const f32, u32) -> i32;
            type Submit = unsafe extern "system" fn(Ptr, *const Buffer, *const c_void) -> i32;
            type Start = unsafe extern "system" fn(Ptr, u32, u32) -> i32;
            // SAFETY: the format is at least a whole WAVEFORMATEX, `levels` has a number for every pair of channels, and
            // the samples stay in `self.data` until the voice is destroyed.
            unsafe {
                ok(method::<Source>(self.engine, 5)(self.engine, &mut self.source, format.as_ptr(), 0, 2.0, null_mut(), &sends, null()), "CreateSourceVoice")?;
                let v = self.source;
                ok(method::<Matrix>(v, 16)(v, self.reverb, channels, 2, levels.as_ptr(), 0), "SetOutputMatrix")?;
                ok(method::<Submit>(v, 21)(v, &buffer, null()), "SubmitSourceBuffer")?;
                ok(method::<Start>(v, 19)(v, 0, 0), "Start")
            }
        }
    }

    #[allow(non_snake_case)]
    unsafe fn GetProcAddress2(dll: Ptr, name: &std::ffi::CStr) -> Ptr {
        if dll.is_null() { dll } else { unsafe { GetProcAddress(dll, name.as_ptr().cast()) } }
    }

    fn with<T>(f: impl FnOnce(&mut Option<Player>) -> T) -> T {
        f(&mut PLAYER.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn play(room: &[u8], format: &[u8], data: Vec<u8>, send: f32) -> Result<(), String> {
        with(|p| {
            if p.is_none() {
                *p = Some(Player::new(room)?);
            }
            let p = p.as_mut().unwrap();
            p.set(room)?;
            p.play(format, data, send)
        })
    }

    /// The reverb of what is played.
    pub fn set(room: &[u8]) {
        with(|p| p.as_ref().map(|p| p.set(room)));
    }

    pub fn stop() {
        with(|p| p.iter_mut().for_each(Player::stop));
    }
}

#[cfg(not(windows))]
mod player {
    pub fn play(_: &[u8], _: &[u8], _: Vec<u8>, _: f32) -> Result<(), String> {
        Err("XAudio2".into())
    }
    pub fn set(_: &[u8]) {}
    pub fn stop() {}
}

/// The sound a reverb is tried on, and the reverb it was played with.
#[derive(Default)]
pub struct Trial {
    sound: Option<GlobalId>,
    room: Option<Room>,
}

fn room(form: &Form) -> Option<Room> {
    Room::of(&form.bytes(b"DATA")?)
}

fn play(s: &Session, form: &Form, view: &mut FormView) -> Result<(), String> {
    let (Some(g), Some(room)) = (view.trial.sound, room(form)) else { return Ok(()) };
    let sound = s.open_form(g).map_err(|e| e.to_string())?;
    let all = s.sound_paths(&sound);
    let turn = view.rows.entry("Next sound").or_insert(0);
    let Some(i) = turn.checked_rem(all.len()) else { return Err(tl("There is no sound").into()) };
    *turn = i + 1;
    let wav = s.sound_wav(&all[i]).map_err(|e| e.to_string())?;
    let Some((format, data)) = samples(&wav) else { return Err(format!("{}: {}", tl("Windows does not play the file"), all[i])) };
    crate::sound::stop();
    player::play(&room.bytes(), &format, data, s.reverb_send(&sound))?;
    view.trial.room = Some(room);
    Ok(())
}

/// The button Test: the sound to try the reverb on. Its name is on the button then.
pub fn test_button(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let shown = view.trial.sound.map_or_else(|| tl("Test").to_string(), |g| s.editor_id(g));
    let at = button(ui, &shown);
    if let Some(g) = choose_new(ui, s, view, "Test", &[Sig(*b"SNDR")], &at, at.clicked()) {
        view.trial.sound = Some(g);
    }
    // What is heard changes with the sliders.
    if let Some(now) = room(form).filter(|r| view.trial.room.is_some_and(|was| was != *r)) {
        view.trial.room = Some(now);
        player::set(&now.bytes());
    }
}

pub fn play_button(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    if view.trial.sound.is_none() {
        ui.disable();
    }
    if button(ui, tl("Play")).clicked()
        && let Err(e) = play(s, form, view)
    {
        view.fail(e);
    }
}

pub fn stop_button(ui: &mut Ui, _: &mut Session, _: &mut Form, view: &mut FormView) {
    if view.trial.sound.is_none() {
        ui.disable();
    }
    if button(ui, tl("Stop")).clicked() {
        player::stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `DATA` in the order of the record.
    fn data(decay: u16, hf: u16, db: [i8; 4], rest: [u8; 5]) -> Vec<u8> {
        [&decay.to_le_bytes()[..], &hf.to_le_bytes(), &db.map(|x| x as u8), &rest, &[0]].concat()
    }

    #[test]
    fn units_of_the_effect() {
        let r = Room::of(&data(2000, 5000, [-10, -3, -7, 1], [50, 100, 25, 100, 60])).unwrap();
        // 4·log10(0.5) is −1.2: one step down of the high tones.
        assert_eq!((r.low_gain, r.high_gain, r.decay), (8, 7, 2.0));
        assert_eq!((r.reflections_delay, r.reverb_delay, r.diffusion), (120, 25, 15));
        assert_eq!([r.room, r.room_hf, r.reflections, r.reverb, r.density], [-10.0, -3.0, -7.0, 1.0, 60.0]);
        // Longer high tones: the low ones are the shorter.
        let r = Room::of(&data(2000, 5000, [0; 4], [200, 250, 250, 0, 0])).unwrap();
        assert_eq!((r.low_gain, r.high_gain, r.decay), (7, 8, 4.0));
        assert_eq!((r.reflections_delay, r.reverb_delay), (299, 84));
        assert_eq!(Room::of(&data(2000, 5000, [0; 4], [100, 0, 0, 0, 0])).unwrap().reflections_delay, 1);
        assert_eq!(Room::of(&[0; 5]), None);
    }

    #[test]
    fn packed() {
        let b = Room::of(&data(2000, 5000, [-10, -3, -7, 1], [50, 100, 25, 100, 60])).unwrap().bytes();
        assert_eq!(b.len(), 57);
        assert_eq!((&b[..4], &b[8..21]), (&100f32.to_le_bytes()[..], &[25, 5, 5, 6, 6, 27, 27, 15, 15, 8, 4, 7, 6][..]));
        assert_eq!(b[21..25], 5000f32.to_le_bytes());
        assert_eq!(b[41..45], 2f32.to_le_bytes());
    }

    #[test]
    fn wav_files() {
        let fmt = [1u16, 1, 8000, 0, 8000, 0, 1, 8].map(u16::to_le_bytes).concat();
        let chunk = |id: &[u8; 4], d: &[u8]| [&id[..], &(d.len() as u32).to_le_bytes(), d, &vec![0; d.len() % 2]].concat();
        let body = [&b"WAVE"[..], &chunk(b"LIST", b"odd"), &chunk(b"fmt ", &fmt), &chunk(b"data", &[1, 2, 3])].concat();
        let wav = [&b"RIFF"[..], &(body.len() as u32).to_le_bytes(), &body].concat();
        let (f, d) = samples(&wav).unwrap();
        assert_eq!((f.len(), &f[..16], &d[..]), (18, &fmt[..], &[1, 2, 3][..]));
        assert!(samples(&wav[..30]).is_none() && samples(b"no sound").is_none());
    }

    /// Windows takes the parameters and plays silence. Without a sound card there is nothing to try it on.
    #[cfg(windows)]
    #[test]
    fn xaudio() {
        let room = Room::of(&data(1000, 5000, [-10, -10, -10, 0], [100; 5])).unwrap().bytes();
        let fmt = [1u16, 1, 8000, 0, 8000, 0, 1, 8, 0].map(u16::to_le_bytes).concat();
        match player::play(&room, &fmt, vec![128; 800], 0.5) {
            Ok(()) => {
                player::set(&room);
                player::stop();
            }
            Err(e) => assert!(e.contains("CreateMasteringVoice") || e.contains("xaudio2_9") || e.contains("Create:"), "{e}"),
        }
    }
}
