//! Crash reports, as in MFRCS: a panic and a Windows exception go to `OpenCK_crash.log` next to the exe,
//! [`crumb`] keeps the last important step in `OpenCK_last_step.log`.

use std::io::Write;

use crate::i18n::is_ru;
use crate::settings::exe_dir;

const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn log(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(exe_dir().join("OpenCK_crash.log"))
    {
        let _ = writeln!(f, "[v{VERSION}] {msg}");
    }
}

/// The step being done now (overwritten): if the program dies without a panic, it shows where.
pub fn crumb(step: &str) {
    let _ = std::fs::write(exe_dir().join("OpenCK_last_step.log"), format!("v{VERSION}: {step}\n"));
}

pub fn install(quiet: bool) {
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        log(&format!("{}: {info}\n{bt}", if is_ru() { "Паника" } else { "Panic" }));
        if quiet || std::thread::current().name() == Some(crate::render::load::THREAD) {
            return;
        }
        let text = if is_ru() {
            format!("Сбой программы. Подробности записаны в OpenCK_crash.log рядом с openck-editor.exe.\n\n{info}")
        } else {
            format!("The program crashed. Details are written to OpenCK_crash.log next to openck-editor.exe.\n\n{info}")
        };
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("OpenCK")
            .set_description(text)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }));
    #[cfg(windows)]
    // SAFETY: the filter only reads the exception record Windows passes and returns "continue search".
    unsafe {
        SetUnhandledExceptionFilter(seh_filter);
    }
}

#[cfg(windows)]
unsafe extern "system" {
    fn SetUnhandledExceptionFilter(f: unsafe extern "system" fn(*const u8) -> i32) -> usize;
}

/// `EXCEPTION_POINTERS { ExceptionRecord*, ContextRecord* }`; `EXCEPTION_RECORD { u32 code, u32 flags, ptr, ptr address }`.
#[cfg(windows)]
unsafe extern "system" fn seh_filter(info: *const u8) -> i32 {
    // SAFETY: Windows passes a valid EXCEPTION_POINTERS to the filter.
    let (code, addr) = unsafe {
        let rec = *(info as *const *const u8);
        (*(rec as *const u32), *(rec.add(16) as *const usize))
    };
    let stack = if code == 0xC000_00FD { " (stack overflow)" } else { "" };
    log(&format!("Windows exception {code:#010x} at {addr:#x}{stack}"));
    0
}
