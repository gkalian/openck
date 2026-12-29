//! `OpenCK.ini` next to the exe (as `MFRCS.ini`): `key=value` lines, `;` and `#` start comments.

use std::path::{Path, PathBuf};

use crate::dock::Layout;

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The outside LOD generators (World → World LOD…).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LodPaths {
    /// The number of the chosen one.
    pub tool: usize,
    pub exe: [String; 4],
    pub output: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The game root (the folder with `SkyrimSE.exe`).
    pub game: PathBuf,
    /// Russian windows, else English. Until it is chosen: the language of Windows.
    pub ru: bool,
    pub dark: bool,
    /// The Object Window is open.
    pub objects: bool,
    /// The Cell View window is open.
    pub cell_view: bool,
    /// The Preview Window is open.
    pub preview: bool,
    /// The Render Window is open.
    pub render: bool,
    /// The main toolbar and the status bar are shown.
    pub toolbar: bool,
    pub statusbar: bool,
    /// A form shows its model beside the fields; the Object Window shows it at the pointer.
    pub form_models: bool,
    pub hover_models: bool,
    /// Where the Navmesh toolbar was left.
    pub nav_bar: Option<[f32; 2]>,
    /// The CK's iSnap Grid and iSnap Angle.
    pub snap: [f32; 2],
    /// The keys of the Render Window.
    pub keys: crate::render_window::keys::Keys,
    pub lod: LodPaths,
    /// The plugins checked last time in the Data dialog.
    pub plugins: Vec<String>,
    /// The last active file (empty means none).
    pub active: String,
    /// The language of plugin strings chosen in the menu (empty: `sLanguage` of the CK ini).
    pub strings: String,
    pub win_w: f32,
    pub win_h: f32,
    /// Where the windows are inside the main one.
    pub layout: Layout,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            game: PathBuf::new(),
            ru: windows_is_russian(),
            dark: false,
            objects: true,
            cell_view: true,
            preview: false,
            render: true,
            toolbar: true,
            statusbar: true,
            form_models: true,
            hover_models: true,
            nav_bar: None,
            snap: [64.0, 45.0],
            keys: Default::default(),
            lod: LodPaths::default(),
            plugins: Vec::new(),
            active: String::new(),
            strings: String::new(),
            win_w: 1400.0,
            win_h: 860.0,
            layout: Layout::default(),
        }
    }
}

/// Two finite numbers with a comma between them.
fn pair(v: &str) -> Option<[f32; 2]> {
    let (a, b) = v.split_once(',')?;
    let p = [a.trim().parse().ok()?, b.trim().parse().ok()?];
    p.iter().all(|x: &f32| x.is_finite()).then_some(p)
}

impl Settings {
    pub fn path() -> PathBuf {
        exe_dir().join("OpenCK.ini")
    }

    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        let mut layout = None;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "game" => s.game = PathBuf::from(v),
                "lang" => s.ru = v != "en",
                "dark" => s.dark = v == "1",
                "objects" => s.objects = v == "1",
                "cell_view" => s.cell_view = v == "1",
                "preview" => s.preview = v == "1",
                "render" => s.render = v == "1",
                "toolbar" => s.toolbar = v == "1",
                "statusbar" => s.statusbar = v == "1",
                "form_models" => s.form_models = v == "1",
                "hover_models" => s.hover_models = v == "1",
                "nav_bar" => s.nav_bar = pair(v),
                "snap" => s.snap = pair(v).map_or(s.snap, |[g, a]| [g.clamp(1.0, 4096.0), a.clamp(1.0, 180.0)]),
                "keys" => s.keys = crate::render_window::keys::Keys::parse(v),
                "lod" => {
                    let mut it = v.split('|').map(str::to_string);
                    s.lod.tool = it.next().and_then(|n| n.parse().ok()).filter(|n| *n < 4).unwrap_or(0);
                    s.lod.output = it.next().unwrap_or_default();
                    s.lod.exe = std::array::from_fn(|_| it.next().unwrap_or_default());
                }
                "plugins" => s.plugins = v.split('|').filter(|x| !x.is_empty()).map(String::from).collect(),
                "active" => s.active = v.to_string(),
                "strings" => s.strings = v.to_lowercase(),
                "win_w" => s.win_w = v.parse().ok().filter(|x: &f32| x.is_finite()).unwrap_or(s.win_w).max(800.0),
                "win_h" => s.win_h = v.parse().ok().filter(|x: &f32| x.is_finite()).unwrap_or(s.win_h).max(500.0),
                "layout" => layout = Layout::parse(v),
                _ => {}
            }
        }
        match layout {
            Some(l) => s.layout = l,
            // Written before the windows were laid out: the three main ones are opened, as in the CK.
            None => (s.objects, s.cell_view, s.render) = (true, true, true),
        }
        s
    }

    pub fn to_text(&self) -> String {
        format!(
            "; OpenCK settings\ngame={}\nlang={}\ndark={}\nobjects={}\ncell_view={}\npreview={}\nrender={}\ntoolbar={}\nstatusbar={}\nform_models={}\nhover_models={}\nnav_bar={}\nsnap={},{}\nkeys={}\nlod={}|{}|{}\nplugins={}\nactive={}\nstrings={}\nwin_w={}\nwin_h={}\nlayout={}\n",
            self.game.display(),
            if self.ru { "ru" } else { "en" },
            u8::from(self.dark),
            u8::from(self.objects),
            u8::from(self.cell_view),
            u8::from(self.preview),
            u8::from(self.render),
            u8::from(self.toolbar),
            u8::from(self.statusbar),
            u8::from(self.form_models),
            u8::from(self.hover_models),
            self.nav_bar.map(|[x, y]| format!("{x},{y}")).unwrap_or_default(),
            self.snap[0],
            self.snap[1],
            self.keys.to_text(),
            self.lod.tool,
            self.lod.output,
            self.lod.exe.join("|"),
            self.plugins.join("|"),
            self.active,
            self.strings,
            self.win_w.round(),
            self.win_h.round(),
            self.layout.to_text(),
        )
    }

    pub fn load() -> Settings {
        let mut s = std::fs::read_to_string(Self::path()).map(|t| Self::parse(&t)).unwrap_or_default();
        if s.game.as_os_str().is_empty() {
            s.game = find_game().unwrap_or_default();
        }
        s
    }

    pub fn save(&self) {
        let _ = std::fs::write(Self::path(), self.to_text());
    }
}

/// The display language of Windows is Russian.
#[cfg(windows)]
fn windows_is_russian() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: the function takes nothing and only returns a number.
    is_russian(unsafe { GetUserDefaultUILanguage() })
}

#[cfg(not(windows))]
fn windows_is_russian() -> bool {
    false
}

/// The low ten bits of a LANGID are the language, the rest is the country.
#[cfg(any(windows, test))]
fn is_russian(langid: u16) -> bool {
    langid & 0x3FF == 0x19
}

/// The game folder: `OPENCK_SKYRIM_DIR`, then the Bethesda registry key (Steam writes it on install).
pub fn find_game() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("OPENCK_SKYRIM_DIR") {
        return Some(PathBuf::from(p));
    }
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\WOW6432Node\Bethesda Softworks\Skyrim Special Edition",
            "/v",
            "installed path",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().find(|l| l.contains("REG_SZ"))?;
    let path = PathBuf::from(line.split("REG_SZ").nth(1)?.trim());
    path.join("SkyrimSE.exe").is_file().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_of_windows() {
        // Russian (Russia), Russian (Moldova); English (US), German, Ukrainian.
        assert!([0x0419, 0x0819].into_iter().all(is_russian));
        assert!(![0x0409, 0x0407, 0x0422].into_iter().any(is_russian));
        // The language chosen in the menu is above that of Windows; without a choice it is the one of Windows.
        assert_eq!((Settings::parse("lang=ru\n").ru, Settings::parse("lang=en\n").ru), (true, false));
        assert_eq!(Settings::parse("dark=1\n").ru, windows_is_russian());
    }

    #[test]
    fn ini_round_trip() {
        let s = Settings {
            game: PathBuf::from(r"D:\Games\Skyrim Special Edition"),
            ru: false,
            dark: true,
            objects: false,
            cell_view: true,
            preview: true,
            render: false,
            toolbar: false,
            statusbar: true,
            form_models: false,
            hover_models: false,
            nav_bar: Some([40.0, 90.5]),
            snap: [32.0, 15.0],
            keys: crate::render_window::keys::Keys::parse("Raise:Ctrl+J|Water:"),
            lod: LodPaths { tool: 2, exe: [String::new(), "D:\\xLODGen".into(), "D:\\Tools\\DynDOLOD".into(), String::new()], output: "D:\\LOD out".into() },
            plugins: vec!["Skyrim.esm".into(), "My Mod.esp".into()],
            active: "My Mod.esp".into(),
            strings: "russian".into(),
            win_w: 1200.0,
            win_h: 700.0,
            layout: Layout::ready(crate::dock::Ready::Columns),
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
        // Unknown keys, comments and junk are ignored; sizes have a floor.
        let t = Settings::parse("; c\nfoo=bar\nwin_w=12\nwin_h=nan\nlang=ru\n");
        assert_eq!((t.win_w, t.win_h, t.ru), (800.0, 860.0, true));
        assert_eq!((t.toolbar, t.statusbar, t.nav_bar, t.snap), (true, true, None, [64.0, 45.0]));
        assert_eq!(Settings::parse("nav_bar=1\nsnap=0,nan\n").snap, [64.0, 45.0]);
        // A file without a layout opens the three main windows whatever it says; one with it is taken at its word.
        let old = Settings::parse("cell_view=0\nrender=0\n");
        assert_eq!((old.objects, old.cell_view, old.render), (true, true, true));
        let new = Settings::parse("cell_view=0\nlayout=0.5,0.5,0.5\n");
        assert_eq!((new.objects, new.cell_view, new.render), (true, false, true));
    }
}
