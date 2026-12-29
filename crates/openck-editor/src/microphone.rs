//! Recording from a microphone with the waveIn functions of Windows: 16 bits, one channel, as the voice of the game is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use openck_session::{Pcm, VOICE_RATE};

/// A recording that was forgotten stops by itself.
pub const LONGEST: f64 = 300.0;
/// So does one whose window is not drawn for so long: it is hidden, and nobody sees that the microphone is on.
const HIDDEN: f64 = 10.0;

/// The names of the microphones, in the order Windows has them.
pub fn devices() -> Vec<String> {
    #[cfg(windows)]
    return wave::devices();
    #[cfg(not(windows))]
    Vec::new()
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    over: AtomicBool,
    /// The window asked for the level.
    seen: AtomicBool,
    samples: Mutex<Vec<i16>>,
    error: Mutex<Option<String>>,
}

/// A recording that goes on in a thread of its own; dropped, it stops.
pub struct Recorder {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Recorder {
    /// `device`: the number of a microphone; `None`: the one chosen in Windows. An error to open it comes with
    /// [`Recorder::finish`].
    pub fn start(device: Option<usize>) -> Recorder {
        let shared = Arc::new(Shared::default());
        let own = shared.clone();
        let thread = std::thread::spawn(move || {
            #[cfg(windows)]
            let r = wave::record(device, &own);
            #[cfg(not(windows))]
            let r: Result<(), String> = Err(format!("{device:?}: Windows only"));
            *own.error.lock().unwrap_or_else(|e| e.into_inner()) = r.err();
            own.over.store(true, Ordering::Release);
        });
        Recorder { shared, thread: Some(thread) }
    }

    /// It has ended by itself: the time is over or the microphone is gone.
    pub fn over(&self) -> bool {
        self.shared.over.load(Ordering::Acquire)
    }

    /// How many seconds are recorded, and how loud the last tenth of a second was.
    pub fn level(&self) -> (f64, f32) {
        self.shared.seen.store(true, Ordering::Release);
        let s = self.shared.samples.lock().unwrap_or_else(|e| e.into_inner());
        let last = &s[s.len().saturating_sub(VOICE_RATE as usize / 10)..];
        (s.len() as f64 / f64::from(VOICE_RATE), openck_session::pcm::peak(last))
    }

    /// Stop and take what was recorded, and the error, if there was one.
    pub fn finish(mut self) -> (Pcm, Option<String>) {
        self.halt();
        let samples = std::mem::take(&mut *self.shared.samples.lock().unwrap_or_else(|e| e.into_inner()));
        let error = self.shared.error.lock().unwrap_or_else(|e| e.into_inner()).take();
        (Pcm { rate: VOICE_RATE, samples }, error)
    }

    fn halt(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.halt();
    }
}

#[cfg(windows)]
mod wave {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use super::{HIDDEN, LONGEST, Shared, VOICE_RATE};

    type Handle = *mut std::ffi::c_void;

    /// WAVEFORMATEX.
    #[repr(C, packed)]
    pub struct Format {
        tag: u16,
        channels: u16,
        rate: u32,
        bytes_per_sec: u32,
        block: u16,
        bits: u16,
        extra: u16,
    }

    /// WAVEHDR.
    #[repr(C)]
    struct Header {
        data: *mut i16,
        size: u32,
        recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut Header,
        reserved: usize,
    }

    /// WAVEINCAPSW.
    #[repr(C, packed)]
    struct Caps {
        maker: u16,
        product: u16,
        version: u32,
        name: [u16; 32],
        formats: u32,
        channels: u16,
        reserved: u16,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveInGetNumDevs() -> u32;
        fn waveInGetDevCapsW(device: usize, caps: *mut Caps, size: u32) -> u32;
        fn waveInGetErrorTextW(error: u32, text: *mut u16, len: u32) -> u32;
        fn waveInOpen(handle: *mut Handle, device: u32, format: *const Format, callback: usize, user: usize, flags: u32) -> u32;
        fn waveInPrepareHeader(handle: Handle, header: *mut Header, size: u32) -> u32;
        fn waveInUnprepareHeader(handle: Handle, header: *mut Header, size: u32) -> u32;
        fn waveInAddBuffer(handle: Handle, header: *mut Header, size: u32) -> u32;
        fn waveInStart(handle: Handle) -> u32;
        fn waveInReset(handle: Handle) -> u32;
        fn waveInClose(handle: Handle) -> u32;
    }

    const HEADER: u32 = size_of::<Header>() as u32;
    /// The microphone chosen in Windows.
    const MAPPER: u32 = u32::MAX;
    /// WHDR_DONE: Windows has filled the buffer.
    const DONE: u32 = 1;
    /// Buffers of a twentieth of a second: enough of them to outlive a hitch of the computer.
    const BUFFERS: usize = 16;
    const SAMPLES: usize = VOICE_RATE as usize / 20;

    pub const fn format() -> Format {
        Format { tag: 1, channels: 1, rate: VOICE_RATE, bytes_per_sec: VOICE_RATE * 2, block: 2, bits: 16, extra: 0 }
    }

    fn utf16(b: &[u16]) -> String {
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
    }

    fn ok(code: u32) -> Result<(), String> {
        if code == 0 {
            return Ok(());
        }
        let mut text = [0u16; 256];
        // SAFETY: the buffer has the length that is given.
        let r = unsafe { waveInGetErrorTextW(code, text.as_mut_ptr(), text.len() as u32) };
        Err(if r == 0 { utf16(&text) } else { format!("waveIn: {code}") })
    }

    pub fn devices() -> Vec<String> {
        // SAFETY: the function takes nothing.
        let n = unsafe { waveInGetNumDevs() } as usize;
        (0..n)
            .map(|i| {
                // SAFETY: numbers and an array of them: zeros are a valid value.
                let mut caps: Caps = unsafe { std::mem::zeroed() };
                // SAFETY: the size given is that of the structure.
                let r = unsafe { waveInGetDevCapsW(i, &mut caps, size_of::<Caps>() as u32) };
                let name = caps.name;
                if r == 0 { utf16(&name) } else { format!("{}", i + 1) }
            })
            .collect()
    }

    /// An open microphone with the buffers it writes to.
    struct Open {
        handle: Handle,
        /// Windows keeps the addresses of both: neither the headers nor the samples move until they are taken back.
        headers: Vec<Header>,
        _samples: Vec<Vec<i16>>,
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: the handle is open; after the reset Windows no longer writes to the buffers.
            unsafe {
                waveInReset(self.handle);
                for h in &mut self.headers {
                    waveInUnprepareHeader(self.handle, h, HEADER);
                }
                waveInClose(self.handle);
            }
        }
    }

    impl Open {
        /// Take what is in a buffer, if Windows has given it back.
        fn take(&mut self, i: usize, to: &Shared) -> bool {
            let h: *mut Header = &mut self.headers[i];
            // SAFETY: the header lives in `self`; Windows changes the flags from another thread, so they are read as such.
            unsafe {
                if (&raw const (*h).flags).read_volatile() & DONE == 0 {
                    return false;
                }
                std::sync::atomic::fence(Ordering::Acquire);
                let n = ((*h).recorded as usize / 2).min(SAMPLES);
                to.samples.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(std::slice::from_raw_parts((*h).data, n));
                (*h).recorded = 0;
            }
            true
        }
    }

    pub(super) fn record(device: Option<usize>, to: &Shared) -> Result<(), String> {
        let mut handle: Handle = std::ptr::null_mut();
        // SAFETY: the format is a local that outlives the call; no callback.
        ok(unsafe { waveInOpen(&mut handle, device.map_or(MAPPER, |d| d as u32), &format(), 0, 0, 0) })?;
        let mut samples: Vec<Vec<i16>> = (0..BUFFERS).map(|_| vec![0; SAMPLES]).collect();
        let headers = samples
            .iter_mut()
            .map(|b| Header { data: b.as_mut_ptr(), size: (SAMPLES * 2) as u32, recorded: 0, user: 0, flags: 0, loops: 0, next: std::ptr::null_mut(), reserved: 0 })
            .collect();
        let mut open = Open { handle, headers, _samples: samples };
        for h in &mut open.headers {
            // SAFETY: the header and its buffer live in `open`, whose drop takes them back before they are freed.
            unsafe {
                ok(waveInPrepareHeader(handle, h, HEADER))?;
                ok(waveInAddBuffer(handle, h, HEADER))?;
            }
        }
        // SAFETY: the handle is open.
        ok(unsafe { waveInStart(handle) })?;
        let mut next = 0;
        let mut taken = 0;
        let seconds = |buffers: usize| (buffers * SAMPLES) as f64 / f64::from(VOICE_RATE);
        let mut hidden = 0;
        while !to.stop.load(Ordering::Acquire) && seconds(taken) < LONGEST && seconds(hidden) < HIDDEN {
            if !open.take(next, to) {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            // SAFETY: the buffer was given back, and it lives in `open`.
            ok(unsafe { waveInAddBuffer(handle, &mut open.headers[next], HEADER) })?;
            next = (next + 1) % BUFFERS;
            taken += 1;
            hidden = if to.seen.swap(false, Ordering::AcqRel) { 0 } else { hidden + 1 };
        }
        // The buffers that are not full are given back with what is in them.
        // SAFETY: the handle is open.
        ok(unsafe { waveInReset(handle) })?;
        for i in (0..BUFFERS).map(|k| (next + k) % BUFFERS) {
            open.take(i, to);
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The structures as Windows has them; a question about the format opens no microphone.
        #[test]
        fn layout_of_the_structures() {
            assert_eq!((size_of::<Format>(), size_of::<Caps>()), (18, 80));
            #[cfg(target_pointer_width = "64")]
            assert_eq!(HEADER, 48);
            if devices().is_empty() {
                return;
            }
            const QUERY: u32 = 1;
            // SAFETY: with this flag nothing is opened, and the handle may be null.
            assert_eq!(ok(unsafe { waveInOpen(std::ptr::null_mut(), MAPPER, &format(), 0, 0, QUERY) }), Ok(()));
            // SAFETY: the same.
            assert!(ok(unsafe { waveInOpen(std::ptr::null_mut(), 999, &format(), 0, 0, QUERY) }).is_err());
        }
    }
}
