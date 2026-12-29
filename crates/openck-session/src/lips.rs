//! Facial Animation of the Gameplay menu: `.lip` files for the sounds of dialogue in the folder Data, or whole `.fuz`
//! files; and a take of a voice recorded in the Dialogue window (docs/formats/audio-lip.md). Bethesda's LipGenerator and
//! xWMAEncode do the work.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use openck_dialogue::voice::tools::{Lip, LipOptions, VoiceTools, jobs_from_wavs, lip_language};
use openck_dialogue::voice::{Pcm, VOICE_RATE};
use openck_esp::{Backups, FormId, save_atomic};
use openck_lang::pick;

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
    /// Make a FUZ with the sound and the lips in place of a `.lip`.
    pack: bool,
    again: bool,
    pub jobs: Vec<LipJob>,
    /// Sounds no response of the loaded plugins is found for.
    pub strange: Vec<PathBuf>,
}

impl Lips {
    /// Make the file beside the sound.
    pub fn make(&self, job: &LipJob) -> std::result::Result<(), String> {
        let lip = job.wav.with_extension("lip");
        if !self.pack {
            return self.tools.lip(&job.wav, &job.text, &self.options, &lip).map_err(|e| e.to_string());
        }
        // Lips made before, by hand maybe, are taken as they are.
        let lips = if lip.is_file() && !self.again { Lip::File(&lip) } else { Lip::Text(&job.text, &self.options) };
        self.tools.fuz_with(&job.wav, lips, None, &job.wav.with_extension("fuz")).map(|_| ()).map_err(|e| e.to_string())
    }
}

/// Puts a take of a voice into the game: away from the session, in another thread.
#[derive(Clone, Debug)]
pub struct VoiceMaker {
    tools: VoiceTools,
    options: LipOptions,
    game: PathBuf,
}

/// The file of a take.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceMade {
    /// From the game folder.
    pub file: String,
    /// Why the lips will not move, if so.
    pub no_lips: Option<String>,
}

impl VoiceMaker {
    /// LipGenerator is there.
    pub fn has_lips(&self) -> bool {
        self.tools.has_lips()
    }

    /// Write the FUZ of a response: `file` is its path from the game folder with any extension
    /// ([`crate::VoiceLine::file`]). The loose file that was there goes to the backups. Without lips, if they cannot be made.
    pub fn make(&self, take: &Pcm, text: &str, file: &str, lips: bool) -> Result<VoiceMade> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let bad = |e: &dyn std::fmt::Display| Error::Other(e.to_string());
        if take.samples.is_empty() {
            return Err(Error::Other(pick("there is no sound", "звука нет").into()));
        }
        let file = Path::new(file).with_extension("fuz");
        let to = self.game.join(&file);
        let dir = std::env::temp_dir().join(format!("openck-voice-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir)?;
        let made: Result<(Vec<u8>, Option<String>)> = (|| {
            let (wav, fuz) = (dir.join("take.wav"), dir.join("take.fuz"));
            std::fs::write(&wav, take.at_rate(VOICE_RATE).to_wav())?;
            let mut no_lips = None;
            if !lips {
                no_lips = Some(pick("they were not asked for", "они не нужны").to_string());
            } else if text.trim().is_empty() {
                no_lips = Some(pick("the response has no text", "у ответа нет текста").to_string());
            } else if let Err(e) = self.tools.fuz(&wav, text, &self.options, None, &fuz) {
                no_lips = Some(e.to_string());
            }
            if no_lips.is_some() {
                self.tools.fuz_with(&wav, Lip::None, None, &fuz).map_err(|e| bad(&e))?;
            }
            Ok((std::fs::read(&fuz)?, no_lips))
        })();
        let _ = std::fs::remove_dir_all(&dir);
        let (bytes, no_lips) = made?;
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        let backups = Backups { dir: self.game.join("OpenCK_backup").join("Voice"), keep: 20 };
        save_atomic(&to, &bytes, Some(&backups)).map_err(|e| Error::Other(format!("{}: {e}", to.display())))?;
        Ok(VoiceMade { file: file.to_string_lossy().into_owned(), no_lips })
    }
}

impl Session {
    /// The loose `.wav` files of dialogue; `again`: also those that have a `.lip`, or a `.fuz` if that is made.
    pub fn lip_jobs(&self, again: bool, pack: bool) -> Result<Lips> {
        let bad = |e: &dyn std::fmt::Display| Error::Other(e.to_string());
        let tools = VoiceTools::for_game(&self.game).map_err(|e| bad(&e))?;
        let (jobs, strange) = jobs_from_wavs(&self.game.join("Data"), &|plugin, info, response| self.response(plugin, info, response)).map_err(|e| bad(&e))?;
        let ext = if pack { "fuz" } else { "lip" };
        let jobs = jobs.into_iter().map(|j| LipJob { wav: j.wav, text: j.text }).filter(|j| again || !j.wav.with_extension(ext).is_file()).collect();
        Ok(Lips { tools, options: self.lip_options(), pack, again, jobs, strange })
    }

    pub fn voice_maker(&self) -> VoiceMaker {
        VoiceMaker { tools: VoiceTools::places(&self.game), options: self.lip_options(), game: self.game.clone() }
    }

    fn lip_options(&self) -> LipOptions {
        LipOptions { language: lip_language(&self.language).into(), ..Default::default() }
    }

    /// The text of a response by what the name of its file says: the plugin, the low part of the FormID and the number.
    fn response(&self, plugin: &str, info: u32, number: u8) -> Option<String> {
        let p = self.set.plugins.iter().position(|l| l.entry.name.eq_ignore_ascii_case(plugin))?;
        let own = self.set.plugins[p].plugin.masters().len() as u32;
        self.response_text(self.set.to_global(p, FormId(own << 24 | info & 0xFF_FFFF)), number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openck_dialogue::voice::{Audio, Fuz};

    fn maker(tools: &Path, game: &Path) -> VoiceMaker {
        VoiceMaker { tools: VoiceTools::places(tools), options: LipOptions::default(), game: game.into() }
    }

    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("openck-take-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn without_the_tools_nothing_is_written() {
        let game = folder("none");
        let m = maker(&game, &game);
        let take = Pcm { rate: 8000, samples: vec![100; 800] };
        assert!(!m.has_lips());
        assert!(m.make(&take, "Hi", "Data\\Sound\\Voice\\a.wav", true).is_err());
        assert!(m.make(&Pcm::default(), "Hi", "Data\\Sound\\Voice\\a.wav", true).is_err());
        assert!(!game.join("Data").exists() && !game.join("OpenCK_backup").exists());
        std::fs::remove_dir_all(&game).unwrap();
    }

    /// The tools of the installed CK make a FUZ of a take; the second one leaves a copy of the first.
    #[test]
    fn a_take_becomes_a_fuz() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = folder("fuz");
        let m = maker(data.parent().unwrap(), &game);
        if !m.has_lips() || !m.tools.xwma.is_file() {
            return;
        }
        // A second of a tone at the rate of a cheap microphone.
        let take = Pcm { rate: 16_000, samples: (0..16_000).map(|i| ((i as f32 * 0.08).sin() * 9000.0) as i16).collect() };
        let file = "Data\\sound\\voice\\a.esp\\man\\q_t_00000800_1.wav";
        let made = m.make(&take, "Hello there", file, true).unwrap();
        assert_eq!((&made.file[..], &made.no_lips), ("Data\\sound\\voice\\a.esp\\man\\q_t_00000800_1.fuz", &None));
        let read = || Fuz::decode(&std::fs::read(game.join(&made.file)).unwrap()).unwrap();
        let (f, a) = (read(), Audio::parse(&read().audio).unwrap());
        assert!(!f.lip.is_empty());
        assert_eq!((a.format, a.channels, a.sample_rate), (0x161, 1, VOICE_RATE));
        assert!((a.seconds() - 1.0).abs() < 0.1, "{}", a.seconds());
        assert!(m.make(&take, "Hello there", file, false).unwrap().no_lips.is_some());
        assert!(read().lip.is_empty());
        assert_eq!(std::fs::read_dir(game.join("OpenCK_backup").join("Voice")).unwrap().count(), 1);
        std::fs::remove_dir_all(&game).unwrap();
    }
}
