//! The main window: menu, status bar and the windows inside it.

mod extra;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Color32, Key, KeyboardShortcut, Modifiers, RichText};
use openck_esp::Sig;
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;
use openck_session::{Active, BatchAction, Export, Form, Kept, OpenOptions, Report, Session};

use crate::archive::{ArchiveAsk, ArchiveWin};
use crate::batch::{BatchAsk, BatchWin};
use crate::cells::CellView;
use crate::commands::{self, Cmd, Item, Job};
use crate::crash;
use crate::data::{DataDialog, DataResult};
use crate::dock::{self, Docker, Layout};
use crate::height::{HeightOut, HeightWin};
use crate::dialogue_window::{TalkOut, TalkWin};
use crate::story_window::{self, StoryOut, StoryWin};
use crate::layout::Push;
use crate::look;
use crate::forms::{self, FormView};
use crate::lod_window::{LodAsk, LodWin};
use crate::ref_pick::Want;
use crate::region_window::{RegionOut, RegionWin};
use crate::i18n::{is_ru, set_ru, tl};
use crate::objects::{Action, Objects};
use crate::nav_jobs::{JobAct, JobWin};
use crate::papyrus::{Papyrus, ScriptAct};
use crate::script_editor::{self, CodeAct, CodeWin};
use crate::preview::{Preview, Screen, screen, under_meshes};
use crate::render::Renderer;
use crate::render_window::keys::{Act, Chord, KEYS};
use crate::render_window::{Make, Outcome, RenderWindow, View};
use crate::report_window::{ReportAct, ReportWin};
use crate::settings::Settings;
use crate::toolbar::{Icons, Strip};
use crate::tools::{CheckWin, CleanWin, EslWin, FinderWin, ToolAct};
use crate::use_info::{Pick, UseInfo};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const IDLES: [u8; 4] = *b"IDLE";
const DEFAULTS: [u8; 4] = *b"DOBJ";

/// Command line: a session to open at start and a screenshot to take (for checking the layout without a person).
#[derive(Default, Debug)]
pub struct Args {
    pub game: Option<PathBuf>,
    pub plugins: Vec<String>,
    pub active: Option<Active>,
    pub sig: Option<Sig>,
    pub form: Option<GlobalId>,
    /// A form to show the Use Info window of.
    pub use_info: Option<GlobalId>,
    /// A cell or a reference to show in Cell View.
    pub cell: Option<GlobalId>,
    /// A form to show in the Preview Window.
    /// And the number of its animation in the list.
    pub preview: Option<(GlobalId, usize)>,
    /// A cell or a reference to show in the Render Window.
    pub render: Option<GlobalId>,
    /// The camera of the Render Window: yaw and pitch in degrees, the distance.
    pub camera: Option<[f32; 3]>,
    /// The time of the day in it.
    pub hour: Option<f32>,
    /// A model folder of `sig` to choose in the tree (`Architecture\WhiteRun`).
    pub folder: Option<String>,
    pub filter: Option<String>,
    pub lang: Option<bool>,
    /// The language of plugin strings (`russian`).
    pub strings: Option<String>,
    pub data: bool,
    /// A tool window to open after loading: `clean`, `esl`, `batch[:N]`, `land`, `flow`, `navmesh` or `find:ТЕКСТ`.
    pub tool: Option<String>,
    pub screenshot: Option<PathBuf>,
}

/// Command-line help, shown in a message box (the window has no console).
const USAGE: &str = "openck-editor [options]
  --game FOLDER         the game folder (else from OpenCK.ini, OPENCK_SKYRIM_DIR or the registry)
  --plugins A.esm,B.esp plugins to load (masters are added by themselves)
  --active NAME         the active plugin, one of the loaded
  --new NAME            a new active plugin
  --type SIG            open a type in the Object Window (WEAP)
  --folder PATH         a model folder of the type in the tree (Architecture\\WhiteRun)
  --form HEX            open a form by FormID
  --use-info HEX        the Use Info window of a form
  --cell HEX            Cell View on a cell or on the cell of a reference
  --preview HEX[/N]     the model of a form or an actor in the Preview Window, N is the line of the animation list, 0 for none
  --render HEX          a cell or a reference in the Render Window
  --camera Y,P,D        the camera of the Render Window: turn and tilt in degrees, distance
  --hour H              time of day in the Render Window (0–24)
  --filter TEXT         the filter of the Object Window
  --lang en|ru          language of the interface
  --strings LANGUAGE    language of plugin strings (english, russian…)
  --data                open the Data dialog
  --tool about|preferences|hotkeys|launch|validate|archive|scripts|source:NAME|voice:FORMID|compile|clean|esl|find:TEXT|batch:N|land|flow|navmesh|height:WORLD|lod|regions:WORLD/REGION/TAB|dialogue:QUEST/TAB|story:TEXT|form:FORMID/TAB|form:FORMID/model|form:FORMID/head|form:FORMID/effect|hover:FORMID|report:NAME|show:TOGGLE|menu:ITEM|ITEM|do:ITEM  a tool window after loading
  --screenshot FILE.png a picture of the window after loading, then exit";

const USAGE_RU: &str = "openck-editor [ключи]
  --game ПАПКА          папка игры (иначе из OpenCK.ini, OPENCK_SKYRIM_DIR или реестра)
  --plugins A.esm,B.esp плагины набора (мастера добавляются сами)
  --active ИМЯ          активный плагин из набора
  --new ИМЯ             новый активный плагин
  --type SIG            открыть тип в окне объектов (WEAP)
  --folder ПУТЬ         папка модели типа в дереве (Architecture\\WhiteRun)
  --form HEX            открыть форму по FormID
  --use-info HEX        окно Use Info формы
  --cell HEX            Cell View на ячейке или на ячейке ссылки
  --preview HEX[/N]     модель формы или актёр в окне предпросмотра, N — строка списка анимаций, 0 — без них
  --render HEX          ячейка или ссылка в окне рендера
  --camera Г,Н,Р        камера окна рендера: поворот и наклон в градусах, расстояние
  --hour Ч              время суток в окне рендера (0–24)
  --filter ТЕКСТ        фильтр окна объектов
  --lang en|ru          язык интерфейса
  --strings ЯЗЫК        язык строк плагинов (english, russian…)
  --data                открыть диалог Data
  --tool about|preferences|hotkeys|launch|validate|archive|scripts|source:NAME|voice:FORMID|compile|clean|esl|find:ТЕКСТ|batch:N|land|flow|navmesh|height:МИР|lod|regions:МИР/РЕГИОН/ВКЛАДКА|dialogue:КВЕСТ/ВКЛАДКА|story:ТЕКСТ|form:FORMID/ВКЛАДКА|form:FORMID/model|form:FORMID/head|form:FORMID/effect|hover:FORMID|report:ИМЯ|show:ПЕРЕКЛЮЧАТЕЛЬ|menu:ПУНКТ|ПУНКТ|do:ПУНКТ  окно инструмента после загрузки
  --screenshot ФАЙЛ.png снимок окна после загрузки и выход";

fn usage() -> &'static str {
    pick(USAGE, USAGE_RU)
}

impl Args {
    pub fn parse(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut a = Args::default();
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(tr!("{k}: no value", "{k}: нет значения"));
            match k.as_str() {
                "--game" => a.game = Some(PathBuf::from(v()?)),
                "--plugins" => a.plugins = v()?.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                "--active" => a.active = Some(Active::Existing(v()?)),
                "--new" => a.active = Some(Active::New(v()?)),
                "--type" => {
                    let t = v()?;
                    let b: [u8; 4] = t.as_bytes().try_into().map_err(|_| tr!("--type {t}: 4 characters are needed",
                        "--type {t}: нужно 4 символа"))?;
                    a.sig = Some(Sig(b));
                }
                "--form" => {
                    let t = v()?;
                    a.form = Some(GlobalId(u32::from_str_radix(t.trim_start_matches("0x"), 16).map_err(|e| format!("--form {t}: {e}"))?));
                }
                "--use-info" => {
                    let t = v()?;
                    a.use_info = Some(GlobalId(u32::from_str_radix(t.trim_start_matches("0x"), 16).map_err(|e| format!("--use-info {t}: {e}"))?));
                }
                "--cell" => {
                    let t = v()?;
                    a.cell = Some(GlobalId(u32::from_str_radix(t.trim_start_matches("0x"), 16).map_err(|e| format!("--cell {t}: {e}"))?));
                }
                "--preview" => {
                    let t = v()?;
                    let (id, row) = t.split_once('/').unwrap_or((&t, "0"));
                    let id = u32::from_str_radix(id.trim_start_matches("0x"), 16).map_err(|e| format!("--preview {t}: {e}"))?;
                    a.preview = Some((GlobalId(id), row.parse().map_err(|e| format!("--preview {t}: {e}"))?));
                }
                "--render" => {
                    let t = v()?;
                    a.render = Some(GlobalId(u32::from_str_radix(t.trim_start_matches("0x"), 16).map_err(|e| format!("--render {t}: {e}"))?));
                }
                "--camera" => {
                    let t = v()?;
                    let n: Vec<f32> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    a.camera = Some(n.try_into().map_err(|_| tr!("--camera {t}: three numbers are needed",
                        "--camera {t}: нужно три числа"))?);
                }
                "--hour" => {
                    let t = v()?;
                    a.hour = Some(t.parse().map_err(|e| format!("--hour {t}: {e}"))?);
                }
                "--folder" => a.folder = Some(v()?),
                "--filter" => a.filter = Some(v()?),
                "--lang" => a.lang = Some(v()? != "en"),
                "--strings" => a.strings = Some(v()?),
                "--data" => a.data = true,
                "--tool" => a.tool = Some(v()?),
                "--screenshot" => a.screenshot = Some(PathBuf::from(v()?)),
                "--help" | "-h" | "/?" => return Err(usage().to_string()),
                _ => return Err(tr!("unknown option {k}\n\n{}", "неизвестный ключ {k}\n\n{}", usage())),
            }
        }
        Ok(a)
    }
}

/// What a dialog button does to the app after the dialog is drawn.
type Then = Box<dyn FnOnce(&mut App)>;

struct FormWin {
    /// Its place on the screen stays when it goes over to another form: the first form, and a number if that is taken.
    key: (u32, u32),
    form: Form,
    open: bool,
    view: FormView,
}

impl FormWin {
    fn id(&self) -> egui::Id {
        match self.key {
            (g, 0) => egui::Id::new(("form", g)),
            k => egui::Id::new(("form", k)),
        }
    }

    /// Cancel is not enough to close the window: it has a list of forms and changes.
    fn asks(&self) -> bool {
        self.view.listed && self.form.editable && (self.form.is_changed() || self.view.has_code())
    }

    /// The window has the model beside the fields.
    fn pane(&self, st: &Settings) -> bool {
        st.form_models && crate::model_pane::has(self.form.sig)
    }

    /// The window has a picture of its own.
    fn draws(&self) -> bool {
        matches!(&self.form.sig.0, b"NPC_" | b"RACE") && self.view.portrait.on() || self.form.sig.0 == *b"FURN"
    }
}

enum Ask {
    /// The check found errors: save anyway?
    SaveErrors(Vec<String>),
    /// Unsaved changes on exit.
    Close,
    /// Unsaved changes in the window of a form.
    CloseForm(GlobalId),
    /// The index of an addon node is taken: change it?
    AddonIndex(GlobalId, &'static str),
    /// Editor ID for a new form of the type.
    NewForm(Sig, String),
    Message(String, String),
    /// Unsaved changes before starting the game.
    Launch,
    /// A new editor ID.
    Rename(GlobalId, String),
    /// Delete the references that repeat others in this cell?
    DeleteDuplicates(GlobalId),
    /// Delete the references? Those with a location reference type, the last one first, are asked about one by one.
    DeleteTagged { refs: Vec<GlobalId>, tagged: Vec<GlobalId> },
    /// Move the copied references into the cell?
    MoveRefs(Vec<(GlobalId, openck_world::Transform)>, GlobalId),
}

/// What is to be deleted and asked about after an answer about the last of `tagged`: `no` leaves it in place, `all` asks
/// no more.
fn tagged_answer(refs: &[GlobalId], tagged: &[GlobalId], no: bool, all: bool) -> (Vec<GlobalId>, Vec<GlobalId>) {
    let Some((g, rest)) = tagged.split_last() else { return (refs.to_vec(), Vec::new()) };
    let refs = refs.iter().copied().filter(|r| !no || r != g).collect();
    (refs, if all { Vec::new() } else { rest.to_vec() })
}

#[cfg(test)]
#[test]
fn answers_about_tagged_references() {
    let [a, b, c] = [1, 2, 3].map(GlobalId);
    assert_eq!(tagged_answer(&[a, b, c], &[c, a], false, false), (vec![a, b, c], vec![c]));
    assert_eq!(tagged_answer(&[a, b, c], &[c, a], true, false), (vec![b, c], vec![c]));
    assert_eq!(tagged_answer(&[b, c], &[c], true, false), (vec![b], vec![]));
    assert_eq!(tagged_answer(&[a, b, c], &[c, a], false, true), (vec![a, b, c], vec![]));
}

/// Stands for [`Linking`] where a form window would wait for the Render Window.
const LINKING: GlobalId = GlobalId(u32::MAX);

/// Set Enable Parent and the like of Cell View: the reference is being chosen.
struct Linking {
    what: BatchAction,
    refs: Vec<GlobalId>,
    view: FormView,
    started: bool,
}

/// The CK's dialog «Select Form» before a primitive that is a reference to a form.
struct NewPrimitive {
    what: Make,
    shape: openck_session::Shape,
    list: crate::batch::Choices,
    form: Option<GlobalId>,
}

pub struct App {
    linking: Option<Linking>,
    new_primitive: Option<NewPrimitive>,
    st: Settings,
    args: Args,
    s: Option<Session>,
    loading: Option<Receiver<Result<Session, String>>>,
    data: Option<DataDialog>,
    objects: Objects,
    dock: Docker,
    /// Counts session changes: cached views are rebuilt when it moves.
    generation: u64,
    forms: Vec<FormWin>,
    uses: Vec<UseInfo>,
    cells: CellView,
    preview: Preview,
    /// The model of the row under the pointer.
    hover: crate::model_pane::Hover,
    /// For the pictures of Model Data dialogs.
    screens: Vec<Screen>,
    render: RenderWindow,
    /// Made when a window first needs it; an error stays and is shown there.
    renderer: Option<Result<Renderer, String>>,
    /// The renderer reads the files of the current session.
    renderer_open: bool,
    clean: Option<CleanWin>,
    esl: Option<EslWin>,
    finder: Option<FinderWin>,
    check: Option<CheckWin>,
    archive: Option<ArchiveWin>,
    papyrus: Option<Papyrus>,
    /// The editor of scripts; it outlives a set of plugins, as what is typed there is not theirs.
    code: Option<CodeWin>,
    /// The script to open there (`--tool source:NAME`).
    source: Option<String>,
    batch: Option<BatchWin>,
    height: Option<HeightWin>,
    regions: Option<RegionWin>,
    talk: Option<TalkWin>,
    story: Option<StoryWin>,
    lod: Option<LodWin>,
    report: Option<ReportWin>,
    /// Items of the menu by their English names to go through after loading, the last one first (`--tool menu:`).
    items: Vec<String>,
    job: Option<JobWin>,
    ask: Option<Ask>,
    /// The window of this form waits for a reference from the Render Window.
    aiming: Option<GlobalId>,
    icons: Icons,
    extra: extra::Extra,
    /// The windows Preferences and Render Window Hotkeys are open.
    preferences: bool,
    hotkeys: bool,
    /// The row of that window that waits for a key, and what the last change has told.
    new_key: Option<usize>,
    key_note: String,
    status: String,
    may_close: bool,
    title: String,
    /// Frames drawn since the data was loaded (the screenshot waits for the layout to settle).
    settled: u32,
    shot_sent: bool,
    /// The text field «Other language» of the strings menu.
    other_lang: String,
}

fn load_fonts(ctx: &egui::Context) {
    // Microsoft Sans Serif 8, as in the CK (its MS Shell Dlg); Tahoma has what it lacks, then the built-in font. The letters
    // are fitted to the pixels, as in Windows (vendor/epaint): without it this font is ugly.
    let win = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let mut fd = egui::FontDefinitions::default();
    let mut n = 0;
    for (name, file) in [("sans", "micross.ttf"), ("tahoma", "tahoma.ttf")] {
        if let Ok(bytes) = std::fs::read(PathBuf::from(&win).join("Fonts").join(file)) {
            fd.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes).tweak(egui::FontTweak { hinted: true, ..Default::default() })));
            fd.families.entry(egui::FontFamily::Proportional).or_default().insert(n, name.into());
            n += 1;
        }
    }
    ctx.set_fonts(fd);
}

impl App {
    pub fn new(cc: &eframe::CreationContext, st: Settings, args: Args) -> App {
        load_fonts(&cc.egui_ctx);
        dock::style(&cc.egui_ctx);
        cc.egui_ctx.set_theme(if st.dark { egui::Theme::Dark } else { egui::Theme::Light });
        let mut app = App {
            st,
            args,
            s: None,
            loading: None,
            data: None,
            objects: Objects::default(),
            dock: Docker::default(),
            generation: 0,
            forms: Vec::new(),
            uses: Vec::new(),
            cells: CellView::default(),
            preview: Preview::default(),
            hover: Default::default(),
            screens: Vec::new(),
            render: RenderWindow::default(),
            new_primitive: None,
            renderer: None,
            renderer_open: false,
            clean: None,
            esl: None,
            finder: None,
            check: None,
            report: None,
            items: Vec::new(),
            job: None,
            archive: None,
            papyrus: None,
            code: None,
            source: None,
            batch: None,
            height: None,
            regions: None,
            talk: None,
            story: None,
            lod: None,
            ask: None,
            aiming: None,
            linking: None,
            icons: Icons::default(),
            extra: Default::default(),
            preferences: false,
            hotkeys: false,
            new_key: None,
            key_note: String::new(),
            status: String::new(),
            may_close: false,
            title: String::new(),
            settled: 0,
            shot_sent: false,
            other_lang: String::new(),
        };
        app.set_snap();
        if let Some(g) = app.args.game.clone() {
            app.st.game = g;
        }
        if let Some(ru) = app.args.lang {
            app.st.ru = ru;
        }
        set_ru(app.st.ru);
        if let Some(active) = app.args.active.clone() {
            let plugins = if app.args.plugins.is_empty() { app.st.plugins.clone() } else { app.args.plugins.clone() };
            app.start(OpenOptions { game: app.st.game.clone(), plugins, active });
            if app.args.data {
                app.open_data();
            }
        } else if app.args.data || app.args.screenshot.is_none() {
            app.open_data();
        }
        app
    }

    fn move_refs(&mut self, places: &[(GlobalId, openck_world::Transform)], cell: GlobalId) {
        let Some(s) = &mut self.s else { return };
        match s.relocate_refs(places, cell) {
            Ok(()) => {
                self.changed();
                self.reload_forms();
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    /// Give the Render Window the steps of the snap and the keys from the settings.
    fn set_snap(&mut self) {
        self.render.keys = self.st.keys.clone();
        for (to, from) in self.render.snap_steps().into_iter().zip(self.st.snap) {
            *to = from;
        }
    }

    fn open_data(&mut self) {
        self.data = Some(DataDialog::new(&self.st.game, &self.st.plugins, &self.st.active));
    }

    /// Load the set on a worker thread: the window stays alive meanwhile.
    fn start(&mut self, opts: OpenOptions) {
        self.st.game = opts.game.clone();
        self.st.plugins = opts.plugins.clone();
        self.st.active = match &opts.active {
            Active::Existing(n) | Active::New(n) => n.clone(),
        };
        self.st.save();
        crash::crumb(&format!("open {:?} active {}", opts.plugins, self.st.active));
        let (tx, rx) = channel();
        let cells = self.st.cell_view || self.st.render || self.args.cell.is_some() || self.args.render.is_some();
        std::thread::spawn(move || {
            // The use index (about a second on the game masters) is built here too: Count and Users need it.
            let r = Session::open(&opts).map(|mut s| {
                s.index_uses();
                if cells && let Err(e) = s.build_world() {
                    s.warnings.push(e.to_string());
                }
                s
            });
            let _ = tx.send(r.map_err(|e| e.to_string()));
        });
        self.loading = Some(rx);
        self.s = None;
        self.forms.clear();
        self.uses.clear();
        self.cells = CellView::default();
        self.preview.reset();
        self.render.reset();
        if let Some(Ok(r)) = &mut self.renderer {
            r.close();
        }
        self.renderer_open = false;
        self.close_tools();
        self.objects = Objects::default();
        self.status = tl("Loading…").to_string();
    }

    fn poll_loading(&mut self) {
        let Some(rx) = &self.loading else { return };
        let Ok(r) = rx.try_recv() else { return };
        self.loading = None;
        match r {
            Ok(mut s) => {
                self.objects.refresh(&mut s);
                if let Some(sig) = self.args.sig {
                    self.objects.choose(sig, self.args.folder.clone());
                }
                if let Some(f) = self.args.filter.clone() {
                    self.objects.filter = f;
                }
                self.status = format!("{}: {}", tl("Plugins loaded"), s.set.plugins.len());
                let lang = self.args.strings.clone().unwrap_or_else(|| self.st.strings.clone());
                if !lang.is_empty()
                    && let Err(e) = s.set_language(&lang)
                {
                    s.warnings.push(e.to_string());
                }
                if !s.warnings.is_empty() {
                    self.ask = Some(Ask::Message(tl("Warnings").into(), s.warnings.join("\n")));
                }
                self.s = Some(s);
                self.generation += 1;
                self.settled = 0;
                if let Some(g) = self.args.form {
                    self.open_form(g);
                }
                if let Some(g) = self.args.use_info {
                    self.act(Action::UseInfo(g));
                }
                if let Some(g) = self.args.cell {
                    self.show_cell(g);
                }
                if let Some((g, row)) = self.args.preview {
                    self.act(Action::Preview(g));
                    self.preview.play(row);
                }
                (self.render.hour, self.render.start) = (self.args.hour.unwrap_or(self.render.hour), self.args.camera);
                if let Some(g) = self.args.render {
                    self.act(Action::View(g));
                }
                if let Some(t) = self.args.tool.clone() {
                    if let Some(c) = t.strip_prefix("do:").and_then(commands::by_label) {
                        self.extra.run = Some(c);
                        return;
                    }
                    match t.strip_prefix("menu:") {
                        Some(names) => self.items = names.split('|').rev().map(String::from).collect(),
                        None => self.open_tool(&t),
                    }
                }
            }
            Err(e) => {
                self.status.clear();
                self.ask = Some(Ask::Message(tl("Error").into(), e));
            }
        }
    }

    /// Show and edit strings in `lang`. Form windows with unapplied edits hold text in the old encoding: then nothing
    /// switches.
    fn switch_strings(&mut self, lang: &str) {
        let Some(s) = &mut self.s else { return };
        if self.forms.iter().any(|w| w.form.is_changed()) {
            self.ask = Some(Ask::Message(tl("Language of strings").into(), tl("Apply or cancel the changes in form windows first").into()));
            return;
        }
        let before = s.warnings.len();
        match s.set_language(lang) {
            Ok(()) => {
                self.st.strings = s.language.clone();
                self.st.save();
                if s.warnings.len() > before {
                    self.ask = Some(Ask::Message(tl("Warnings").into(), s.warnings[before..].join("\n")));
                }
                self.changed();
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    fn changed(&mut self) {
        self.generation += 1;
        if let Some(s) = &mut self.s {
            self.objects.refresh(s);
            s.index_uses();
            for w in &mut self.uses {
                w.refresh(s);
            }
        }
    }

    fn open_form(&mut self, g: GlobalId) {
        let Some(s) = &self.s else { return };
        // The CK shows a node of the Story Manager in the tree.
        if s.set.winner(g).is_some_and(|(_, r)| story_window::is_node(r.sig())) {
            self.open_story(Some(g));
            return;
        }
        if s.set.winner(g).is_some_and(|(_, r)| r.sig() == Sig(*b"REGN")) {
            let w = self.regions.get_or_insert_with(|| RegionWin::new(""));
            (w.open, w.go) = (true, Some(g));
            return;
        }
        self.open_fields(g);
    }

    /// The window of the form itself, also of a type that has an editor.
    fn open_fields(&mut self, g: GlobalId) {
        let Some(s) = &self.s else { return };
        if let Some(i) = self.forms.iter().position(|w| w.form.form == g) {
            let w = self.forms.remove(i);
            self.forms.push(w);
            return;
        }
        match s.open_form(g) {
            Ok(form) => self.forms.push(FormWin { key: (0..).map(|n| (g.0, n)).find(|k| self.forms.iter().all(|w| w.key != *k)).unwrap(), view: FormView::of(form.sig), form, open: true }),
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    /// Open Cell View on a cell or on the cell of a reference.
    fn show_cell(&mut self, g: GlobalId) {
        let Some(s) = &mut self.s else { return };
        if self.cells.go_to(s, g) {
            self.st.cell_view = true;
        } else {
            self.ask = Some(Ask::Message(tl("Cell View").into(), format!("{g}: {}", tl("no such cell"))));
        }
    }

    fn object_window(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.s else { return };
        if !self.st.objects {
            return;
        }
        let mut action = None;
        let st = &mut self.st;
        self.dock.show(ctx, &mut st.layout, "objects", tl("Object Window"), &mut st.objects, egui::vec2(760.0, 640.0), egui::vec2(360.0, 200.0), |ui| {
            action = self.objects.show(ui, s, &mut self.icons, self.generation);
        });
        if let Some(a) = action {
            self.act(a);
        }
    }

    fn cell_window(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.s else { return };
        if !self.st.cell_view {
            return;
        }
        let mut action = None;
        let before = self.cells.objects();
        let st = &mut self.st;
        let size = egui::vec2(1080.0, 560.0);
        self.dock.show(ctx, &mut st.layout, "cells", tl("Cell View"), &mut st.cell_view, size, egui::vec2(360.0, 200.0), |ui| {
            action = self.cells.show(ui, s, self.generation);
        });
        let now = self.cells.objects();
        if now != before {
            self.render.select_all(&now);
        }
        if let Some(a) = action {
            self.act(a);
        }
    }

    /// Make the renderer for the windows that draw, once per frame.
    fn poll_renderer(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(s) = &self.s else { return };
        if !self.st.preview && !self.st.render && self.forms.iter().all(|w| w.view.model.is_none() && !w.draws() && !w.pane(&self.st)) && !(self.st.hover_models && self.objects.hovered.is_some()) && self.hover.fixed.is_none() {
            return;
        }
        let made = self.renderer.get_or_insert_with(|| {
            let gl = frame.gl().ok_or(pick("no OpenGL", "нет OpenGL"))?;
            Renderer::new(gl.clone())
        });
        if let Ok(r) = made {
            if !std::mem::replace(&mut self.renderer_open, true) {
                r.open(&s.fs, ctx);
            }
            r.poll(ctx);
        }
    }

    fn render_window(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // The windows of a weather and of an image space modifier are seen in it at once.
        let clock = ctx.input(|i| i.time);
        let s = self.s.as_ref();
        self.render.weather = self.forms.iter().find_map(|w| crate::sky_knobs::weather(s?, &w.form, &w.view));
        let effect = self.forms.iter_mut().find_map(|w| crate::sky_knobs::effect(&w.form, &mut w.view, clock));
        self.render.effect = effect.map(|e| e.0);
        if effect.is_some_and(|e| e.1) {
            ctx.request_repaint();
        }
        let (Some(s), Some(made)) = (&mut self.s, &mut self.renderer) else { return };
        if !self.st.render {
            return;
        }
        let mut open = true;
        let mut out = None;
        let (title, size) = (self.render.title(s), egui::vec2(980.0, 660.0));
        self.dock.show(ctx, &mut self.st.layout, "render", &title, &mut open, size, egui::vec2(420.0, 300.0), |ui| match made {
            Ok(r) => out = Some(self.render.show(ui, s, r, frame, self.generation)),
            Err(e) => {
                ui.label(e.as_str());
            }
        });
        if !open {
            self.st.render = false;
            self.st.save();
        }
        let Some(mut out) = out else { return };
        if let (Some(s), true) = (&mut self.s, open) {
            let set = self.render.land_window(ctx, s, self.generation);
            out.changed |= set.changed;
            out.error = out.error.or(set.error);
            out.changed |= self.render.nav_dialogs(ctx, s).changed;
        }
        self.render_done(ctx, out);
    }

    /// Do what the Render Window has asked for.
    fn render_done(&mut self, ctx: &egui::Context, out: Outcome) {
        if let Some(g) = out.target {
            match (self.aiming.take(), &mut self.batch, &self.s) {
                (Some(LINKING), ..) => {
                    if let Some(l) = &mut self.linking {
                        l.view.refs.tell(Some(g));
                    }
                }
                (Some(f), ..) => {
                    if let Some(w) = self.forms.iter_mut().find(|w| w.form.form == f) {
                        w.view.refs.tell(Some(g));
                    }
                }
                (None, Some(w), Some(s)) => w.aim(ctx, s, g),
                _ => {}
            }
        }
        if out.batch {
            self.open_tool("batch");
        }
        if let Some(c) = out.ask {
            self.command(ctx, c);
        }
        if let Some(t) = out.note {
            self.status = t.into();
        }
        if out.changed {
            self.status.clear();
            self.changed();
            self.reload_forms();
        }
        if let (Some(g), Some(s)) = (out.picked, &mut self.s)
            && self.st.cell_view
        {
            self.cells.select(s, g);
        }
        if let Some(e) = out.error {
            self.ask = Some(Ask::Message(tl("Render Window").into(), e));
        }
        if let Some(a) = out.action {
            self.act(a);
        }
    }

    fn preview_window(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let (Some(s), Some(made)) = (&self.s, &mut self.renderer) else { return };
        if !self.st.preview {
            return;
        }
        let mut open = true;
        let (size, least) = (egui::vec2(820.0, 600.0), egui::vec2(420.0, 260.0));
        match made {
            Ok(r) => {
                self.preview.follow(s, self.objects.selected);
                let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
                if let Some(f) = dropped {
                    match under_meshes(&s.game.join("Data"), &f) {
                        Some(p) => self.preview.show_file(p),
                        None => {
                            let text = format!("{}\n{}", f.display(), tl("Only .nif files from Data\\Meshes can be shown"));
                            self.ask = Some(Ask::Message(tl("Preview Window").into(), text));
                        }
                    }
                }
                let title = self.preview.title(s, r);
                self.dock.show(ctx, &mut self.st.layout, "preview", &title, &mut open, size, least, |ui| {
                    self.preview.show(ui, s, r, frame, self.generation);
                });
            }
            Err(e) => {
                self.dock.show(ctx, &mut self.st.layout, "preview", tl("Preview Window"), &mut open, size, least, |ui| {
                    ui.label(e.as_str());
                });
            }
        }
        if !open {
            self.st.preview = false;
            self.st.save();
        }
    }

    fn height_window(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(w)) = (&mut self.s, &mut self.height) else { return };
        if !w.open {
            return;
        }
        let mut out = None;
        let mut open = true;
        let title = w.title();
        self.dock.show(ctx, &mut self.st.layout, "height", &title, &mut open, egui::vec2(1080.0, 720.0), egui::vec2(480.0, 300.0), |ui| {
            out = Some(w.show(ui, s, &mut self.icons, self.generation));
        });
        w.open = open;
        if let Some(out) = out {
            self.height_done(out);
        }
    }

    fn lod_window(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(w)) = (&mut self.s, &mut self.lod) else { return };
        if !w.open {
            return;
        }
        match w.show(ctx, s, self.generation) {
            Some(LodAsk::Open(g)) => self.open_form(g),
            Some(LodAsk::Keep(p)) => {
                self.st.lod = p;
                self.st.save();
            }
            None => {}
        }
    }

    fn region_window(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(w)) = (&mut self.s, &mut self.regions) else { return };
        if !w.open {
            return;
        }
        let mut out = RegionOut::default();
        let mut open = true;
        let title = w.title();
        self.dock.show(ctx, &mut self.st.layout, "regions", &title, &mut open, egui::vec2(1080.0, 700.0), egui::vec2(560.0, 420.0), |ui| {
            out = w.show(ui, s, self.generation);
        });
        // The CK writes the region when the window closes; one that cannot be written keeps the window.
        w.open = open || !w.save_asking(s, &mut out);
        self.region_done(out);
    }

    fn talk_window(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(w)) = (&mut self.s, &mut self.talk) else { return };
        if !w.open {
            return;
        }
        let mut out = TalkOut::default();
        let mut open = true;
        self.dock.show(ctx, &mut self.st.layout, "dialogue", tl("Dialogue"), &mut open, egui::vec2(1180.0, 640.0), egui::vec2(640.0, 360.0), |ui| {
            out = w.show(ui, s, self.generation);
        });
        w.open = open || !w.save(s, &mut out);
        self.talk_done(out);
    }

    fn open_story(&mut self, g: Option<GlobalId>) {
        let Some(s) = &mut self.s else { return };
        let mut out = StoryOut::default();
        self.story.get_or_insert_with(StoryWin::default).go(s, g, &mut out);
        self.story_done(out);
    }

    fn story_window(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(w)) = (&mut self.s, &mut self.story) else { return };
        if !w.open {
            return;
        }
        let mut out = StoryOut::default();
        let mut open = true;
        self.dock.show(ctx, &mut self.st.layout, "story", tl("Story Manager"), &mut open, egui::vec2(1008.0, 808.0), egui::vec2(1008.0, 460.0), |ui| {
            out = w.show(ui, s, self.generation);
        });
        open &= !std::mem::take(&mut w.done);
        w.open = open || !w.save(s, &mut out);
        self.story_done(out);
    }

    fn story_done(&mut self, out: StoryOut) {
        if let Some(e) = out.error {
            self.ask = Some(Ask::Message(tl("Story Manager").into(), e));
        }
        if out.changed {
            self.changed();
            self.reload_forms();
        }
        if let Some(g) = out.open {
            self.open_form(g);
        }
    }

    /// Put what is typed in the Dialogue and Story Manager windows into the plugin.
    fn save_talk(&mut self) {
        if let (Some(s), Some(w)) = (&mut self.s, &mut self.story) {
            let mut out = StoryOut::default();
            w.save(s, &mut out);
            self.story_done(out);
        }
        let (Some(s), Some(w)) = (&mut self.s, &mut self.talk) else { return };
        let mut out = TalkOut::default();
        w.save(s, &mut out);
        self.talk_done(out);
    }

    fn talk_done(&mut self, out: TalkOut) {
        if let Some(text) = out.status {
            self.status = text;
        }
        if let Some(e) = out.error {
            self.ask = Some(Ask::Message(tl("Dialogue").into(), e));
        }
        if out.changed {
            self.changed();
            self.reload_forms();
        }
        if let Some(g) = out.open {
            self.open_form(g);
        }
        if let Some(q) = out.export {
            self.export_talk(q);
        }
        if out.files
            && let Some(Err(e)) = self.s.as_mut().map(|s| s.reload_files())
        {
            self.ask = Some(Ask::Message(tl("Dialogue").into(), e.to_string()));
        }
    }

    fn export_talk(&mut self, quest: GlobalId) {
        let Some(s) = &self.s else { return };
        let name = format!("{}.txt", s.editor_id(quest));
        let dialog = rfd::FileDialog::new().set_title(tl("Export Dialogue")).set_directory(&s.game).set_file_name(name);
        let Some(path) = dialog.add_filter(tl("Text File (Tab Delimited)"), &["txt"]).save_file() else { return };
        match s.export_talk(quest, &path) {
            Ok(n) => self.status = format!("{}: {} ({} {n})", tl("Written"), path.display(), tl("lines")),
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    /// Put the region of the Region Editor into the plugin, if it was edited.
    fn save_region(&mut self) {
        let (Some(s), Some(w)) = (&mut self.s, &mut self.regions) else { return };
        let mut out = RegionOut::default();
        w.save(s, &mut out);
        self.region_done(out);
    }

    fn region_done(&mut self, out: RegionOut) {
        if let Some(text) = out.status {
            self.status = text;
        }
        if let Some(e) = out.error {
            self.ask = Some(Ask::Message(tl("Region Editor").into(), e));
        }
        if out.changed {
            self.changed();
            self.reload_forms();
        }
        if let Some(g) = out.fields {
            self.open_fields(g);
        }
        if let (Some((title, job, g)), Some(s)) = (out.navmesh, &mut self.s) {
            match JobWin::region(s, title, job, g) {
                Ok(w) => self.job = Some(w),
                Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
            }
        }
    }

    /// Put the map of the Heightmap Editor into the plugin, if it has changes.
    fn save_heights(&mut self) {
        let (Some(s), Some(w)) = (&mut self.s, self.height.as_mut().filter(|w| w.edited)) else { return };
        let mut out = HeightOut::default();
        w.save(s, &mut out);
        self.height_done(out);
    }

    fn height_done(&mut self, out: HeightOut) {
        if let Some(text) = out.status {
            self.status = text;
        }
        if let Some(e) = out.error {
            self.ask = Some(Ask::Message(tl("Heightmap Editor").into(), e));
        }
        if out.changed {
            self.changed();
            self.reload_forms();
            if let Some(w) = &mut self.height {
                w.follow(self.generation);
            }
        }
    }

    /// After undo/redo: re-read the forms the user has not touched; edited ones keep the edits.
    fn reload_forms(&mut self) {
        let Some(s) = &self.s else { return };
        self.forms.retain_mut(|w| {
            w.view.stale();
            if w.form.is_changed() {
                return true;
            }
            match s.open_form(w.form.form) {
                Ok(f) => {
                    w.form = f;
                    true
                }
                Err(_) => false,
            }
        });
    }

    fn undo(&mut self, redo: bool) {
        let Some(s) = &mut self.s else { return };
        let r = if redo { s.redo() } else { s.undo() };
        match r {
            Ok(Some(label)) => self.status = format!("{}: {label}", tl(if redo { "Redone" } else { "Undone" })),
            Ok(None) => self.status = tl(if redo { "Nothing to redo" } else { "Nothing to undo" }).into(),
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
        self.changed();
        self.reload_forms();
    }

    fn save(&mut self, force: bool) {
        let Some(s) = &mut self.s else { return };
        crash::crumb(&format!("save {}", s.active_name()));
        match s.save(force) {
            Ok(saved) if saved.written => {
                self.status = format!("{}: {}", tl("Saved"), saved.path.display());
                if saved.navmeshes > 0 {
                    self.status += &format!(". {}: {}", tl("Navmeshes made of cut-off pieces"), saved.navmeshes);
                    self.render.navmeshes_split();
                }
            }
            Ok(saved) => {
                let lines = saved.report.issues.iter().map(|i| i.to_string()).collect();
                self.ask = Some(Ask::SaveErrors(lines));
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    fn act(&mut self, a: Action) {
        let Some(s) = &mut self.s else { return };
        match a {
            Action::Open(g) => self.open_form(g),
            Action::New(sig) => self.ask = Some(Ask::NewForm(sig, String::new())),
            Action::Rename(g) => self.ask = Some(Ask::Rename(g, s.editor_id(g))),
            Action::DeleteDuplicates(g) => self.ask = Some(Ask::DeleteDuplicates(g)),
            Action::Link(what, refs) => self.linking = Some(Linking { what, refs, view: FormView::default(), started: false }),
            Action::DuplicateCell(g) => {
                crash::crumb(&format!("duplicate cell {g}"));
                let done = s.duplicate_cell(g).map(|c| {
                    self.cells.go_to(s, c);
                    format!("{}: {}", tl("New cell"), s.describe(c))
                });
                self.cells_changed(done);
            }
            Action::DeleteRefs(refs) => {
                let tagged: Vec<GlobalId> = refs.iter().rev().copied().filter(|g| s.loc_ref_type(*g).is_some()).collect();
                if tagged.is_empty() {
                    self.delete_refs(&refs);
                } else {
                    self.ask = Some(Ask::DeleteTagged { refs, tagged });
                }
            }
            Action::MoveRefs(places, cell) => self.ask = Some(Ask::MoveRefs(places, cell)),
            Action::UseInfo(g) => {
                if let Some(i) = self.uses.iter().position(|w| w.target == g) {
                    let w = self.uses.remove(i);
                    self.uses.push(w);
                } else {
                    self.uses.push(UseInfo::new(s, g));
                }
            }
            Action::Preview(g) => {
                if self.preview.show_form(s, g) {
                    self.st.preview = true;
                } else {
                    self.ask = Some(Ask::Message(tl("Preview Window").into(), format!("{}: {}", s.describe(g), tl("The form has no model"))));
                }
            }
            Action::View(g) => {
                if self.render.go_to(s, g) {
                    self.st.render = true;
                } else {
                    self.ask = Some(Ask::Message(tl("Render Window").into(), format!("{}: {}", s.describe(g), tl("no such cell"))));
                }
            }
            Action::Delete(g) => {
                let what = s.describe(g);
                match s.delete(g) {
                    Ok(d) => {
                        self.status = if d.reverted {
                            format!("{what}: {}", tl("Edit reverted to the master version"))
                        } else {
                            format!("{}: {what}; {} {}", tl("Deleted"), d.cleared.len(), tl("references cleared"))
                        };
                        self.forms.retain(|w| w.form.form != g);
                        self.changed();
                    }
                    Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
                }
            }
        }
    }

    fn close_tools(&mut self) {
        self.clean = None;
        self.esl = None;
        self.finder = None;
        self.check = None;
        self.archive = None;
        self.papyrus = None;
        self.batch = None;
        self.linking = None;
        self.height = None;
        self.regions = None;
        self.talk = None;
        self.story = None;
        self.lod = None;
        self.report = None;
        self.job = None;
    }

    /// `validate`, `archive`, `scripts`, `source:ИМЯ`, `compile`, `clean`, `esl`, `find`, `find:ТЕКСТ`, `land`, `flow`, `navmesh`, `height[:МИР]`, `lod`, `regions[:МИР[/РЕГИОН[/номер вкладки]]]`, `batch` or `batch:N` with the action's number (the menu and `--tool`).
    fn open_tool(&mut self, t: &str) {
        let Some(s) = &self.s else { return };
        match t.split_once(':').map_or((t, ""), |(a, b)| (a, b)) {
            ("clean", _) => self.clean = Some(CleanWin::new(s)),
            ("validate", _) => self.check = Some(CheckWin::new(s, self.generation)),
            ("archive", _) => match s.needed_files() {
                Ok(n) => self.archive = Some(ArchiveWin::new(n)),
                Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
            },
            ("scripts", _) => self.papyrus.get_or_insert_with(|| Papyrus::new(s)).open_manager(),
            ("voice", id) => {
                if let Some(g) = u32::from_str_radix(id, 16).ok().map(GlobalId) {
                    self.talk.get_or_insert_with(TalkWin::default).record_first(s, g);
                }
            }
            ("source", name) => self.source = Some(name.to_string()),
            ("compile", _) => self.papyrus.get_or_insert_with(|| Papyrus::new(s)).open_pick(),
            ("esl", _) => self.esl = Some(EslWin::new(s)),
            ("find", text) => {
                let mut w = FinderWin::new(text);
                if !text.is_empty() {
                    w.search(s, self.generation);
                }
                self.finder = Some(w);
            }
            ("batch", n) => {
                // Opened again, it keeps what was chosen.
                let w = self.batch.get_or_insert_with(BatchWin::default);
                if let Ok(n) = n.parse() {
                    w.choose(n);
                }
            }
            ("land", _) => self.render.set_land_mode(true, None),
            ("navmesh", _) => self.render.set_nav_mode(true, None),
            // A switch of the Render Window by its English name, as `show:Distant LOD`.
            ("show", label) => self.render.flip(label),
            ("flow", _) => {
                self.render.set_land_mode(true, None);
                self.render.set_flow_mode(true);
            }
            // Closed, it keeps the map that is not saved.
            ("lod", _) => self.lod.get_or_insert_with(|| LodWin::new(self.st.lod.clone())).open = true,
            ("dialogue", at) => {
                let Some(s) = &mut self.s else { return };
                self.talk.get_or_insert_with(TalkWin::default).go(s, at);
            }
            ("story", text) => {
                self.open_story(None);
                if let (Some(s), Some(w)) = (&self.s, &mut self.story) {
                    w.search(s, text);
                }
            }
            // `FORMID/N` opens tab N and the properties of the first script, `FORMID/model` the Model Data dialog,
            // `FORMID/head` shows the head of an actor, `FORMID/effect` the dialog of the first effect.
            ("hover", id) => self.hover.fixed = u32::from_str_radix(id, 16).ok().map(GlobalId),
            ("form", id) => match u32::from_str_radix(id.split('/').next().unwrap_or(id), 16) {
                Ok(g) => {
                    self.open_form(GlobalId(g));
                    if let Some((_, tab)) = id.split_once('/')
                        && let Some(w) = self.forms.last_mut()
                    {
                        if tab == "head" {
                            w.view.portrait.head();
                            return;
                        }
                        if tab == "model" {
                            w.view.model = forms::first_model(w.form.sig);
                            return;
                        }
                        if tab == "effect" {
                            w.view.effect = Some(Box::new(w.form.clone()));
                            w.view.rows.insert("Effects", 0);
                            return;
                        }
                        // `2=Factions`: the dialog of the first faction, `3=Aliases:5` of the sixth alias.
                        let (tab, list) = tab.split_once('=').unwrap_or((tab, ""));
                        let (list, row) = list.split_once(':').unwrap_or((list, "0"));
                        let grids = [&crate::actor::FACTIONS, &crate::actor::PERKS, &crate::actor::SOUNDS, &crate::actor::ATTACKS, &crate::quest::ALIASES, &crate::perk::ENTRIES, &crate::effect_dialogs::DEBRIS_MODELS];
                        w.view.element = grids.iter().find(|l| l.name == list).map(|l| (l.name, Box::new(w.form.clone())));
                        // The dialogs a window opens itself: `0=scene action:3`.
                        let own = ["Package Location", "Package Target", "scene action", "scene phase", "Scene Data", "Actor Behavior", "Actor Flags"];
                        if let Some(name) = own.iter().find(|n| **n == list) {
                            w.view.element = Some((name, Box::new(w.form.clone())));
                        }
                        for name in ["Stages", crate::quest_tabs::SCENES, crate::quest_tabs::VIEWS, crate::conditions::ITEM, crate::conditions::PARAMETERS, crate::ref_pick::TITLE, crate::sky_knobs::IN_RENDER, crate::animation_pages::LIST] {
                            if name == list {
                                w.view.rows.insert(name, row.parse().unwrap_or(0));
                            }
                        }
                        if let Some((name, _)) = &w.view.element {
                            w.view.rows.insert(name, row.parse().unwrap_or(0));
                        }
                        if list == "Event Data" {
                            w.view.ask_events = true;
                        }
                        if list == "expression" {
                            w.view.portrait.figure.moves.express(row.parse().unwrap_or(0));
                        }
                        if list == "modifier" {
                            w.view.portrait.figure.moves.modify(row.parse().unwrap_or(0));
                        }
                        w.view.page = tab.parse().unwrap_or(0);
                        w.view.scripts.open_first();
                    }
                }
                Err(_) => self.ask = Some(Ask::Message(tl("Error").into(), format!("--tool {t}"))),
            },
            // A report by its name in the code, as `report:Locks`.
            ("report", name) => match Report::ALL.iter().find(|r| format!("{r:?}") == name) {
                Some(r) => self.report(*r),
                None => self.ask = Some(Ask::Message(tl("Error").into(), format!("--tool {t}"))),
            },
            ("about", _) => self.command_about(),
            ("preferences", _) => self.preferences = true,
            ("hotkeys", _) => self.hotkeys = true,
            ("launch", _) => self.ask = Some(Ask::Launch),
            ("regions", world) => self.regions.get_or_insert_with(|| RegionWin::new(world)).open = true,
            ("height", world) => self.height.get_or_insert_with(|| HeightWin::new(world)).open = true,
            _ => self.ask = Some(Ask::Message(tl("Error").into(), format!("--tool {t}\n\n{}", usage()))),
        }
    }

    fn command_about(&mut self) {
        let text = format!(
            "OpenCK {VERSION}\nSkyrim Special Edition / Anniversary Edition\n\n{}\n\n{}",
            if is_ru() {
                "Интерфейс построен на подходах MFR Construction Set (© 2026 aL, MIT)."
            } else {
                "The interface follows MFR Construction Set (© 2026 aL, MIT)."
            },
            if is_ru() {
                "Значки взяты из Creation Kit, принадлежат Bethesda Softworks / ZeniMax Media и используются на условиях добросовестного использования. OpenCK с ними не связан и ими не одобрен."
            } else {
                "The icons are from the Creation Kit, belong to Bethesda Softworks / ZeniMax Media and are used under fair use. OpenCK is not affiliated with or endorsed by them."
            }
        );
        self.ask = Some(Ask::Message(tl("About OpenCK").into(), text));
    }

    fn tool_act(&mut self, a: ToolAct) {
        let Some(s) = &mut self.s else { return };
        match a {
            ToolAct::Open(g) => self.open_form(g),
            ToolAct::Clean => {
                let Some(w) = &self.clean else { return };
                crash::crumb(&format!("clean {}", s.active_name()));
                match s.clean(w.report()) {
                    Ok(done) => {
                        self.status = format!(
                            "{}: {} {}, {} {}",
                            tl("Clean Plugin"),
                            tl("ITM removed"),
                            done.removed_itm,
                            tl("UDR fixed"),
                            done.fixed_udr
                        );
                        self.changed();
                        self.reload_forms();
                        if let Some(s) = &self.s {
                            self.clean = Some(CleanWin::new(s));
                        }
                    }
                    Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
                }
            }
            ToolAct::EslConvert => {
                if self.forms.iter().any(|w| w.form.is_changed()) {
                    self.ask = Some(Ask::Message("ESL".into(), tl("Apply or cancel the changes in form windows first").into()));
                    return;
                }
                crash::crumb(&format!("esl {}", s.active_name()));
                match s.esl_convert() {
                    Ok(moved) => {
                        // FormIDs may have changed: form windows and Use Info are closed rather than pointed elsewhere.
                        if !moved.is_empty() {
                            self.forms.clear();
                            self.uses.clear();
                        }
                        self.status = format!("ESL: {} {}", tl("forms renumbered"), moved.len());
                        self.changed();
                        self.reload_forms();
                        if let Some(s) = &self.s {
                            self.esl = Some(EslWin::new(s));
                        }
                    }
                    Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
                }
            }
        }
    }

    /// The world of the cell the Render Window shows.
    fn shown_world(&self) -> Option<GlobalId> {
        let cell = self.render.nav_cell()?;
        self.s.as_ref()?.world()?.cells.get(&cell)?.kind.world()
    }

    fn report(&mut self, what: Report) {
        if matches!(what, Report::Comments | Report::RenderFailures) {
            return self.file_report(what);
        }
        let (cell, chosen) = (self.render.nav_cell(), self.render.selected());
        let Some(s) = &mut self.s else { return };
        match s.report(what, cell, &chosen) {
            Ok(t) => match &mut self.report {
                Some(w) if w.what == what && w.open => w.refill(t, self.generation),
                _ => self.report = Some(ReportWin::new(what, commands::label(Cmd::Report(what)), t, self.generation)),
            },
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    fn report_windows(&mut self, ctx: &egui::Context) {
        if let Some(w) = &mut self.report {
            let act = w.show(ctx, self.generation);
            let what = w.what;
            if !w.open {
                self.report = None;
            }
            match act {
                None => {}
                Some(ReportAct::Open(g)) => self.act(Action::Open(g)),
                Some(ReportAct::View(g)) => self.act(Action::View(g)),
                Some(ReportAct::Again) => self.report(what),
                Some(ReportAct::Saved(p)) => self.status = format!("{}: {}", tl("Saved"), p.display()),
                Some(ReportAct::Failed(e)) => self.ask = Some(Ask::Message(tl("Error").into(), e)),
            }
        }
        if let (Some(w), Some(s)) = (&mut self.job, &mut self.s) {
            let act = w.show(ctx, s);
            if !w.open {
                self.job = None;
            }
            match act {
                None => {}
                Some(JobAct::Changed) => self.changed(),
                Some(JobAct::View(g)) => self.act(Action::View(g)),
            }
        }
    }

    fn tool_windows(&mut self, ctx: &egui::Context) {
        self.report_windows(ctx);
        let Some(s) = &self.s else { return };
        let mut acts = Vec::new();
        if let Some(w) = &mut self.clean {
            acts.extend(w.show(ctx, s));
            if !w.open {
                self.clean = None;
            }
        }
        if let Some(w) = &mut self.esl {
            acts.extend(w.show(ctx, s));
            if !w.open {
                self.esl = None;
            }
        }
        if let Some(w) = &mut self.finder {
            acts.extend(w.show(ctx, s, self.generation));
            if !w.open {
                self.finder = None;
            }
        }
        if let Some(w) = &mut self.check {
            acts.extend(w.show(ctx, s, self.generation));
            if !w.open {
                self.check = None;
            }
        }
        let mut packed = None;
        if let Some(w) = &mut self.archive {
            packed = w.show(ctx, s);
            if !w.open {
                self.archive = None;
            }
        }
        for a in acts {
            self.tool_act(a);
        }
        match packed {
            None => {}
            Some(ArchiveAsk::Message(t)) => self.ask = Some(Ask::Message(tl("Archive Browser").into(), t)),
            Some(ArchiveAsk::Done(w)) => {
                let list = w.iter().map(|w| format!("{} — {} {}, {:.1} MB", w.path.display(), tl("files"), w.files, w.bytes as f64 / 1e6));
                self.status = tl("Archives written").into();
                self.ask = Some(Ask::Message(tl("Archives written").into(), list.collect::<Vec<_>>().join("\n")));
                if let Some(s) = &mut self.s
                    && let Err(e) = s.reload_files()
                {
                    self.ask = Some(Ask::Message(tl("Error").into(), e.to_string()));
                }
            }
        }
    }

    /// The source of a script in the editor.
    fn edit_script(&mut self, ctx: &egui::Context, name: &str) {
        let Some(s) = &self.s else { return };
        crash::crumb(&format!("edit script {name}"));
        CodeWin::of(&mut self.code, s.script_desk(), ctx).open(ctx, name);
    }

    fn code_window(&mut self, ctx: &egui::Context) {
        if let Some(name) = script_editor::asked(ctx).or(self.source.take()) {
            self.edit_script(ctx, &name);
        }
        let Some(w) = &mut self.code else { return };
        let acts = w.show(ctx);
        if !w.open {
            self.code = None;
        }
        for CodeAct::Compile(name) in acts {
            let Some(s) = &self.s else { continue };
            if let Err(e) = self.papyrus.get_or_insert_with(|| Papyrus::new(s)).compile(ctx, s, vec![name]) {
                self.ask = Some(Ask::Message(tl("Script Editor").into(), e));
            }
        }
    }

    fn script_windows(&mut self, ctx: &egui::Context) {
        self.code_window(ctx);
        let (Some(s), Some(w)) = (&mut self.s, &mut self.papyrus) else { return };
        for a in w.show(ctx, s, self.generation) {
            let failed = match a {
                ScriptAct::Open(g) => {
                    self.open_form(g);
                    return;
                }
                ScriptAct::Edit(name) => {
                    CodeWin::of(&mut self.code, s.script_desk(), ctx).open(ctx, &name);
                    Ok(())
                }
                ScriptAct::Message(e) => Err(e),
                ScriptAct::Compile(names) => {
                    crash::crumb(&format!("compile {} scripts", names.len()));
                    w.compile(ctx, s, names)
                }
                ScriptAct::Reload => {
                    let r = s.reload_files().map_err(|e| e.to_string());
                    w.refresh(s);
                    for f in &mut self.forms {
                        let v = &mut f.view;
                        [&mut v.scripts, &mut v.fragment_scripts, &mut v.alias_scripts].into_iter().for_each(|x| x.compiled());
                    }
                    r
                }
            };
            if let Err(e) = failed {
                self.ask = Some(Ask::Message(tl("Papyrus Manager").into(), e));
            }
        }
        if w.closed() {
            self.papyrus = None;
        }
    }

    fn delete_duplicates(&mut self, cell: GlobalId) {
        let Some(s) = &mut self.s else { return };
        crash::crumb(&format!("delete duplicates in {cell}"));
        match s.delete_duplicates(cell) {
            Ok(found) => {
                let gone = found.iter().filter(|d| d.kept.is_none()).count();
                let mut text = format!("{}: {gone}\n", tl("References deleted"));
                for d in &found {
                    let what = match d.kept {
                        None => tl("deleted"),
                        Some(Kept::Named) => tl("stays, it has an editor ID"),
                        Some(Kept::Used) => tl("stays, it is used"),
                    };
                    let [x, y, z] = d.pos;
                    text += &format!("\n{}  {}  ({x:.0}, {y:.0}, {z:.0}): {what}", d.form, s.describe(d.base));
                }
                if gone > 0 {
                    self.forms.retain(|w| !found.iter().any(|d| d.kept.is_none() && d.form == w.form.form));
                    self.changed();
                    self.reload_forms();
                }
                self.ask = Some(Ask::Message(tl("Delete Duplicate References In Cell").into(), text));
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    /// The references a batch action is for: those selected in the Render Window, else the one chosen in Cell View.
    fn batch_window(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(w)) = (&mut self.s, &mut self.batch) else { return };
        let mut refs = if self.st.render { self.render.selected() } else { Vec::new() };
        if refs.is_empty() && self.st.cell_view {
            refs.extend(self.cells.objects());
        }
        let picking = (self.st.render && self.render.can_pick() && self.aiming.is_none()).then_some(self.render.picking.is_some());
        let asked = w.show(ctx, s, &refs, picking, self.generation);
        if !w.open {
            self.batch = None;
            if self.aiming.is_none() {
                self.render.picking = None;
            }
        }
        match asked {
            None => {}
            Some(BatchAsk::Pick(on)) => self.render.picking = on.then(Default::default),
            Some(BatchAsk::Do(target, action)) => {
                self.do_batch(&refs, target, &action);
            }
        }
    }

    fn do_batch(&mut self, refs: &[GlobalId], target: Option<GlobalId>, action: &BatchAction) {
        let Some(s) = &mut self.s else { return };
        crash::crumb(&format!("batch {action:?} on {}", refs.len()));
        match s.batch(refs, target, action) {
            Ok(report) => {
                self.status = format!("{}: {}", tl("References changed"), report.changed.len());
                if !report.skipped.is_empty() {
                    let lines = report.skipped.iter().map(|(g, why)| format!("{}: {why}", s.describe(*g)));
                    let text = format!("{}\n\n{}", tl("The action did not fit these references:"), lines.collect::<Vec<_>>().join("\n"));
                    self.ask = Some(Ask::Message(tl("Reference Batch Action").into(), text));
                }
                if !report.changed.is_empty() {
                    self.changed();
                    self.reload_forms();
                }
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Reference Batch Action").into(), e.to_string())),
        }
    }

    /// Choose Reference of Cell View's commands.
    fn linking_window(&mut self, ctx: &egui::Context) {
        let can_pick = self.st.render && self.render.can_pick();
        let (Some(s), Some(l)) = (&mut self.s, &mut self.linking) else { return };
        if self.aiming == Some(LINKING) {
            return;
        }
        l.view.refs.render = can_pick && self.aiming.is_none();
        let want = Want::new(crate::ref_pick::Kind::Any, &[Sig(*b"REFR"), Sig(*b"ACHR")]);
        let answer = crate::ref_pick::choose(ctx, s, &mut l.view, &want, &mut l.started);
        let look = l.view.refs.look.take();
        if let Some(want) = l.view.refs.asks().cloned() {
            self.aiming = Some(LINKING);
            self.render.picking = Some(want);
            self.dock.raise(ctx, &mut self.st.layout, "render");
        }
        if let Some(g) = look {
            self.act(Action::View(g));
        }
        if let Some(end) = answer {
            let l = self.linking.take().unwrap();
            if let Some(target) = end {
                self.do_batch(&l.refs, target, &l.what);
            }
        }
    }

    /// After an edit of whole cells: the windows are read again.
    fn delete_refs(&mut self, refs: &[GlobalId]) {
        let Some(s) = self.s.as_mut().filter(|_| !refs.is_empty()) else { return };
        let done = s.delete_refs(refs).map(|()| format!("{}: {}", tl("References deleted"), refs.len()));
        if done.is_ok() {
            self.forms.retain(|w| !refs.contains(&w.form.form));
        }
        self.cells_changed(done);
    }

    fn cells_changed(&mut self, done: Result<String, openck_session::Error>) {
        match done {
            Ok(text) => {
                self.changed();
                self.reload_forms();
                self.status = text;
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Cell View").into(), e.to_string())),
        }
    }

    /// File → Export: a text table, or a folder of texts where the user says.
    fn export(&mut self, what: Export) {
        let Some(s) = &self.s else { return };
        let label = commands::label(Cmd::Export(what));
        let dialog = rfd::FileDialog::new().set_title(tl(label)).set_directory(&s.game);
        let path = match what {
            Export::Texts(t) => dialog.pick_folder().filter(|p| {
                // The save dialog asks about an existing file itself, choosing a folder does not.
                let old = p.join(t.name()).exists() || p.join(format!("{} - Full Text.txt", t.name())).exists();
                let ask = || {
                    rfd::MessageDialog::new()
                        .set_title(tl(label))
                        .set_description(format!("{}: {}\n{}", tl("Already there"), t.name(), tl("Overwrite the files?")))
                        .set_buttons(rfd::MessageButtons::YesNo)
                        .show()
                };
                !old || ask() == rfd::MessageDialogResult::Yes
            }),
            _ => dialog.set_file_name(format!("{}.txt", label.replace('/', " "))).add_filter(tl("Text File (Tab Delimited)"), &["txt"]).save_file(),
        };
        let Some(path) = path else { return };
        match s.export(what, &path) {
            Ok(n) => {
                let unit = if matches!(what, Export::Texts(_)) { tl("files") } else { tl("lines") };
                self.status = format!("{}: {} ({unit} {n})", tl("Written"), path.display());
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    fn export_json(&mut self) {
        let Some(s) = &self.s else { return };
        let stem = s.active_name().rsplit_once('.').map_or(s.active_name(), |(a, _)| a).to_string();
        let Some(path) = rfd::FileDialog::new()
            .set_title(tl("Export to JSON"))
            .set_file_name(format!("{stem}.json"))
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        match s.export_json(&path) {
            Ok(r) => {
                let st = r.stats;
                self.status = format!("{}: {} ({} {}", tl("Written"), path.display(), st.records, tl("records"));
                if st.raw_bodies + st.raw_fields > 0 {
                    self.status += &format!(", {} {})", tl("as bytes"), st.raw_bodies + st.raw_fields);
                } else {
                    self.status.push(')');
                }
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
    }

    /// Start the game (SKSE if present) from its folder. ⚠ plugins.txt is not changed: the active plugin loads only if
    /// the game's load order has it on.
    fn run_game(&mut self, check: bool) {
        let Some(s) = &self.s else { return };
        if check && s.is_modified() {
            self.ask = Some(Ask::Launch);
            return;
        }
        let l = s.launch();
        crash::crumb(&format!("run {}", l.exe.display()));
        match std::process::Command::new(&l.exe).current_dir(&s.game).spawn() {
            Ok(_) => {
                self.status = format!("{}: {}", tl("Started"), l.exe.display());
                if l.enabled == Some(false) {
                    let text = format!("{} {} {}", s.active_name(), tl("is off in the game's load order (plugins.txt):"), tl("turn it on in the launcher or a mod manager"));
                    self.ask = Some(Ask::Message(tl("Run the game").into(), text));
                }
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), format!("{}: {e}", l.exe.display()))),
        }
    }

    /// Whether a command can be given now, and whether it is on if it is a switch.
    fn state(&self, c: Cmd) -> (bool, Option<bool>) {
        let loaded = self.s.is_some();
        match c {
            Cmd::Data | Cmd::Preferences | Cmd::Exit | Cmd::Hotkeys | Cmd::About | Cmd::Help | Cmd::ShowHide | Cmd::PickPrefs | Cmd::OpenWindows => (true, None),
            Cmd::Save => (self.s.as_ref().is_some_and(|s| s.is_modified() || s.unsaved_new), None),
            Cmd::Undo => (self.s.as_ref().is_some_and(|s| s.history.can_undo()), None),
            Cmd::Redo => (self.s.as_ref().is_some_and(|s| s.history.can_redo()), None),
            Cmd::Toolbar => (true, Some(self.st.toolbar)),
            Cmd::Statusbar => (true, Some(self.st.statusbar)),
            Cmd::FormModels => (true, Some(self.st.form_models)),
            Cmd::HoverModels => (true, Some(self.st.hover_models)),
            Cmd::Objects => (true, Some(self.st.objects)),
            Cmd::Cells => (true, Some(self.st.cell_view)),
            Cmd::Render => (true, Some(self.st.render)),
            Cmd::Preview => (true, Some(self.st.preview)),
            Cmd::Swap | Cmd::MoveCells | Cmd::Palette | Cmd::Lips => (loaded, None),
            Cmd::SceneInfo => (loaded && self.st.render && self.render.nav_cell().is_some() && matches!(self.renderer, Some(Ok(_))), None),
            Cmd::Warnings => (self.s.as_ref().is_some_and(|s| !s.warnings.is_empty()), None),
            Cmd::Export(_) | Cmd::Scripts | Cmd::CompileScripts | Cmd::Check | Cmd::Esl | Cmd::FindText | Cmd::Batch | Cmd::Regions | Cmd::Dialogue | Cmd::Lod | Cmd::Heightmap | Cmd::GameSettings | Cmd::Clean | Cmd::Json | Cmd::RunGame | Cmd::Type(_) => (loaded, None),
            Cmd::Report(Report::CellPlacements | Report::CellNavmeshes) => (loaded && self.render.nav_cell().is_some(), None),
            Cmd::Report(Report::ChosenPlacements) => (loaded && !self.render.selected().is_empty(), None),
            Cmd::Report(_) => (loaded, None),
            Cmd::Job(Job::FinalizeInteriors | Job::ForceAll | Job::Islands | Job::HeightsAll | Job::Tints | Job::Bounds | Job::Textures | Job::Normals) => (loaded, None),
            Cmd::Job(Job::HeightsCell) => (loaded && self.shown_world().is_some() && self.render.nav_cell().is_some(), None),
            Cmd::Job(_) => (loaded && self.shown_world().is_some(), None),
            Cmd::Archive => (loaded && !self.archive.as_ref().is_some_and(ArchiveWin::busy), None),
            Cmd::View(v) => {
                let (on, down) = self.render.state(v);
                (on && loaded && self.st.render && matches!(self.renderer, Some(Ok(_))), down)
            }
        }
    }

    /// Do what a menu item or a button asks for.
    fn command(&mut self, ctx: &egui::Context, c: Cmd) {
        match c {
            Cmd::Data => self.open_data(),
            Cmd::Save => {
                self.save_talk();
                if self.ask.is_none() {
                    self.save(false);
                }
            }
            Cmd::Preferences => self.preferences = true,
            Cmd::Check => self.open_tool("validate"),
            Cmd::Archive => self.open_tool("archive"),
            Cmd::Esl => self.open_tool("esl"),
            Cmd::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Cmd::Undo => self.undo(false),
            Cmd::Redo => self.undo(true),
            Cmd::FindText => self.open_tool("find"),
            Cmd::Hotkeys => self.hotkeys = true,
            Cmd::Batch => self.open_tool("batch"),
            Cmd::Heightmap => self.open_tool("height"),
            Cmd::Lod => self.open_tool("lod"),
            Cmd::Regions => self.open_tool("regions"),
            Cmd::Dialogue => self.open_tool("dialogue"),
            Cmd::Clean => self.open_tool("clean"),
            Cmd::Json => self.export_json(),
            Cmd::Export(e) => self.export(e),
            Cmd::Scripts => self.open_tool("scripts"),
            Cmd::CompileScripts => self.open_tool("compile"),
            Cmd::RunGame => self.run_game(true),
            Cmd::Toolbar | Cmd::Statusbar | Cmd::FormModels | Cmd::HoverModels | Cmd::Objects | Cmd::Cells | Cmd::Render | Cmd::Preview => {
                let st = &mut self.st;
                let on = match c {
                    Cmd::Toolbar => &mut st.toolbar,
                    Cmd::Statusbar => &mut st.statusbar,
                    Cmd::FormModels => &mut st.form_models,
                    Cmd::HoverModels => &mut st.hover_models,
                    Cmd::Objects => &mut st.objects,
                    Cmd::Cells => &mut st.cell_view,
                    Cmd::Render => &mut st.render,
                    _ => &mut st.preview,
                };
                *on = !*on;
                self.st.save();
            }
            Cmd::Warnings => {
                if let Some(s) = &self.s {
                    self.ask = Some(Ask::Message(tl("Warnings").into(), s.warnings.join("\n")));
                }
            }
            Cmd::GameSettings => {
                if let Some(g) = self.s.as_mut().and_then(|s| crate::batch::forms(s, &[Sig(*b"GMST")]).first().map(|x| x.0)) {
                    self.open_form(g);
                }
            }
            // These two have a window of their own, not a list.
            Cmd::Type(sig @ (IDLES | DEFAULTS)) => {
                let first = self.s.as_mut().and_then(|s| if sig == IDLES { crate::idle::first(s) } else { s.forms_of(Sig(sig)).first().copied() });
                if let Some(g) = first {
                    self.open_form(g);
                }
            }
            Cmd::Type(sig) => {
                self.st.objects = true;
                self.objects.choose(Sig(sig), None);
            }
            Cmd::Report(r) => self.report(r),
            Cmd::Job(j) => {
                let (world, cell) = (self.shown_world(), self.render.nav_cell());
                let Some(s) = &mut self.s else { return };
                match JobWin::new(s, j, world, cell) {
                    Ok(w) => self.job = Some(w),
                    Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
                }
            }
            Cmd::About => self.command_about(),
            Cmd::Help | Cmd::ShowHide | Cmd::PickPrefs | Cmd::OpenWindows | Cmd::Swap | Cmd::MoveCells | Cmd::Palette | Cmd::Lips | Cmd::SceneInfo => self.extra_command(ctx, c),
            Cmd::View(View::Make(what, shape)) if what.form().is_some() => {
                let (Some(s), Some(sig)) = (&mut self.s, what.form()) else { return };
                self.new_primitive = Some(NewPrimitive { what, shape, list: crate::batch::forms(s, &[sig]), form: None });
            }
            Cmd::View(v) => {
                let (Some(s), Some(Ok(r))) = (&mut self.s, &mut self.renderer) else { return };
                let out = self.render.run(v, ctx, s, r);
                self.render_done(ctx, out);
            }
        }
    }

    fn menu_items(&self, ui: &mut egui::Ui, items: &[Item], hit: &mut Option<Cmd>) {
        for i in items {
            match i {
                Item::Line => {
                    ui.separator();
                }
                Item::Sub(label, items) => {
                    ui.menu_button(tl(label), |ui| self.menu_items(ui, items, hit));
                }
                Item::Do(label, key, cmd) => {
                    let (on, down) = cmd.map_or((false, None), |c| self.state(c));
                    // What is undone or redone is told, as before.
                    let step = self.s.as_ref().and_then(|s| {
                        let (undo, redo) = s.history.labels();
                        match cmd {
                            Some(Cmd::Undo) => undo.first().map(|l| l.to_string()),
                            Some(Cmd::Redo) => redo.first().map(|l| l.to_string()),
                            _ => None,
                        }
                    });
                    let tick = if down == Some(true) { "✔ " } else { "" };
                    let text = format!("{tick}{} {}", tl(label), step.unwrap_or_default());
                    // The keys of the Render Window are as the user has them.
                    let own = cmd.map(|c| if let Cmd::View(v) = c { Act::View(v) } else { Act::Ask(c) });
                    let own = own.filter(|a| KEYS.iter().any(|k| k.act == *a)).map(|a| self.render.keys.text(a));
                    let r = ui.add_enabled(on, egui::Button::new(text.trim_end()).shortcut_text(own.as_deref().unwrap_or(key)));
                    if cmd.is_none() {
                        r.on_disabled_hover_text(tl("Not made yet"));
                    } else if r.clicked() {
                        *hit = *cmd;
                        ui.close_menu();
                    }
                }
            }
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        let mut hit = None;
        egui::menu::bar(ui, |ui| {
            for (name, items) in commands::MENU {
                ui.menu_button(tl(name), |ui| {
                    // A menu gets a part of the window's height by itself; the long ones need all of it.
                    ui.set_max_height(ui.ctx().screen_rect().height() - 50.0);
                    egui::ScrollArea::vertical().show(ui, |ui| self.menu_items(ui, items, &mut hit));
                });
            }
            ui.menu_button(tl("Extensions"), |ui| {
                self.menu_items(ui, commands::EXTENSIONS, &mut hit);
                ui.separator();
                self.own_settings(ui);
            });
        });
        if let Some(c) = hit {
            self.command(ui.ctx(), c);
        }
    }

    /// The settings the CK does not have.
    fn own_settings(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(tl("Layout of windows"), |ui| {
            for (ready, label) in dock::READY {
                if ui.button(tl(label)).clicked() {
                    self.st.layout = Layout::ready(ready);
                    (self.st.objects, self.st.cell_view, self.st.render) = (true, true, true);
                    self.dock.reset();
                    self.st.save();
                    ui.close_menu();
                }
            }
        })
        .response
        .on_hover_text(tl("Drag a window by its title and drop it on a target to dock it; Ctrl keeps it floating"));
        ui.separator();
        if ui.checkbox(&mut self.st.dark, tl("Dark theme")).changed() {
            ui.ctx().set_theme(if self.st.dark { egui::Theme::Dark } else { egui::Theme::Light });
            self.st.save();
        }
        let langs = self.s.as_ref().map(|s| (s.languages().to_vec(), s.language.clone()));
        if let Some((langs, cur)) = langs {
            ui.menu_button(tl("Language of strings"), |ui| {
                let mut pick = None;
                for l in &langs {
                    if ui.radio(*l == cur, l).clicked() {
                        pick = Some(l.clone());
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.other_lang).hint_text(tl("Other language")).desired_width(110.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if (ui.button("OK").clicked() || enter) && !self.other_lang.trim().is_empty() {
                        pick = Some(std::mem::take(&mut self.other_lang));
                    }
                });
                if let Some(l) = pick {
                    self.switch_strings(&l);
                    ui.close_menu();
                }
            });
        }
        ui.menu_button(tl("Language"), |ui| {
            for (ru, name) in [(false, "English"), (true, "Русский")] {
                if ui.radio(self.st.ru == ru, name).clicked() {
                    self.st.ru = ru;
                    set_ru(ru);
                    self.st.save();
                    ui.close_menu();
                }
            }
        });
    }

    /// The main toolbar. At its end is the time of day, which moves the sky of the Render Window.
    fn tool_bar(&mut self, ui: &mut egui::Ui) {
        let mut icons = std::mem::take(&mut self.icons);
        let hit = ui
            .horizontal_wrapped(|ui| {
                let hit = icons.bar(ui, Strip::Main, commands::MAIN, |c| self.state(c));
                ui.add_space(12.0);
                ui.label(tl("Time of day"));
                ui.add_space(6.0);
                // A quarter of an hour is the step of the CK's slider.
                ui.add(egui::Slider::new(&mut self.render.hour, 0.0..=24.0).step_by(0.25).show_value(false));
                ui.add_space(6.0);
                ui.add_sized([44.0, 18.0], egui::DragValue::new(&mut self.render.hour).range(0.0..=24.0).speed(0.05).max_decimals(2));
                hit
            })
            .inner;
        self.icons = icons;
        if let Some(c) = hit {
            self.command(ui.ctx(), c);
        }
    }

    fn primitive_dialog(&mut self, ctx: &egui::Context) {
        let (Some(mut n), Some(s)) = (self.new_primitive.take(), &mut self.s) else { return };
        let mut end = None;
        look::dialog(ctx, "new_primitive", tl("Select Form"), |ui| {
            if let Some(g) = crate::batch::form_combo(ui, "new_primitive_form", s, n.form, &n.list) {
                n.form = g;
            }
            look::buttons(ui, |ui| {
                if ui.add_enabled_ui(n.form.is_some(), |ui| look::push(ui, "OK")).inner.clicked() {
                    end = Some(true);
                }
                if look::push(ui, "Cancel").clicked() {
                    end = Some(false);
                }
            });
        });
        match (end, &mut self.renderer) {
            (Some(true), Some(Ok(r))) => {
                let out = self.render.make(n.what, n.shape, n.form, s, r);
                self.render_done(ctx, out);
            }
            (None, _) => self.new_primitive = Some(n),
            _ => {}
        }
    }

    /// The CK's window «Navmesh»: a toolbar of its own over the others. Closing it leaves the mode.
    fn navmesh_bar(&mut self, ctx: &egui::Context) {
        if !self.render.nav_mode() || !self.st.render || self.s.is_none() {
            return;
        }
        let mut icons = std::mem::take(&mut self.icons);
        let (mut open, mut hit) = (true, None);
        let area = ctx.available_rect();
        let at = self.st.nav_bar.map_or(egui::pos2((area.right() - 700.0).max(area.left()), area.top() + 28.0), |[x, y]| egui::pos2(x, y));
        let shown = dock::window(ctx, tl("Navmesh"))
            .id(egui::Id::new("navmesh_bar"))
            .open(&mut open)
            .default_pos(at)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.horizontal(|ui| hit = icons.bar(ui, Strip::Navmesh, commands::NAVMESH, |c| self.state(c)));
            });
        self.icons = icons;
        if let Some(w) = shown {
            let p = w.response.rect.min.round();
            self.st.nav_bar = Some([p.x, p.y]);
        }
        if let Some(c) = hit {
            self.command(ctx, c);
        }
        if !open {
            self.render.set_nav_mode(false, None);
            self.st.save();
        }
    }

    /// The CK's Preferences: of its pages there is only the part of «Movement» that works here.
    fn preferences_window(&mut self, ctx: &egui::Context) {
        let mut open = self.preferences;
        let mut changed = false;
        dock::window(ctx, tl("Preferences")).id(egui::Id::new("preferences")).default_pos(dock::middle(ctx)).open(&mut open).resizable(false).show(ctx, |ui| {
            ui.set_min_width(260.0);
            ui.label(RichText::new(tl("Movement")).strong());
            egui::Grid::new("movement").num_columns(2).show(ui, |ui| {
                let [grid, angle] = &mut self.st.snap;
                ui.label(tl("Snap to grid"));
                changed |= ui.add(egui::DragValue::new(grid).range(1.0..=4096.0)).changed();
                ui.end_row();
                ui.label(tl("Snap to angle"));
                changed |= ui.add(egui::DragValue::new(angle).range(1.0..=180.0).suffix("°")).changed();
                ui.end_row();
            });
        });
        if changed {
            self.set_snap();
        }
        if self.preferences && !open {
            self.st.save();
        }
        self.preferences = open;
    }

    fn hotkeys_window(&mut self, ctx: &egui::Context) {
        // The first key pressed after a click on a row, but not a modifier alone.
        if let Some(i) = self.new_key.filter(|_| self.hotkeys) {
            let pressed = ctx.input_mut(|input| {
                let at = input.events.iter().position(|e| matches!(e, egui::Event::Key { pressed: true, repeat: false, .. }))?;
                match input.events.remove(at) {
                    egui::Event::Key { key, physical_key, modifiers, .. } => Some(Chord::of(key, physical_key, modifiers)),
                    _ => None,
                }
            });
            if let Some(c) = pressed {
                self.new_key = None;
                if c.key != Key::Escape {
                    self.give_key(i, Some(c));
                }
            }
        }
        let (mut wait, mut clear, mut all) = (self.new_key, None, false);
        let mut open = self.hotkeys;
        dock::window(ctx, tl("Render Window Hotkeys")).id(egui::Id::new("hotkeys")).default_pos(dock::middle(ctx)).open(&mut open).default_size([440.0, 520.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                all = look::push(ui, "Reset all keys").clicked();
                let note = if self.key_note.is_empty() { tl("Click a key to change it, a right click takes it away") } else { &self.key_note };
                ui.label(note);
            });
            egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                let row = |ui: &mut egui::Ui, i: usize, key: &str, what: &str, own: bool, sense: egui::Sense| {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), sense);
                    let (p, v) = (ui.painter(), ui.visuals());
                    if i % 2 == 1 || resp.hovered() && sense != egui::Sense::hover() {
                        p.rect_filled(r.expand2(egui::vec2(4.0, 1.0)), 0.0, if resp.hovered() && sense != egui::Sense::hover() { v.widgets.hovered.weak_bg_fill } else { v.faint_bg_color });
                    }
                    for (x, text, color) in [(0.0, key, if own { v.hyperlink_color } else { v.text_color() }), (110.0, what, v.text_color())] {
                        p.text(r.left_center() + egui::vec2(x, 0.0), egui::Align2::LEFT_CENTER, text, egui::TextStyle::Body.resolve(ui.style()), color);
                    }
                    resp
                };
                ui.label(RichText::new(tl("Render Window")).strong());
                look::short_list(ui, 0.0, |ui| {
                    for (i, k) in KEYS.iter().enumerate() {
                        let now = self.st.keys.get(i);
                        let key = if wait == Some(i) { tl("press a key…").to_string() } else { now.map_or("—".into(), Chord::text) };
                        let resp = row(ui, i, &key, tl(k.label), now != Some(k.chord), egui::Sense::click());
                        if resp.clicked() {
                            wait = Some(i);
                        } else if resp.secondary_clicked() {
                            clear = Some(i);
                        }
                    }
                });
                for (heading, keys) in commands::HOTKEYS {
                    ui.add_space(8.0);
                    ui.label(RichText::new(tl(heading)).strong());
                    look::short_list(ui, 0.0, |ui| {
                        for (i, (key, what)) in keys.iter().enumerate() {
                            row(ui, i, key, tl(what), false, egui::Sense::hover());
                        }
                    });
                }
            });
        });
        self.hotkeys = open;
        self.new_key = wait.filter(|_| open);
        if let Some(i) = clear {
            self.give_key(i, None);
        }
        if all {
            self.st.keys = Default::default();
            self.key_note.clear();
            self.st.save();
            self.set_snap();
        }
    }

    /// Call an action of the Render Window by another key.
    fn give_key(&mut self, i: usize, c: Option<Chord>) {
        self.key_note = match self.st.keys.set(i, c) {
            Ok(None) => String::new(),
            Ok(Some(lost)) => format!("{}: {}", tl("Without a key now"), tl(lost)),
            Err(()) => format!("{} {}", c.map(Chord::text).unwrap_or_default(), tl("is taken by the program itself")),
        };
        self.st.save();
        self.render.keys = self.st.keys.clone();
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            match &self.s {
                Some(s) => {
                    let star = if s.is_modified() || s.unsaved_new { "*" } else { "" };
                    ui.label(RichText::new(format!("{}{star}", s.active_name())).strong());
                    ui.separator();
                    ui.label(format!("{}: {}", tl("Language of strings"), s.language));
                    ui.separator();
                    ui.label(format!("{}: {}", tl("Encoding"), s.encoding.name()));
                    ui.separator();
                }
                None if self.loading.is_some() => {
                    ui.spinner();
                }
                None => {}
            }
            ui.label(&self.status);
        });
    }

    fn form_windows(&mut self, ctx: &egui::Context) {
        self.icons.lend(ctx);
        let can_pick = self.st.render && self.render.can_pick();
        // The windows stay, as in the CK, and take nothing until the answer.
        let aims = self.aiming.is_some() && can_pick && self.render.picking.is_some() && !ctx.input(|i| i.key_pressed(Key::Escape));
        ctx.data_mut(|d| d.insert_temp(crate::look::aiming(), aims));
        if let Some(f) = self.aiming.filter(|_| !aims) {
            self.aiming = None;
            self.render.picking = None;
            if let Some(l) = self.linking.as_mut().filter(|_| f == LINKING) {
                l.view.refs.tell(None);
            }
            if let Some(w) = self.forms.iter_mut().find(|w| w.form.form == f) {
                w.view.refs.tell(None);
            }
            // The Esc of this frame is not for them.
            ctx.request_repaint();
            return;
        }
        let Some(s) = &mut self.s else { return };
        let mut apply: Option<(usize, bool)> = None;
        for (i, w) in self.forms.iter_mut().enumerate() {
            let mut title = format!("{}{}", s.describe(w.form.form), if w.form.is_changed() { " *" } else { "" });
            if forms::exact(w.form.sig, &w.view) {
                // The line over the fields is not in such a window.
                title = format!("{title} — {}{}", s.set.plugins[w.form.source].entry.name, if w.form.editable { String::new() } else { format!(" ({})", tl("read only")) });
            }
            let id = w.id();
            if !aims && dock::escape(ctx, id) {
                // As Cancel, but the key is easily pressed by mistake.
                if w.form.editable && (w.form.is_changed() || w.view.has_code()) {
                    self.ask = Some(Ask::CloseForm(w.form.form));
                } else {
                    w.open = false;
                }
            }
            let mut open = w.open;
            w.view.refs.render = can_pick;
            w.view.outdoors = self.st.render && self.render.outdoors();
            w.view.parts.generation = self.generation;
            let exact = forms::exact(w.form.sig, &w.view);
            let pane = if w.pane(&self.st) { crate::model_pane::WIDTH } else { 0.0 };
            let size = egui::Vec2::from(forms::size(w.form.sig)) + egui::vec2(pane, 0.0);
            let window = dock::window(ctx, title).id(id).open(&mut open);
            // A window of the CK's sizes is not stretched; it scrolls if the screen is smaller.
            let window = if exact {
                window.pad(egui::Margin::ZERO).fixed_size(size.min(ctx.screen_rect().size() - egui::vec2(24.0, 60.0)))
            } else {
                window.default_size(size.max(egui::vec2(700.0, 500.0))).resizable(true)
            };
            window
                .show(ctx, |ui| {
                    if aims {
                        ui.disable();
                    }
                    if pane > 0.0 {
                        egui::SidePanel::right(id.with("model")).exact_width(pane - 8.0).resizable(false).show_inside(ui, |ui| w.view.model_beside(ui, s, &w.form));
                    }
                    if exact {
                        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| forms::show(ui, s, &mut w.form, &mut w.view));
                        return;
                    }
                    ui.label(RichText::new(format!("{} — {}", w.form.sig, s.set.plugins[w.form.source].entry.name)).weak());
                    if !w.form.editable {
                        ui.colored_label(Color32::from_rgb(200, 120, 0), tl("Read only: the form is only in plugins after the active one"));
                    }
                    let bottom = 32.0;
                    egui::ScrollArea::both().max_height((ui.available_height() - bottom).max(80.0)).auto_shrink([false, true]).show(ui, |ui| {
                        ui.add_enabled_ui(w.form.editable, |ui| forms::show(ui, s, &mut w.form, &mut w.view));
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        let can = w.form.editable && w.form.is_changed();
                        // The code of fragments goes to the source first: that may change the form.
                        let code = w.form.editable && w.view.has_code();
                        for (push, on) in [(Push::Ok, true), (Push::Cancel, true), (Push::Apply, can || code)] {
                            let text = match push {
                                Push::Ok => "OK",
                                Push::Cancel => "Cancel",
                                _ => "Apply",
                            };
                            if ui.add_enabled(on, egui::Button::new(tl(text)).min_size(egui::vec2(75.0, 23.0))).clicked() {
                                w.view.press = Some(push);
                            }
                        }
                    });
                });
            if w.view.press == Some(Push::Ok)
                && !std::mem::take(&mut w.view.addon_sure)
                && let Some(text) = crate::knobs::addon_question(s, &w.form)
            {
                w.view.press = None;
                self.ask = Some(Ask::AddonIndex(w.form.form, text));
            }
            match w.view.press.take() {
                Some(Push::All) => w.view.all = true,
                Some(Push::Cancel) => open = false,
                Some(push) => {
                    let close = push == Push::Ok;
                    let code = w.form.editable && w.view.has_code();
                    if !code || w.view.write_code(s, &mut w.form) {
                        if w.form.editable && w.form.is_changed() {
                            apply = Some((i, close));
                        } else if close {
                            open = false;
                        }
                    }
                }
                None => {}
            }
            if !open {
                // A window with a list of forms asks, as in the CK; the others take Cancel for an answer.
                if w.asks() {
                    self.ask = Some(Ask::CloseForm(w.form.form));
                } else {
                    w.open = false;
                }
            }
        }
        if let Some((i, close)) = apply {
            let g = self.forms[i].form.form;
            crash::crumb(&format!("apply {g}"));
            if self.forms[i].form.is_changed() {
                crate::quest::settle_fills(&mut self.forms[i].form);
                if let Err(e) = crate::spell_effects::settle_cost(s, &mut self.forms[i].form) {
                    self.ask = Some(Ask::Message(tl("Error").into(), e.to_string()));
                }
            }
            match s.apply(&self.forms[i].form) {
                Ok(_) => {
                    match s.open_form(g) {
                        Ok(f) => self.forms[i].form = f,
                        Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
                    }
                    if close {
                        self.forms[i].open = false;
                    }
                    let placed = openck_session::is_placed(self.forms[i].form.sig);
                    self.changed();
                    // The door on the other side was written too.
                    if placed {
                        self.reload_forms();
                    }
                }
                Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
            }
        }
        self.switch_forms();
        // The order of idles was changed from a window.
        if self.forms.iter_mut().filter_map(|w| std::mem::take(&mut w.view.moved).then_some(())).count() > 0 {
            self.changed();
            self.reload_forms();
        }
        if let Some((f, want)) = self.forms.iter().filter(|_| !aims).find_map(|w| Some((w.form.form, w.view.refs.asks()?.clone()))) {
            self.aiming = Some(f);
            self.render.picking = Some(want);
            self.dock.raise(ctx, &mut self.st.layout, "render");
        }
        let look = self.forms.iter_mut().find_map(|w| w.view.refs.look.take());
        let arrival = self.forms.iter_mut().find_map(|w| w.view.reference.arrival.take());
        let hold = self.forms.iter_mut().find_map(|w| w.view.reference.hold.take());
        let said = self.forms.iter_mut().find_map(|w| w.view.talk.take());
        let next: Vec<GlobalId> = self.forms.iter_mut().filter_map(|w| w.view.open.take()).collect();
        let mut compile: Vec<String> = self.forms.iter_mut().filter_map(|w| w.view.compile.take()).collect();
        self.forms.iter_mut().for_each(|w| compile.append(&mut w.view.parts.compile));
        let outs: Vec<TalkOut> = self.forms.iter_mut().map(|w| std::mem::take(&mut w.view.parts.out)).collect();
        // Their screens are for the next pictures: egui keeps a texture it was given for good.
        self.screens.extend(self.forms.iter_mut().filter(|w| !w.open).flat_map(|w| [w.view.portrait.screen.take(), w.view.pane.screen.take()]).flatten());
        self.forms.retain(|w| w.open);
        if let Some(s) = self.s.as_ref().filter(|_| !compile.is_empty()) {
            let w = self.papyrus.get_or_insert_with(|| Papyrus::new(s));
            if let Err(e) = w.compile(ctx, s, compile) {
                self.ask = Some(Ask::Message(tl("Papyrus Manager").into(), e));
            }
        }
        next.into_iter().for_each(|g| self.open_form(g));
        if let (Some(npc), Some(s)) = (said, &mut self.s) {
            self.talk.get_or_insert_with(TalkWin::default).of_actor(s, npc);
            self.dock.raise(ctx, &mut self.st.layout, "dialogue");
        }
        outs.into_iter().for_each(|o| self.talk_done(o));
        if let Some(g) = look {
            self.act(Action::View(g));
        }
        if let (Some(g), Some(s)) = (arrival, &mut self.s) {
            self.st.render |= self.render.go_to_arrival(s, g);
        }
        if let (Some((g, how, of, on)), Some(s)) = (hold, &mut self.s) {
            match s.hold(g, how, of, on) {
                Ok(_) => {
                    self.changed();
                    self.reload_forms();
                }
                Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
            }
        }
    }

    /// Bring another form into a window with a list of its own. What was changed goes to the plugin first.
    fn switch_forms(&mut self) {
        let Some(s) = &mut self.s else { return };
        let Some((i, g)) = self.forms.iter_mut().enumerate().find_map(|(i, w)| Some((i, w.view.switch.take()?))) else { return };
        if self.forms.iter().any(|w| w.form.form == g) {
            return self.open_form(g);
        }
        let w = &mut self.forms[i];
        let mut wrote = false;
        if w.form.is_changed() {
            crate::quest::settle_fills(&mut w.form);
            if let Err(e) = crate::spell_effects::settle_cost(s, &mut w.form) {
                self.ask = Some(Ask::Message(tl("Error").into(), e.to_string()));
            }
        }
        let r = if w.form.editable && w.form.is_changed() { s.apply(&w.form).map(|x| wrote = x) } else { Ok(()) };
        match r.and_then(|_| s.open_form(g)) {
            Ok(form) => {
                let page = w.view.page;
                w.form = form;
                let was = std::mem::take(&mut w.view);
                w.view.page = page;
                self.screens.extend([was.portrait.screen, was.pane.screen].into_iter().flatten());
            }
            Err(e) => self.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
        }
        if wrote {
            self.changed();
        }
    }

    /// Draw the actors whose windows are open.
    fn portraits(&mut self, frame: &mut eframe::Frame) {
        let (Some(s), Some(Ok(r))) = (&mut self.s, &mut self.renderer) else { return };
        for w in self.forms.iter_mut().filter(|w| w.view.portrait.wanted()) {
            let p = &mut w.view.portrait;
            if p.screen.is_none() {
                p.screen = self.screens.pop().or_else(|| screen(r, frame).ok());
            }
            p.draw(s, r, &w.form, w.view.female, self.generation);
        }
        let panes = self.forms.iter_mut().map(|w| (&mut w.view.pane, Some(&w.form)));
        for (p, form) in panes.chain([(&mut self.hover.pane, None)]).filter(|p| p.0.wanted()) {
            if p.screen.is_none() {
                p.screen = self.screens.pop().or_else(|| screen(r, frame).ok());
            }
            p.draw(s, r, form, self.generation);
        }
    }

    /// The Model Data dialogs of the forms.
    fn model_windows(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let Some(s) = &mut self.s else { return };
        let mut n = 0;
        for w in &mut self.forms {
            let Some(mut m) = w.view.model.take() else { continue };
            // Everything is drawn anew each frame: the screens are kept by the count of dialogs, not by the form.
            let draw = match &mut self.renderer {
                Some(Ok(r)) => match self.screens.get_mut(n) {
                    Some(_) => Ok(r),
                    None => screen(r, frame).map(|t| {
                        self.screens.push(t);
                        r
                    }),
                },
                Some(Err(e)) => Err(e.clone()),
                // It was opened in this frame.
                None => Err(String::new()),
            };
            let open = match draw {
                Ok(r) => m.show(ctx, s, &mut w.form, &mut w.view, Ok((r, &mut self.screens[n]))),
                Err(e) => m.show(ctx, s, &mut w.form, &mut w.view, Err(&e)),
            };
            n += 1;
            if open {
                w.view.model = Some(m);
            }
        }
    }

    fn use_windows(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.s else { return };
        let mut open = None;
        for w in &mut self.uses {
            open = w.show(ctx, s).or(open);
        }
        self.uses.retain(|w| w.open);
        match open {
            Some(Pick::Form(g)) => self.open_form(g),
            Some(Pick::Cell(g)) => self.show_cell(g),
            None => {}
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(d) = &mut self.data {
            match d.show(ctx, self.s.as_mut()) {
                DataResult::Keep => {}
                DataResult::Cancel => self.data = None,
                DataResult::Open(opts) => {
                    self.data = None;
                    self.start(opts);
                }
            }
        }
        let Some(ask) = self.ask.take() else { return };
        let modal = |id: &str, title: &str, ui: &mut dyn FnMut(&mut egui::Ui)| look::dialog(ctx, id, title, ui);
        let mut keep = true;
        let mut then: Option<Then> = None;
        match &ask {
            Ask::Message(title, text) => modal("message", title.as_str(), &mut |ui| {
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| ui.label(text.as_str()));
                if look::buttons(ui, |ui| look::push(ui, "OK").clicked()) {
                    keep = false;
                }
            }),
            Ask::SaveErrors(lines) => modal("save_errors", tl("The check found errors"), &mut |ui| {
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for l in lines {
                        ui.label(l.as_str());
                    }
                });
                look::buttons(ui, |ui| {
                    if look::push(ui, "Save anyway").clicked() {
                        keep = false;
                        then = Some(Box::new(|a: &mut App| a.save(true)));
                    }
                    if look::push(ui, "Cancel").clicked() {
                        keep = false;
                    }
                });
            }),
            Ask::Launch => {
                let name = self.s.as_ref().map(|s| s.active_name().to_string()).unwrap_or_default();
                modal("launch", tl("Unsaved changes"), &mut |ui| {
                    ui.label(format!("{} {name}?", tl("Save changes to")));
                    look::buttons(ui, |ui| {
                        if look::push(ui, "Save").clicked() {
                            keep = false;
                            then = Some(Box::new(|a: &mut App| {
                                a.save(false);
                                if a.ask.is_none() {
                                    a.run_game(false);
                                }
                            }));
                        }
                        if look::push(ui, "Run without saving").clicked() {
                            keep = false;
                            then = Some(Box::new(|a: &mut App| a.run_game(false)));
                        }
                        if look::push(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Ask::AddonIndex(g, text) => {
                let g = *g;
                modal("addon index", tl("Addon Node Index"), &mut |ui| {
                    ui.label(tl(text));
                    look::buttons(ui, |ui| {
                        if look::push(ui, "Yes").clicked() {
                            keep = false;
                        }
                        if look::push(ui, "No").clicked() {
                            keep = false;
                            then = Some(Box::new(move |a: &mut App| {
                                a.forms.iter_mut().filter(|w| w.form.form == g).for_each(|w| (w.view.press, w.view.addon_sure) = (Some(Push::Ok), true));
                            }));
                        }
                    });
                });
            }
            Ask::CloseForm(g) => {
                let g = *g;
                let name = self.s.as_ref().map(|s| s.describe(g)).unwrap_or_default();
                modal("close form", tl("Unsaved changes"), &mut |ui| {
                    ui.label(format!("{} {name}?", tl("Save changes to")));
                    look::buttons(ui, |ui| {
                        if look::push(ui, "Save").clicked() {
                            keep = false;
                            then = Some(Box::new(move |a: &mut App| {
                                a.forms.iter_mut().filter(|w| w.form.form == g).for_each(|w| w.view.press = Some(Push::Ok));
                            }));
                        }
                        if look::push(ui, "Don't save").clicked() {
                            keep = false;
                            then = Some(Box::new(move |a: &mut App| {
                                a.forms.iter_mut().filter(|w| w.form.form == g).for_each(|w| w.open = false);
                            }));
                        }
                        if look::push(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Ask::Close => {
                let mut names: Vec<&str> = self.s.iter().filter(|s| s.is_modified()).map(|s| s.active_name()).collect();
                names.extend(self.code.iter().flat_map(|w| w.unsaved()));
                let name = names.join(", ");
                modal("close", tl("Unsaved changes"), &mut |ui| {
                    ui.label(format!("{} {name}?", tl("Save changes to")));
                    look::buttons(ui, |ui| {
                        if look::push(ui, "Save").clicked() {
                            keep = false;
                            then = Some(Box::new(|a: &mut App| {
                                a.save_heights();
                                a.save_region();
                                a.save_talk();
                                if a.ask.is_none() && a.s.as_ref().is_some_and(|s| s.is_modified()) {
                                    a.save(false);
                                }
                                // What was not written tells why in its own window.
                                let scripts = a.code.as_mut().is_none_or(CodeWin::save_all);
                                if a.ask.is_none() && scripts {
                                    a.may_close = true;
                                }
                            }));
                        }
                        if look::push(ui, "Don't save").clicked() {
                            keep = false;
                            then = Some(Box::new(|a: &mut App| a.may_close = true));
                        }
                        if look::push(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
                if !keep && then.is_some() {
                    let close = then.take().unwrap();
                    then = Some(Box::new(move |a: &mut App| {
                        close(a);
                        if a.may_close {
                            a.st.save();
                        }
                    }));
                }
            }
            Ask::DeleteDuplicates(g) => {
                let g = *g;
                let name = self.s.as_ref().map(|s| s.describe(g)).unwrap_or_default();
                modal("duplicates", tl("Delete Duplicate References In Cell"), &mut |ui| {
                    ui.label(name.as_str());
                    ui.label(tl("Delete the references that repeat others?"));
                    look::buttons(ui, |ui| {
                        if look::push(ui, "OK").clicked() {
                            keep = false;
                            then = Some(Box::new(move |a: &mut App| a.delete_duplicates(g)));
                        }
                        if look::push(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Ask::MoveRefs(places, cell) => {
                let (places, cell) = (places.clone(), *cell);
                modal("move_refs", tl("Render Window"), &mut |ui| {
                    ui.label(format!("{}: {}", tl("Move the copied references to the new place?"), places.len()));
                    look::buttons(ui, |ui| {
                        if look::push(ui, "OK").clicked() {
                            keep = false;
                            let places = places.clone();
                            then = Some(Box::new(move |a: &mut App| a.move_refs(&places, cell)));
                        }
                        if look::push(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Ask::DeleteTagged { refs, tagged } => {
                let (refs, tagged) = (refs.clone(), tagged.clone());
                let g = tagged[tagged.len() - 1];
                let of = |g: GlobalId| self.s.as_ref().map(|s| s.describe(g)).unwrap_or_default();
                let kind = self.s.as_ref().and_then(|s| s.loc_ref_type(g)).map(of).unwrap_or_default();
                modal("delete_tagged", tl("Delete"), &mut |ui| {
                    ui.label(of(g));
                    ui.label(format!("{}: {kind}", tl("Location Reference Type")));
                    ui.label(tl("Quests that look for it may stop working. Delete it anyway?"));
                    look::buttons(ui, |ui| {
                        let yes = look::push(ui, "Yes").clicked();
                        let all = tagged.len() > 1 && look::push(ui, "Yes to All").clicked();
                        let no = look::push(ui, "No").clicked();
                        if yes || all || no {
                            keep = false;
                            let (refs, tagged) = tagged_answer(&refs, &tagged, no, all);
                            then = Some(Box::new(move |a: &mut App| match tagged.is_empty() {
                                true => a.delete_refs(&refs),
                                false => a.ask = Some(Ask::DeleteTagged { refs, tagged }),
                            }));
                        }
                        if look::push(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            }
            Ask::Rename(g, name) => {
                let (g, mut text) = (*g, name.clone());
                modal("rename", tl("Rename"), &mut |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tl("Editor ID"));
                        ui.text_edit_singleline(&mut text).request_focus();
                    });
                    look::buttons(ui, |ui| {
                        let ok = !text.trim().is_empty();
                        let enter = ok && ui.input(|i| i.key_pressed(Key::Enter));
                        if ui.add_enabled_ui(ok, |ui| look::push(ui, "OK").clicked()).inner || enter {
                            keep = false;
                            let name = text.trim().to_string();
                            then = Some(Box::new(move |a: &mut App| {
                                let Some(s) = &mut a.s else { return };
                                let done = s.rename(g, &name).map(|()| s.describe(g));
                                a.cells_changed(done);
                            }));
                        }
                        if look::push(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
                if keep {
                    self.ask = Some(Ask::Rename(g, text));
                    return;
                }
            }
            Ask::NewForm(sig, edid) => {
                let mut text = edid.clone();
                let sig = *sig;
                modal("new_form", &format!("{} {sig}", tl("New form")), &mut |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tl("Editor ID"));
                        ui.text_edit_singleline(&mut text).request_focus();
                    });
                    ui.horizontal(|ui| {
                        let ok = !text.trim().is_empty();
                        if ui.add_enabled(ok, egui::Button::new(tl("Create"))).clicked() {
                            keep = false;
                            let edid = text.trim().to_string();
                            then = Some(Box::new(move |a: &mut App| {
                                let Some(s) = &mut a.s else { return };
                                match s.create(sig, &edid) {
                                    Ok(g) => {
                                        if sig.0 == *b"CELL" {
                                            a.cells.go_to(s, g);
                                        }
                                        a.changed();
                                        a.objects.selected = Some(g);
                                        a.open_form(g);
                                    }
                                    Err(e) => a.ask = Some(Ask::Message(tl("Error").into(), e.to_string())),
                                }
                            }));
                        }
                        if look::push(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
                if keep {
                    self.ask = Some(Ask::NewForm(sig, text));
                    return;
                }
            }
        }
        if keep {
            self.ask = Some(ask);
        }
        if let Some(f) = then {
            f(self);
            if self.may_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.ask.is_some() || ctx.wants_keyboard_input() {
            return;
        }
        let sc = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        if ctx.input_mut(|i| i.consume_shortcut(&sc(Key::S))) {
            self.save(false);
        }
        for (key, redo) in [(Key::Z, false), (Key::Y, true)] {
            if ctx.input_mut(|i| i.consume_shortcut(&sc(key))) {
                // The Heightmap Editor has a history of its own until its map is saved.
                if self.regions.as_mut().is_some_and(|w| w.open && w.hot && w.turn(redo)) {
                    continue;
                }
                match self.height.as_mut().filter(|h| h.open && h.hot) {
                    Some(h) => h.turn(redo),
                    None => self.undo(redo),
                }
            }
        }
    }

    /// `--screenshot`: once the data is in and the layout settled, take a picture of the window and exit.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.args.screenshot.clone() else { return };
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Err(e) = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8) {
                crash::log(&format!("screenshot {}: {e}", path.display()));
            }
            self.may_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let ready = self.loading.is_none() && (self.s.is_some() || self.data.is_some() || self.ask.is_some());
        let drawing = matches!(&self.renderer, Some(Ok(r)) if r.busy() || (self.st.render && self.render.busy())) || self.code.as_ref().is_some_and(CodeWin::checking);
        if ready {
            // Models and textures come from worker threads.
            self.settled = if drawing { 0 } else { self.settled + 1 };
        }
        if ready && self.settled > 8 && !self.shot_sent {
            self.shot_sent = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint();
    }
}

impl eframe::App for App {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.poll_loading();
        if self.loading.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let title = match &self.s {
            Some(s) => format!("OpenCK {VERSION} — {}{}", s.active_name(), if s.is_modified() || s.unsaved_new { " *" } else { "" }),
            None => format!("OpenCK {VERSION}"),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.may_close {
            if (self.s.as_ref().is_some_and(|s| s.is_modified()) || self.height.as_ref().is_some_and(|h| h.edited) || self.regions.as_ref().is_some_and(RegionWin::edited) || self.code.as_ref().is_some_and(CodeWin::edited)) && self.args.screenshot.is_none() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.ask = Some(Ask::Close);
            } else {
                let r = ctx.input(|i| i.viewport().inner_rect);
                if let Some(r) = r {
                    self.st.win_w = r.width();
                    self.st.win_h = r.height();
                }
                self.st.save();
            }
        }
        // An item waits until it can be chosen: the scene is still loading.
        if self.loading.is_none()
            && let Some(name) = self.items.last().cloned()
        {
            match commands::command_of(&name) {
                Some(c) if self.state(c).0 => {
                    self.items.pop();
                    self.command(ctx, c);
                }
                Some(_) => {}
                None => {
                    self.items.pop();
                    self.open_tool(&name);
                }
            }
            ctx.request_repaint();
        }
        self.shortcuts(ctx);
        egui::TopBottomPanel::top("menu").show(ctx, |ui| self.menu(ui));
        if self.st.toolbar {
            egui::TopBottomPanel::top("toolbar").show(ctx, |ui| self.tool_bar(ui));
        }
        if self.st.statusbar {
            egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.status_bar(ui));
        }
        let height = self.height.as_ref().is_some_and(|h| h.open);
        let regions = self.regions.as_ref().is_some_and(|w| w.open);
        let open = [("regions", regions), ("objects", self.st.objects), ("cells", self.st.cell_view), ("render", self.st.render), ("preview", self.st.preview), ("height", height)];
        let open: Vec<&str> = open.iter().filter(|w| w.1).map(|w| w.0).collect();
        self.dock.begin(ctx.available_rect(), &mut self.st.layout, &open);
        // Without a frame: it is drawn after the docked windows ([`App::clear_color`] is what is behind them).
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| match &self.s {
            Some(_) => {}
            None if self.loading.is_some() => {
                ui.centered_and_justified(|ui| ui.spinner());
            }
            None => {
                ui.centered_and_justified(|ui| ui.label(RichText::new(tl("No data loaded: File → Data…")).weak()));
            }
        });
        self.object_window(ctx);
        self.cell_window(ctx);
        self.poll_renderer(ctx, frame);
        self.render_window(ctx, frame);
        self.preview_window(ctx, frame);
        self.height_window(ctx);
        self.region_window(ctx);
        self.talk_window(ctx);
        self.story_window(ctx);
        self.lod_window(ctx);
        self.dock.finish(ctx, &mut self.st.layout);
        self.navmesh_bar(ctx);
        self.primitive_dialog(ctx);
        self.preferences_window(ctx);
        self.hotkeys_window(ctx);
        self.form_windows(ctx);
        if let Some(s) = self.s.as_ref().filter(|_| self.st.hover_models || self.hover.fixed.is_some()) {
            self.hover.show(ctx, s, self.objects.hovered);
        }
        self.portraits(frame);
        self.model_windows(ctx, frame);
        self.use_windows(ctx);
        self.tool_windows(ctx);
        self.script_windows(ctx);
        self.batch_window(ctx);
        self.linking_window(ctx);
        self.extra_windows(ctx);
        self.dialogs(ctx);
        self.screenshot(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args() {
        let a = Args::parse(
            ["--game", "D:/G", "--plugins", "Skyrim.esm, Update.esm", "--new", "T.esp", "--type", "WEAP", "--form", "0x00012EB7", "--cell", "1605E"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(a.plugins, ["Skyrim.esm", "Update.esm"]);
        assert_eq!(a.sig, Some(Sig(*b"WEAP")));
        assert_eq!(a.form, Some(GlobalId(0x12EB7)));
        assert_eq!(a.cell, Some(GlobalId(0x1605E)));
        assert!(matches!(a.active, Some(Active::New(ref n)) if n == "T.esp"));
        let preview = |t: &str| Args::parse(["--preview", t].into_iter().map(String::from)).map(|a| a.preview);
        assert_eq!(preview("0001414D").ok(), Some(Some((GlobalId(0x1414D), 0))));
        assert_eq!(preview("1414D/700").ok(), Some(Some((GlobalId(0x1414D), 700))));
        assert!(preview("1414D/x").is_err());
        assert!(Args::parse(["--type", "WEAPON"].into_iter().map(String::from)).is_err());
        assert!(Args::parse(["--bogus"].into_iter().map(String::from)).is_err());
    }
}
