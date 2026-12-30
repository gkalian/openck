//! Skyrim SE response voice: FUZ (lip + xWMA), the RIFF header, the paths
//! `sound\voice\<plugin>\<voice type>\<name>.fuz`, the voice types of each INFO, and a report on which
//! files are missing and which are extra.
//!
//! The format and rules are in docs/formats/audio-lip.md.

mod fuz;
pub mod path;
pub mod pcm;
mod report;
mod speakers;
pub mod tools;
#[cfg(test)]
mod tests;

use openck_lang::tr;

pub use fuz::{Audio, FUZE, Fuz, RiffKind};
pub use path::{EXTENSIONS, VOICE_DIR, VoicePath, file_stem, shown_stem, stem_prefix, voice_path};
pub use pcm::{Pcm, VOICE_RATE};
pub use report::{Line, Missing, Report};
pub use tools::{Job, Lip, LipOptions, ToolError, VoiceTools, jobs_from_wavs, lip_language, responses, run_jobs};
pub use speakers::{Candidate, InfoVoices, Speakers, VOICE_ALLOW_DEFAULT, VoiceType};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("not a FUZ: no FUZE signature", "не FUZ: нет сигнатуры FUZE"))]
    NotFuz,
    #[error("{}", tr!("not a RIFF WAVE/XWMA", "не RIFF WAVE/XWMA"))]
    NotRiff,
    #[error("{}", tr!("the data ended: {_0}", "данные кончились: {_0}"))]
    Eof(&'static str),
    #[error("{0}")]
    Kind(&'static str),
}
