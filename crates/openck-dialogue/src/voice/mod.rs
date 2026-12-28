//! Skyrim SE response voice: FUZ (lip + xWMA), the RIFF header, the paths
//! `sound\voice\<plugin>\<voice type>\<name>.fuz`, the voice types of each INFO, and a report on which
//! files are missing and which are extra.
//!
//! The format and rules are in docs/formats/audio-lip.md.

mod fuz;
pub mod path;
mod report;
mod speakers;
pub mod tools;
#[cfg(test)]
mod tests;

pub use fuz::{Audio, FUZE, Fuz, RiffKind};
pub use path::{EXTENSIONS, VOICE_DIR, VoicePath, file_stem, stem_prefix, voice_path};
pub use report::{Line, Missing, Report};
pub use tools::{Job, LipOptions, ToolError, VoiceTools, jobs_from_wavs, lip_language, responses, run_jobs};
pub use speakers::{Candidate, InfoVoices, Speakers, VOICE_ALLOW_DEFAULT, VoiceType};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("не FUZ: нет сигнатуры FUZE")]
    NotFuz,
    #[error("не RIFF WAVE/XWMA")]
    NotRiff,
    #[error("данные кончились: {0}")]
    Eof(&'static str),
}
