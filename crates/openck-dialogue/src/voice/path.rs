//! Voice file paths: `sound\voice\<plugin>\<voice type>\<quest>_<topic>_<FormID>_<response>.fuz`.

/// The voice folder in Data (lowercase, like [`openck_data::DataFs`] paths).
pub const VOICE_DIR: &str = "sound\\voice\\";

/// Extensions under which the game can find a response. ⚠ That the engine takes `.xwm`/`.wav` with a `.lip`
/// next to it when there is no `.fuz` comes from modding practice (Dwarfsphere has loose `.xwm`).
pub const EXTENSIONS: [&str; 3] = ["fuz", "xwm", "wav"];

/// How many characters of quest and topic together go into the name.
const NAME_LIMIT: usize = 25;
/// The length the quest is cut to when it does not fit together with the topic.
const QUEST_LIMIT: usize = 10;

/// The start of the file name: `<quest>_<topic>` in lowercase.
///
/// Derived from 87 thousand files of the test set: when quest and topic together are longer than 25 characters, the
/// quest
/// is cut to 10, and the topic to whatever remains of 25. A topic without an editor ID is an empty string
/// (`dialoguegeneric__00109c70_1`).
pub fn stem_prefix(quest: &str, topic: &str) -> String {
    cut(&quest.to_ascii_lowercase(), &topic.to_ascii_lowercase())
}

fn cut(q: &str, t: &str) -> String {
    if q.len() + t.len() <= NAME_LIMIT {
        return format!("{q}_{t}");
    }
    let q = &q[..q.len().min(QUEST_LIMIT)];
    let t = &t[..t.len().min(NAME_LIMIT - q.len())];
    format!("{q}_{t}")
}

/// The file name without extension. `info` is the INFO FormID without the plugin index (the low 24 bits
/// of the local FormID): the index depends on load order, the name does not.
pub fn file_stem(quest: &str, topic: &str, info: u32, response: u8) -> String {
    format!(
        "{}_{:08x}_{response}",
        stem_prefix(quest, topic),
        info & 0x00FF_FFFF
    )
}

/// The same as the CK writes it in its tables: with the letters of the editor IDs.
pub fn shown_stem(quest: &str, topic: &str, info: u32, response: u8) -> String {
    format!("{}_{:08X}_{response}", cut(quest, topic), info & 0x00FF_FFFF)
}

/// The full path in Data, lowercase.
pub fn voice_path(plugin: &str, voice_type: &str, stem: &str, ext: &str) -> String {
    format!("{VOICE_DIR}{plugin}\\{voice_type}\\{stem}.{ext}").to_ascii_lowercase()
}

/// A parsed voice file path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoicePath {
    pub plugin: String,
    pub voice_type: String,
    /// The name without extension.
    pub stem: String,
    pub ext: String,
    /// `<quest>_<topic>`; `None` means the name does not follow the pattern.
    pub prefix: Option<String>,
    pub info: Option<u32>,
    pub response: Option<u8>,
}

/// Parse a path from Data (`sound\voice\…`, any case). `None` means the path is not a voice response
/// (not four levels under `sound\voice\`).
pub fn parse(path: &str) -> Option<VoicePath> {
    let p = path.to_ascii_lowercase().replace('/', "\\");
    let rest = p.strip_prefix(VOICE_DIR)?;
    let mut it = rest.split('\\');
    let (plugin, voice_type, file) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() || plugin.is_empty() || voice_type.is_empty() {
        return None;
    }
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    let mut parts = stem.rsplitn(3, '_');
    let (r, id, prefix) = (parts.next(), parts.next(), parts.next());
    let parsed = match (prefix, id, r) {
        (Some(prefix), Some(id), Some(r)) if id.len() == 8 => {
            match (u32::from_str_radix(id, 16), r.parse::<u8>()) {
                // The response number has no leading zeros: "01" is not a number.
                (Ok(id), Ok(n)) if n.to_string() == r => Some((prefix, id, n)),
                _ => None,
            }
        }
        _ => None,
    };
    Some(VoicePath {
        plugin: plugin.into(),
        voice_type: voice_type.into(),
        stem: stem.into(),
        ext: ext.into(),
        prefix: parsed.map(|x| x.0.to_string()),
        info: parsed.map(|x| x.1),
        response: parsed.map(|x| x.2),
    })
}
