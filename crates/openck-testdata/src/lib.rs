//! Access to real Skyrim SE files for tests.
//!
//! The game root is given by the `OPENCK_SKYRIM_DIR` environment variable (the folder with `SkyrimSE.exe`).
//! If the variable is not set, tests on real data must be skipped: [`data_dir`] returns `None`
//! and prints the reason. Game data is not put into the repository (docs/decisions/0010).

use std::path::PathBuf;

mod nif;
pub use nif::{bench, bird, blade, bolt, comets, door, lever, smoke, stones};

/// Name of the environment variable with the game root.
pub const ENV: &str = "OPENCK_SKYRIM_DIR";

/// Masters and plugins from the reference set (docs/environment.md).
pub const PLUGINS: &[&str] = &[
    "Skyrim.esm",
    "Update.esm",
    "Dawnguard.esm",
    "HearthFires.esm",
    "Dragonborn.esm",
    "ccQDRSSE001-SurvivalMode.esl",
    "_ResourcePack.esl",
    "Dwarfsphere.esp",
    "legacyorsinium.esm",
];

/// The game's `Data` folder, or `None` (with a message on stderr) if there is no data.
pub fn data_dir() -> Option<PathBuf> {
    let Some(root) = std::env::var_os(ENV) else {
        eprintln!("SKIP: переменная {ENV} не задана — тест на реальных данных пропущен");
        return None;
    };
    let data = PathBuf::from(root).join("Data");
    if !data.is_dir() {
        eprintln!("SKIP: {} не найдена", data.display());
        return None;
    }
    Some(data)
}

/// Path to a file inside `Data`, if it exists.
pub fn data_file(name: &str) -> Option<PathBuf> {
    let p = data_dir()?.join(name);
    if p.is_file() {
        Some(p)
    } else {
        eprintln!("SKIP: нет файла {}", p.display());
        None
    }
}

/// Whether every plugin of [`PLUGINS`] is in `Data`. Counts taken on the whole set are compared only then; what holds
/// for any set is checked always.
pub fn whole_set() -> bool {
    let Some(d) = data_dir() else { return false };
    let lost: Vec<&str> = PLUGINS.iter().copied().filter(|n| !d.join(n).is_file()).collect();
    if !lost.is_empty() {
        eprintln!("SKIP: числа всего набора не сверяются, нет {}", lost.join(", "));
    }
    lost.is_empty()
}

/// All files from `names` that exist in `Data` (missing ones are silently skipped).
pub fn existing(names: &[&str]) -> Vec<PathBuf> {
    let Some(d) = data_dir() else { return vec![] };
    names
        .iter()
        .map(|n| d.join(n))
        .filter(|p| p.is_file())
        .collect()
}

/// Name of the environment variable with the folder of CK samples (files saved by the CK, one subfolder per
/// experiment, e.g. `2026-12-04-edits`). Not in the repository.
pub const CK_SAMPLES_ENV: &str = "OPENCK_CK_SAMPLES";

/// The subfolder `sub` of the CK samples folder, or `None` (with a message on stderr) if it is not there.
pub fn ck_sample(sub: &str) -> Option<PathBuf> {
    let Some(root) = std::env::var_os(CK_SAMPLES_ENV) else {
        eprintln!("SKIP: переменная {CK_SAMPLES_ENV} не задана — тест против образца CK пропущен");
        return None;
    };
    let p = PathBuf::from(root).join(sub);
    if !p.exists() {
        eprintln!("SKIP: нет образца {}", p.display());
        return None;
    }
    Some(p)
}
