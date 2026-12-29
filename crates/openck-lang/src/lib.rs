//! The language of messages. Every message is written in both languages where it is made: [`tr!`] is `format!` with
//! two templates, [`pick`] chooses one of two strings. The program sets the language at start; without it: English.

use std::sync::atomic::{AtomicBool, Ordering};

static RU: AtomicBool = AtomicBool::new(false);

pub fn set_ru(on: bool) {
    RU.store(on, Ordering::Relaxed);
}

pub fn is_ru() -> bool {
    RU.load(Ordering::Relaxed)
}

/// The string in the language of the program.
pub fn pick(en: &'static str, ru: &'static str) -> &'static str {
    if is_ru() { ru } else { en }
}

/// `format!` in the language of the program: `tr!("no file {}", "нет файла {}", path)`. The arguments are the same for
/// both templates.
#[macro_export]
macro_rules! tr {
    ($en:literal, $ru:literal $(,)?) => {
        if $crate::is_ru() { ::std::format!($ru) } else { ::std::format!($en) }
    };
    ($en:literal, $ru:literal, $($arg:tt)+) => {
        if $crate::is_ru() { ::std::format!($ru, $($arg)+) } else { ::std::format!($en, $($arg)+) }
    };
}

/// For a command line: takes `--lang en|ru` out of the arguments and sets the language; without it: that of Windows.
pub fn from_args(args: impl Iterator<Item = String>) -> Result<Vec<String>, String> {
    set_ru(system_is_russian());
    let mut rest = Vec::new();
    let mut args = args;
    while let Some(a) = args.next() {
        if a != "--lang" {
            rest.push(a);
            continue;
        }
        match args.next().as_deref() {
            Some("en") => set_ru(false),
            Some("ru") => set_ru(true),
            _ => return Err(pick("--lang: en or ru is needed", "--lang: нужно en или ru").to_string()),
        }
    }
    Ok(rest)
}

/// The display language of Windows is Russian.
#[cfg(windows)]
pub fn system_is_russian() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: the function takes nothing and only returns a number.
    is_russian(unsafe { GetUserDefaultUILanguage() })
}

#[cfg(not(windows))]
pub fn system_is_russian() -> bool {
    false
}

/// The low ten bits of a LANGID are the language, the rest is the country.
#[cfg(any(windows, test))]
fn is_russian(langid: u16) -> bool {
    langid & 0x3FF == 0x19
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_of_windows() {
        // Russian (Russia), Russian (Moldova); English (US), German, Ukrainian.
        assert!([0x0419, 0x0819].into_iter().all(is_russian));
        assert!(![0x0409, 0x0407, 0x0422].into_iter().any(is_russian));
    }

    /// One test: the language is common to the whole process.
    #[test]
    fn both_languages() {
        let args = |s: &str| from_args(s.split_whitespace().map(String::from));
        let n = 3;
        assert_eq!(args("check --lang ru A.esp").unwrap(), ["check", "A.esp"]);
        assert_eq!((pick("yes", "да"), tr!("{n} of {}", "{n} из {}", 5)), ("да", "3 из 5".to_string()));
        assert_eq!(args("--lang en check").unwrap(), ["check"]);
        assert_eq!((pick("yes", "да"), tr!("{n} files", "файлов {n}")), ("yes", "3 files".to_string()));
        assert_eq!(args("check").unwrap(), ["check"]);
        assert_eq!(is_ru(), system_is_russian());
        assert!(args("check --lang").is_err() && args("--lang de").is_err());
    }
}
