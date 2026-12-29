//! Building voice with Bethesda tools: WAV → LIP (LipGenerator) + XWM (xWMAEncode) → FUZ.
//!
//! The tools' behavior was taken from runs on 2026-11-29 (docs/formats/audio-lip.md#сборка-fuz):
//! - LipGenerator writes `tmp16khz.wav` into the **current folder**: each run uses its own temporary
//!   folder, otherwise parallel jobs interfere with each other;
//! - LipGenerator's exit code is 0 even on error ("Unable to find wav file"), so success is checked by the
//!   output file;
//! - LipGenerator may produce different `.lip` files for the same input ⚠;
//! - FUZ from LIPFuzer matches our [`Fuz::encode`] byte for byte.

use openck_lang::tr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::voice::Fuz;

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("{}", tr!("the tool {} is missing", "нет утилиты {}", _0.display()))]
    Missing(PathBuf),
    #[error("{}", tr!("input/output: {_0}", "ввод-вывод: {_0}"))]
    Io(#[from] std::io::Error),
    #[error("{}", tr!("{tool} did not create {}: {output}", "{tool} не создал {}: {output}", out.display()))]
    Failed {
        tool: &'static str,
        out: PathBuf,
        output: String,
    },
}

/// Tools from the game installation.
#[derive(Clone, Debug)]
pub struct VoiceTools {
    pub lipgen: PathBuf,
    pub xwma: PathBuf,
}

/// LipGenerator parameters.
#[derive(Clone, Debug)]
pub struct LipOptions {
    /// LipGenerator language: USEnglish, French, German, Spanish, Italian, Korean, Japanese.
    pub language: String,
    pub gesture_exaggeration: Option<f32>,
    pub anim_delay: Option<f32>,
    pub anim_speed: Option<f32>,
}

impl Default for LipOptions {
    fn default() -> Self {
        LipOptions {
            language: "USEnglish".into(),
            gesture_exaggeration: None,
            anim_delay: None,
            anim_speed: None,
        }
    }
}

/// The LipGenerator language for the game language (`sLanguage`). It has no Russian, Polish or Chinese, so
/// USEnglish ⚠ (which text to feed for Russian voice was not investigated).
pub fn lip_language(game: &str) -> &'static str {
    match game.to_lowercase().as_str() {
        "french" => "French",
        "german" => "German",
        "spanish" => "Spanish",
        "italian" => "Italian",
        "japanese" => "Japanese",
        _ => "USEnglish",
    }
}

fn run(cmd: &mut Command) -> Result<String, ToolError> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let o = cmd.output()?;
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    Ok(s)
}

static TMP: AtomicUsize = AtomicUsize::new(0);

impl VoiceTools {
    /// `<game>\Tools\LipGen\LipGenerator\LipGenerator.exe` (`FonixData.cdf` is required next to it) and
    /// `<game>\Tools\Audio\xwmaencode.exe`.
    pub fn for_game(root: &Path) -> Result<VoiceTools, ToolError> {
        let t = VoiceTools::places(root);
        for p in [&t.lipgen, &t.lipgen.with_file_name("FonixData.cdf"), &t.xwma] {
            if !p.is_file() {
                return Err(ToolError::Missing(p.clone()));
            }
        }
        Ok(t)
    }

    /// Where the tools are, there or not.
    pub fn places(root: &Path) -> VoiceTools {
        let tools = root.join("Tools");
        VoiceTools {
            lipgen: tools.join("LipGen").join("LipGenerator").join("LipGenerator.exe"),
            xwma: tools.join("Audio").join("xwmaencode.exe"),
        }
    }

    /// LipGenerator with its data is there.
    pub fn has_lips(&self) -> bool {
        self.lipgen.is_file() && self.lipgen.with_file_name("FonixData.cdf").is_file()
    }

    /// WAV → LIP from the response text.
    pub fn lip(&self, wav: &Path, text: &str, opts: &LipOptions, out: &Path) -> Result<(), ToolError> {
        let dir = std::env::temp_dir().join(format!(
            "openck-lip-{}-{}",
            std::process::id(),
            TMP.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir)?;
        let _ = std::fs::remove_file(out);
        let mut c = Command::new(&self.lipgen);
        c.current_dir(&dir)
            .arg(std::path::absolute(wav)?)
            .arg(text)
            .arg(format!("-Language:{}", opts.language))
            .arg(format!("-OutputFileName:{}", std::path::absolute(out)?.display()));
        if let Some(g) = opts.gesture_exaggeration {
            c.arg(format!("-GestureExaggeration:{g}"));
        }
        if let Some(d) = opts.anim_delay {
            c.arg(format!("-LipAnimDelay:{d}"));
        }
        if let Some(s) = opts.anim_speed {
            c.arg(format!("-LipAnimSpeed:{s}"));
        }
        let output = run(&mut c);
        let _ = std::fs::remove_dir_all(&dir);
        let output = output?;
        if !out.is_file() {
            return Err(ToolError::Failed {
                tool: "LipGenerator",
                out: out.into(),
                output,
            });
        }
        Ok(())
    }

    /// WAV (PCM) → XWM. `bitrate` is 20000…192000, the tool's default is 48000.
    pub fn xwm(&self, wav: &Path, out: &Path, bitrate: Option<u32>) -> Result<(), ToolError> {
        let _ = std::fs::remove_file(out);
        let mut c = Command::new(&self.xwma);
        if let Some(b) = bitrate {
            c.arg("-b").arg(b.to_string());
        }
        let output = run(c.arg(wav).arg(out))?;
        if !out.is_file() {
            return Err(ToolError::Failed {
                tool: "xWMAEncode",
                out: out.into(),
                output,
            });
        }
        Ok(())
    }

    /// WAV + text → FUZ (LIP and XWM in temporary files next to `out`, deleted afterwards).
    pub fn fuz(&self, wav: &Path, text: &str, opts: &LipOptions, bitrate: Option<u32>, out: &Path) -> Result<Fuz, ToolError> {
        self.fuz_with(wav, Lip::Text(text, opts), bitrate, out)
    }

    /// The same with lips from anywhere.
    pub fn fuz_with(&self, wav: &Path, lips: Lip, bitrate: Option<u32>, out: &Path) -> Result<Fuz, ToolError> {
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d)?;
        }
        let lip = out.with_extension("lip.tmp");
        let xwm = out.with_extension("xwm.tmp");
        let r = (|| {
            let mouth = match lips {
                Lip::Text(text, opts) => {
                    self.lip(wav, text, opts, &lip)?;
                    std::fs::read(&lip)?
                }
                Lip::File(ready) => std::fs::read(ready)?,
                Lip::None => Vec::new(),
            };
            self.xwm(wav, &xwm, bitrate)?;
            let f = Fuz::new(mouth, std::fs::read(&xwm)?);
            let tmp = out.with_extension("fuz.tmp");
            std::fs::write(&tmp, f.encode())?;
            std::fs::rename(&tmp, out)?;
            Ok(f)
        })();
        let _ = std::fs::remove_file(&lip);
        let _ = std::fs::remove_file(&xwm);
        r
    }
}

/// Where the lips of a FUZ come from.
#[derive(Clone, Copy, Debug)]
pub enum Lip<'a> {
    /// LipGenerator makes them by the text of the response.
    Text(&'a str, &'a LipOptions),
    /// A `.lip` made before.
    File(&'a Path),
    /// A FUZ may have none: 1346 files of the game are such.
    None,
}

/// A build job for one response.
#[derive(Clone, Debug)]
pub struct Job {
    pub wav: PathBuf,
    pub text: String,
    pub fuz: PathBuf,
}

/// Build FUZ for all jobs in `threads` threads. The results are in job order.
pub fn run_jobs(
    tools: &VoiceTools,
    jobs: &[Job],
    opts: &LipOptions,
    bitrate: Option<u32>,
    threads: usize,
) -> Vec<Result<(), ToolError>> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Result<(), ToolError>>>> = Mutex::new((0..jobs.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(j) = jobs.get(i) else { break };
                    let r = tools.fuz(&j.wav, &j.text, opts, bitrate, &j.fuz).map(|_| ());
                    out.lock().unwrap()[i] = Some(r);
                }
            });
        }
    });
    out.into_inner().unwrap().into_iter().map(|r| r.unwrap()).collect()
}

/// Response number and text (NAM1) of each INFO response. TRDT: the response number is byte 12. The text is bytes as
/// in the plugin: in a localized one it is a u32 string ID, which the caller translates.
pub fn responses(info: &openck_esp::Record) -> openck_esp::Result<Vec<(u8, Vec<u8>)>> {
    let mut out = Vec::new();
    let mut num = None;
    for f in info.fields()? {
        match &f.sig.0 {
            b"TRDT" => num = f.data.get(12).copied(),
            b"NAM1" => {
                if let Some(n) = num.take() {
                    out.push((n, f.data.strip_suffix(b"\0").unwrap_or(&f.data).to_vec()));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Jobs for WAVs in the mod folder: `<data>\Sound\Voice\<plugin>\<voice type>\<name>.wav` → FUZ next to it.
/// The response text comes from `text(plugin, info, response)`; WAVs without text are returned separately.
pub fn jobs_from_wavs(
    data: &Path,
    text: &dyn Fn(&str, u32, u8) -> Option<String>,
) -> std::io::Result<(Vec<Job>, Vec<PathBuf>)> {
    let root = data.join("Sound").join("Voice");
    let (mut jobs, mut skipped) = (Vec::new(), Vec::new());
    let mut stack = vec![root.clone()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd {
            let p = e?.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")) {
                continue;
            }
            let rel = p.strip_prefix(data).unwrap_or(&p).to_string_lossy().replace('/', "\\");
            let parsed = crate::voice::path::parse(&rel);
            let t = parsed
                .as_ref()
                .and_then(|v| Some((v, v.info?, v.response?)))
                .and_then(|(v, i, r)| text(&v.plugin, i, r));
            match t {
                Some(t) => jobs.push(Job {
                    fuz: p.with_extension("fuz"),
                    wav: p,
                    text: t,
                }),
                None => skipped.push(p),
            }
        }
    }
    jobs.sort_by(|a, b| a.wav.cmp(&b.wav));
    skipped.sort();
    Ok((jobs, skipped))
}
