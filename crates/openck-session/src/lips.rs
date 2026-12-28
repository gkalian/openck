//! Facial Animation of the Gameplay menu: `.lip` files for the sounds of dialogue in the folder Data
//! (docs/formats/audio-lip.md). Bethesda's LipGenerator does the work.

use std::path::PathBuf;

use openck_dialogue::voice::tools::{LipOptions, VoiceTools, jobs_from_wavs, lip_language};
use openck_esp::FormId;

use crate::{Error, Result, Session};

/// A sound to make lips for.
#[derive(Clone, Debug, PartialEq)]
pub struct LipJob {
    pub wav: PathBuf,
    pub text: String,
}

/// Everything the work needs: it goes on in another thread, away from the session.
#[derive(Clone, Debug)]
pub struct Lips {
    tools: VoiceTools,
    options: LipOptions,
    pub jobs: Vec<LipJob>,
    /// Sounds no response of the loaded plugins is found for.
    pub strange: Vec<PathBuf>,
}

impl Lips {
    /// Make the file beside the sound.
    pub fn make(&self, job: &LipJob) -> std::result::Result<(), String> {
        self.tools.lip(&job.wav, &job.text, &self.options, &job.wav.with_extension("lip")).map_err(|e| e.to_string())
    }
}

impl Session {
    /// The loose `.wav` files of dialogue; `again`: also those that have a `.lip`.
    pub fn lip_jobs(&self, again: bool) -> Result<Lips> {
        let bad = |e: &dyn std::fmt::Display| Error::Other(e.to_string());
        let tools = VoiceTools::for_game(&self.game).map_err(|e| bad(&e))?;
        let (jobs, strange) = jobs_from_wavs(&self.game.join("Data"), &|plugin, info, response| self.response(plugin, info, response)).map_err(|e| bad(&e))?;
        let options = LipOptions { language: lip_language(&self.language).into(), ..Default::default() };
        let jobs = jobs.into_iter().map(|j| LipJob { wav: j.wav, text: j.text }).filter(|j| again || !j.wav.with_extension("lip").is_file()).collect();
        Ok(Lips { tools, options, jobs, strange })
    }

    /// The text of a response by what the name of its file says: the plugin, the low part of the FormID and the number.
    fn response(&self, plugin: &str, info: u32, number: u8) -> Option<String> {
        let p = self.set.plugins.iter().position(|l| l.entry.name.eq_ignore_ascii_case(plugin))?;
        let own = self.set.plugins[p].plugin.masters().len() as u32;
        self.response_text(self.set.to_global(p, FormId(own << 24 | info & 0xFF_FFFF)), number)
    }
}
