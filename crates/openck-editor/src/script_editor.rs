//! The editor of Papyrus sources: tabs of scripts, colours, errors as one types, going to a definition, search, saving
//! and compiling (docs/ck/papyrus-manager.md#редактор-скриптов).

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::{self, Align, Color32, FontId, Key, Modifiers, Rect, RichText, Stroke, Ui, pos2, vec2};
use openck_session::psc::{Analysis, Paint, Span, paint};
use openck_session::{ScriptDesk, ScriptText, Written};

use crate::i18n::tl;
use crate::script_check::Checker;
use crate::{dock, look};

/// The text is checked when nothing was typed for so long.
const PAUSE: Duration = Duration::from_millis(300);
/// How often the files are looked at: another program may change them.
const LOOK: Duration = Duration::from_secs(2);

/// What the window asks the app to do.
pub enum CodeAct {
    Compile(String),
}

/// Another window asks to open the source of a script.
pub fn ask_open(ctx: &egui::Context, script: &str) {
    ctx.data_mut(|d| d.insert_temp(wanted(), script.to_string()));
}

/// The script asked for, once.
pub fn asked(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp(wanted()))
}

fn wanted() -> egui::Id {
    egui::Id::new("the source of a script to open")
}

/// An open script.
struct Doc {
    file: ScriptText,
    text: String,
    /// Grows with every change of the text.
    version: u64,
    typed: Instant,
    /// The version the thread was given.
    sent: Option<u64>,
    /// The answer and the version it is about.
    found: Option<(u64, Analysis)>,
    /// The coloured text of a version, for the light or the dark theme, with or without its errors.
    job: Option<((u64, bool, bool), LayoutJob)>,
    /// Where to put the cursor: characters from the start.
    jump: Option<(usize, usize)>,
    cursor: usize,
}

impl Doc {
    fn new(file: ScriptText) -> Doc {
        Doc { text: file.text.clone(), file, version: 0, typed: Instant::now() - PAUSE, sent: None, found: None, job: None, jump: None, cursor: 0 }
    }

    fn edited(&self) -> bool {
        self.text != self.file.text
    }

    fn touched(&mut self) {
        self.version += 1;
        self.typed = Instant::now();
    }

    /// Take the text of the file anew.
    fn reread(&mut self, desk: &ScriptDesk) -> Result<(), String> {
        let file = desk.read(&self.file.path).map_err(|e| e.to_string())?;
        if file.text != self.text {
            self.text.clone_from(&file.text);
            self.touched();
        }
        self.file = file;
        Ok(())
    }

    /// What was found, if the text is still the same.
    fn analysis(&self) -> Option<&Analysis> {
        self.found.as_ref().filter(|f| f.0 == self.version).map(|f| &f.1)
    }
}

enum Ask {
    /// Close the tab without saving?
    Tab(usize),
    /// Close the window without saving?
    All,
    /// The file was changed by another program; then compile.
    Changed(usize, bool),
    Message(String),
}

pub struct CodeWin {
    pub open: bool,
    desk: ScriptDesk,
    checker: Checker,
    docs: Vec<Doc>,
    cur: usize,
    ask: Option<Ask>,
    find: String,
    /// The search field is to take the keyboard.
    find_focus: bool,
    /// Where one came from by going to a definition.
    back: Vec<(String, usize)>,
    looked: Instant,
}

impl CodeWin {
    pub fn new(desk: ScriptDesk, ctx: &egui::Context) -> CodeWin {
        let checker = Checker::new(desk.folders.clone(), ctx.clone());
        CodeWin { open: true, desk, checker, docs: Vec::new(), cur: 0, ask: None, find: String::new(), find_focus: false, back: Vec::new(), looked: Instant::now() }
    }

    /// The window of this game: another game takes its place, unless something there is not saved.
    pub fn of<'a>(w: &'a mut Option<CodeWin>, desk: ScriptDesk, ctx: &egui::Context) -> &'a mut CodeWin {
        w.take_if(|w| w.desk.folders != desk.folders && !w.edited());
        w.get_or_insert_with(|| CodeWin::new(desk, ctx))
    }

    pub fn edited(&self) -> bool {
        self.docs.iter().any(Doc::edited)
    }

    /// The errors on the screen are not those of the text yet.
    pub fn checking(&self) -> bool {
        self.docs.iter().any(|d| d.analysis().is_none())
    }

    /// The names of the scripts that are not saved.
    pub fn unsaved(&self) -> Vec<&str> {
        self.docs.iter().filter(|d| d.edited()).map(|d| &d.file.name[..]).collect()
    }

    /// Show the source of a script.
    pub fn open(&mut self, ctx: &egui::Context, script: &str) {
        self.open = true;
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, window_id()));
        if let Err(e) = self.turn(script) {
            self.ask = Some(Ask::Message(e));
        }
    }

    fn turn(&mut self, script: &str) -> Result<(), String> {
        self.cur = match self.docs.iter().position(|d| d.file.name.eq_ignore_ascii_case(script)) {
            Some(i) => i,
            None => {
                self.docs.push(Doc::new(self.desk.open(script).map_err(|e| e.to_string())?));
                self.docs.len() - 1
            }
        };
        Ok(())
    }

    /// Write one script. `false`: it is not written, and a question or a message tells why.
    fn save(&mut self, i: usize, force: bool, compile: bool) -> bool {
        let d = &mut self.docs[i];
        if !d.edited() && !force {
            return true;
        }
        match self.desk.save(&mut d.file, &d.text, force) {
            Ok(Written::Done) => true,
            Ok(Written::Changed) => {
                self.ask = Some(Ask::Changed(i, compile));
                false
            }
            Err(e) => {
                self.ask = Some(Ask::Message(e.to_string()));
                false
            }
        }
    }

    /// Write everything; `false` if something was not written.
    pub fn save_all(&mut self) -> bool {
        (0..self.docs.len()).all(|i| self.save(i, false, false))
    }

    fn close_tab(&mut self, i: usize) {
        self.docs.remove(i);
        if self.cur > i || self.cur == self.docs.len() {
            self.cur = self.cur.saturating_sub(1);
        }
        self.recheck();
        self.open &= !self.docs.is_empty();
    }

    /// Files changed: read them again where nothing was typed, and check everything anew.
    pub fn files_changed(&mut self) {
        for d in self.docs.iter_mut().filter(|d| !d.edited() && d.file.stale()) {
            // It is gone: the text stays, and saving makes the file again.
            let _ = d.reread(&self.desk);
        }
        self.recheck();
    }

    fn recheck(&mut self) {
        self.checker.fresh();
        self.docs.iter_mut().for_each(|d| d.sent = None);
    }

    /// Give the thread what was typed, and take its answers.
    fn check(&mut self, ctx: &egui::Context) {
        for d in &mut self.docs {
            if d.sent == Some(d.version) {
                continue;
            }
            let quiet = d.typed.elapsed();
            if quiet >= PAUSE {
                self.checker.text(&d.file.name, &d.text, d.version);
                d.sent = Some(d.version);
            } else {
                ctx.request_repaint_after(PAUSE - quiet);
            }
        }
        while let Some(a) = self.checker.poll() {
            if let Some(d) = self.docs.iter_mut().find(|d| d.file.name.eq_ignore_ascii_case(&a.name)) {
                d.found = Some((a.version, a.analysis));
                d.job = None;
            }
        }
    }

    /// Go to the definition of the name at the cursor.
    fn definition(&mut self) {
        let d = &self.docs[self.cur];
        let at = byte_at(&d.text, d.cursor) as u32;
        let Some(def) = d.analysis().and_then(|a| a.definition(at)).cloned() else { return };
        let word = word_at(&d.text, at as usize).to_string();
        let from = (d.file.name.clone(), d.cursor);
        if let Err(e) = self.turn(&def.script) {
            self.ask = Some(Ask::Message(e));
            return;
        }
        self.back.push(from);
        let d = &mut self.docs[self.cur];
        d.jump = Some(chars(&d.text, declared(d, def.span, &word)));
    }

    fn go_back(&mut self) {
        if let Some((name, at)) = self.back.pop()
            && self.turn(&name).is_ok()
        {
            self.docs[self.cur].jump = Some((at, at));
        }
    }

    fn search(&mut self, up: bool) {
        let d = &mut self.docs[self.cur];
        if let Some((a, b)) = find(&d.text, &self.find, d.cursor, up) {
            d.jump = Some((a, b));
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<CodeAct> {
        let mut acts = Vec::new();
        if self.looked.elapsed() > LOOK {
            self.looked = Instant::now();
            if self.docs.iter().any(|d| !d.edited() && d.file.stale()) {
                self.files_changed();
            }
        }
        ctx.request_repaint_after(LOOK);
        self.check(ctx);
        let mut open = true;
        if !self.docs.is_empty() {
            let window = dock::window(ctx, tl("Script Editor")).id(window_id()).open(&mut open).default_size([820.0, 600.0]).resizable(true);
            window.show(ctx, |ui| self.body(ui, &mut acts));
        }
        if !open {
            if self.edited() {
                self.ask = Some(Ask::All);
            } else {
                self.open = false;
            }
        }
        self.question(ctx, &mut acts);
        self.open &= !self.docs.is_empty() || self.ask.is_some();
        acts
    }

    fn question(&mut self, ctx: &egui::Context, acts: &mut Vec<CodeAct>) {
        let Some(ask) = self.ask.take() else { return };
        let (text, buttons): (String, &[&'static str]) = match &ask {
            Ask::Message(e) => (e.clone(), &["OK"]),
            Ask::Tab(i) => (format!("{} {}?", tl("Save changes to"), self.docs[*i].file.name), &["Save", "Don't save", "Cancel"]),
            Ask::All => (format!("{} {}?", tl("Save changes to"), self.unsaved().join(", ")), &["Save", "Don't save", "Cancel"]),
            Ask::Changed(i, _) => (format!("{}: {}", self.docs[*i].file.name, tl("another program changed the file")), &["Overwrite", "Read the file", "Cancel"]),
        };
        let mut hit = None;
        let shut = look::dialog_of(ctx, "script editor question", tl("Script Editor"), None, |ui| {
            ui.label(&text);
            look::buttons(ui, |ui| {
                for (k, b) in buttons.iter().enumerate() {
                    if look::push(ui, b).clicked() {
                        hit = Some(k);
                    }
                }
            });
        });
        match (ask, hit) {
            (ask, None) if !shut => self.ask = Some(ask),
            (Ask::Tab(i), Some(0)) if self.save(i, false, false) => self.close_tab(i),
            (Ask::Tab(i), Some(1)) => self.close_tab(i),
            (Ask::All, Some(0)) if self.save_all() => self.open = false,
            (Ask::All, Some(1)) => {
                self.docs.clear();
                self.open = false;
            }
            (Ask::Changed(i, compile), Some(0)) => {
                if self.save(i, true, false) && compile {
                    acts.push(CodeAct::Compile(self.docs[i].file.name.clone()));
                }
            }
            (Ask::Changed(i, _), Some(1)) => {
                if let Err(e) = self.docs[i].reread(&self.desk) {
                    self.ask = Some(Ask::Message(e));
                }
            }
            _ => {}
        }
    }

    fn body(&mut self, ui: &mut Ui, acts: &mut Vec<CodeAct>) {
        let edit = ui.id().with("source");
        let find = ui.id().with("find");
        let typing = ui.memory(|m| m.focused()).is_some_and(|f| f == find || self.docs.iter().any(|d| f == edit.with(&d.file.name)));
        let key = |m: Modifiers, k: Key| typing && ui.input_mut(|i| i.consume_key(m, k));
        let mut save = key(Modifiers::COMMAND, Key::S);
        let mut define = key(Modifiers::NONE, Key::F12);
        let mut back = key(Modifiers::ALT, Key::ArrowLeft);
        // The one with Shift first: the other would take it too.
        let mut up = key(Modifiers::SHIFT, Key::F3);
        let mut down = key(Modifiers::NONE, Key::F3);
        self.find_focus |= key(Modifiers::COMMAND, Key::F);
        let mut compile = key(Modifiers::NONE, Key::F7);

        let names: Vec<String> = self.docs.iter().map(|d| format!("{}{}", d.file.name, if d.edited() { " *" } else { "" })).collect();
        look::tab_row(ui, &names, &mut self.cur);
        let mut shut = false;
        let free = self.docs[self.cur].file.locked.is_none();
        ui.horizontal(|ui| {
            save |= ui.add_enabled(self.docs[self.cur].edited() && free, egui::Button::new(tl("Save"))).on_hover_text("Ctrl+S").clicked();
            compile |= ui.button(tl("Compile")).on_hover_text(format!("F7. {}", tl("The source is saved first"))).clicked();
            define |= ui.button(tl("Go to the definition")).on_hover_text(tl("F12 or Ctrl and a click on a name")).clicked();
            back |= ui.add_enabled(!self.back.is_empty(), egui::Button::new("⏴")).on_hover_text(format!("{} (Alt+←)", tl("Back"))).clicked();
            shut = ui.button(tl("Close the script")).clicked();
            ui.separator();
            let r = ui.add(egui::TextEdit::singleline(&mut self.find).id(find).hint_text(tl("Find")).desired_width(160.0));
            if std::mem::take(&mut self.find_focus) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                down = true;
            }
            up |= ui.button("⏶").on_hover_text("Shift+F3").clicked();
            down |= ui.button("⏷").on_hover_text("F3").clicked();
        });
        egui::TopBottomPanel::bottom("script_problems").resizable(true).default_height(110.0).show_inside(ui, |ui| self.problems(ui));
        let mut click = false;
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(ui.visuals().extreme_bg_color)).show_inside(ui, |ui| click = source(ui, &mut self.docs[self.cur], edit));
        if up || down {
            self.search(up);
        }
        if define || click {
            self.definition();
        } else if back {
            self.go_back();
        }
        if save || compile {
            let i = self.cur;
            if self.save(i, false, compile) && compile {
                acts.push(CodeAct::Compile(self.docs[i].file.name.clone()));
            }
        }
        if shut {
            match self.docs[self.cur].edited() {
                true => self.ask = Some(Ask::Tab(self.cur)),
                false => self.close_tab(self.cur),
            }
        }
    }

    /// The place of the cursor and the errors; a click goes to the place of one.
    fn problems(&mut self, ui: &mut Ui) {
        let d = &mut self.docs[self.cur];
        let (line, col) = line_col(&d.text, d.cursor);
        let errors = d.analysis().map(|a| &a.errors[..]);
        ui.horizontal(|ui| {
            ui.label(format!("{} {line}, {} {col}", tl("Line"), tl("column")));
            match errors {
                None => ui.label(RichText::new(tl("being checked…")).weak()),
                Some(e) => ui.label(format!("{}: {}   {}: {}", tl("Errors"), e.iter().filter(|e| !e.warning).count(), tl("Warnings"), e.iter().filter(|e| e.warning).count())),
            };
            if let Some(why) = &d.file.locked {
                ui.colored_label(ui.visuals().warn_fg_color, why);
            }
        });
        let errors = errors.unwrap_or_default();
        let h = ui.text_style_height(&egui::TextStyle::Body);
        let mut jump = None;
        look::list(ui, 0.0);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, errors.len(), |ui, range| {
            for e in &errors[range] {
                let (a, b) = chars(&d.text, e.span);
                let (line, col) = line_col(&d.text, a);
                let color = if e.warning { ui.visuals().warn_fg_color } else { ui.visuals().error_fg_color };
                if ui.selectable_label(false, RichText::new(format!("({line},{col}): {}", e.text)).color(color)).clicked() {
                    jump = Some((a, b));
                }
            }
        });
        d.jump = jump.or(d.jump);
    }
}

fn window_id() -> egui::Id {
    egui::Id::new("script_editor")
}

/// Where the name `word` declared at `span` is in the text of the window. The thread knows a script by its text here or, if
/// it was not open, by its file, where the places are others.
fn declared(d: &Doc, span: Span, word: &str) -> Span {
    let here = |at: usize| Span { from: at as u32, to: (at + (span.to - span.from) as usize) as u32 };
    let is = |s: &Span| d.text.get(s.from as usize..s.to as usize).is_some_and(|t| t.eq_ignore_ascii_case(word));
    let in_file = here(d.file.place(span.from as usize));
    if is(&in_file) || !is(&span) { in_file } else { span }
}

/// The text with its numbers of lines. `true`: a name was clicked with Ctrl.
fn source(ui: &mut Ui, d: &mut Doc, id: egui::Id) -> bool {
    let id = id.with(&d.file.name);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let row = ui.fonts(|f| f.row_height(&font));
    let digit = ui.fonts(|f| f.glyph_width(&font, '0'));
    let lines = d.text.bytes().filter(|b| *b == b'\n').count() + 1;
    let gutter = (lines.to_string().len().max(3) as f32 * digit + 12.0).ceil();
    let view = ui.available_size();
    let dark = ui.visuals().dark_mode;
    let mut hit = false;
    // The list of the scripts has a place of its own to scroll for each.
    egui::ScrollArea::both().id_salt(id).auto_shrink(false).show(ui, |ui| {
        let key = (d.version, dark, d.analysis().is_some());
        if d.job.as_ref().is_none_or(|j| j.0 != key) {
            d.job = Some((key, coloured(&d.text, d.analysis(), &font, dark, ui.visuals().error_fg_color, ui.visuals().warn_fg_color)));
        }
        let ready = d.job.as_ref().map(|j| j.1.clone()).unwrap_or_default();
        let mut layouter = |ui: &Ui, text: &str, _: f32| -> Arc<egui::Galley> {
            // A letter was just typed: its colours come at once, the errors after the check.
            let job = if text == ready.text { ready.clone() } else { coloured(text, None, &font, dark, Color32::RED, Color32::RED) };
            ui.fonts(|f| f.layout_job(job))
        };
        let typed = ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.any());
        let mut fixed = &d.text[..];
        let locked = d.file.locked.is_some();
        let margin = egui::Margin { left: gutter as i8 + 4, right: 4, top: 2, bottom: 2 };
        let rows = ((view.y - 4.0) / row).floor().max(1.0) as usize;
        let mut out = if locked {
            egui::TextEdit::multiline(&mut fixed).id(id).code_editor().frame(false).margin(margin).desired_rows(rows).desired_width(view.x).layouter(&mut layouter).show(ui)
        } else {
            egui::TextEdit::multiline(&mut d.text).id(id).code_editor().frame(false).margin(margin).desired_rows(rows).desired_width(view.x).layouter(&mut layouter).show(ui)
        };
        if out.response.changed() {
            d.touched();
        }
        if let Some(c) = out.cursor_range {
            d.cursor = c.primary.ccursor.index;
        }
        if typed && out.response.changed() {
            let more = indent(&d.text, d.cursor);
            if !more.is_empty() {
                d.text.insert_str(byte_at(&d.text, d.cursor), &more);
                d.cursor += more.chars().count();
                out.state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(d.cursor))));
                out.state.clone().store(ui.ctx(), id);
                ui.ctx().request_repaint();
            }
        }
        hit = out.response.clicked() && ui.input(|i| i.modifiers.command);
        if let Some((a, b)) = d.jump.take() {
            d.cursor = b;
            out.state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
            out.state.clone().store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
            let at = out.galley.pos_from_ccursor(CCursor::new(a)).translate(out.galley_pos.to_vec2());
            // With room for the numbers of lines.
            ui.scroll_to_rect(at.expand2(vec2(gutter + 8.0, 0.0)), Some(Align::Center));
            ui.ctx().request_repaint();
        }
        numbers(ui, &out.galley, out.galley_pos.y, gutter, digit, &font);
    });
    hit
}

/// The numbers of lines at the left edge of what is seen: they stay there when the text goes sideways.
fn numbers(ui: &Ui, galley: &egui::Galley, top: f32, width: f32, digit: f32, font: &FontId) {
    let clip = ui.clip_rect();
    let strip = Rect::from_min_max(clip.min, pos2(clip.left() + width, clip.bottom()));
    let p = ui.painter();
    p.rect_filled(strip, 0.0, ui.visuals().panel_fill);
    p.vline(strip.right(), strip.y_range(), ui.visuals().widgets.noninteractive.bg_stroke);
    let ink = ui.visuals().weak_text_color();
    // Lines are not wrapped: a row is a line.
    let first = galley.rows.partition_point(|r| r.rect.bottom() + top < clip.top());
    for (i, r) in galley.rows.iter().enumerate().skip(first).take_while(|(_, r)| r.rect.top() + top < clip.bottom()) {
        let n = (i + 1).to_string();
        let x = strip.right() - 6.0 - n.len() as f32 * digit;
        p.text(pos2(x, r.rect.top() + top), egui::Align2::LEFT_TOP, n, font.clone(), ink);
    }
}

/// The text with its colours; errors are underlined.
fn coloured(text: &str, found: Option<&Analysis>, font: &FontId, dark: bool, error: Color32, warning: Color32) -> LayoutJob {
    let ink = if dark { Color32::from_gray(212) } else { Color32::from_gray(20) };
    let of = |p: Paint| match (p, dark) {
        (Paint::Keyword, true) => Color32::from_rgb(86, 156, 214),
        (Paint::Keyword, false) => Color32::from_rgb(0, 0, 200),
        (Paint::Number, true) => Color32::from_rgb(181, 206, 168),
        (Paint::Number, false) => Color32::from_rgb(9, 110, 80),
        (Paint::Str, true) => Color32::from_rgb(206, 145, 120),
        (Paint::Str, false) => Color32::from_rgb(163, 21, 21),
        (Paint::Doc | Paint::Comment, true) => Color32::from_rgb(106, 153, 85),
        (Paint::Doc | Paint::Comment, false) => Color32::from_rgb(0, 120, 0),
    };
    let whole = |s: Span| (floor(text, s.from as usize), floor(text, s.to as usize));
    let colours: Vec<(usize, usize, Color32)> = paint(text.as_bytes()).into_iter().map(|(s, p)| (whole(s).0, whole(s).1, of(p))).collect();
    let lines: Vec<(usize, usize, Color32)> = found
        .into_iter()
        .flat_map(|a| &a.errors)
        .map(|e| {
            let (a, b) = whole(e.span);
            // An error of no length is shown on the letter it stands at.
            let next = text[a..].chars().next().map_or(a, |c| a + c.len_utf8());
            (a, b.max(next), if e.warning { warning } else { error })
        })
        .collect();
    let mut cuts: Vec<usize> = colours.iter().chain(&lines).flat_map(|x| [x.0, x.1]).chain([0, text.len()]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut job = LayoutJob { text: text.into(), ..Default::default() };
    job.wrap.max_width = f32::INFINITY;
    let mut k = 0;
    for w in cuts.windows(2) {
        while colours.get(k).is_some_and(|c| c.1 <= w[0]) {
            k += 1;
        }
        let color = colours.get(k).filter(|c| c.0 <= w[0]).map_or(ink, |c| c.2);
        let under = lines.iter().find(|l| l.0 <= w[0] && w[0] < l.1).map_or(Stroke::NONE, |l| Stroke::new(1.5_f32, l.2));
        let format = TextFormat { underline: under, ..TextFormat::simple(font.clone(), color) };
        job.sections.push(egui::text::LayoutSection { leading_space: 0.0, byte_range: w[0]..w[1], format });
    }
    if job.sections.is_empty() {
        // An empty text still has the height of a line.
        job.sections.push(egui::text::LayoutSection { leading_space: 0.0, byte_range: 0..0, format: TextFormat::simple(font.clone(), ink) });
    }
    job
}

/// The start of the letter a byte belongs to.
fn floor(text: &str, at: usize) -> usize {
    let mut i = at.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The name a byte is in or at the end of.
fn word_at(text: &str, at: usize) -> &str {
    let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let from = text[..at].rfind(|c| !name(c)).map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
    let to = text[at..].find(|c| !name(c)).map_or(text.len(), |i| at + i);
    &text[from..to]
}

fn byte_at(text: &str, char: usize) -> usize {
    text.char_indices().nth(char).map_or(text.len(), |c| c.0)
}

/// Bytes to characters.
fn chars(text: &str, s: Span) -> (usize, usize) {
    let a = floor(text, s.from as usize);
    let b = floor(text, s.to as usize).max(a);
    let n = text[..a].chars().count();
    (n, n + text[a..b].chars().count())
}

/// The line and the column of a character, from one.
fn line_col(text: &str, char: usize) -> (usize, usize) {
    let before = &text[..byte_at(text, char)];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (before.matches('\n').count() + 1, before[start..].chars().count() + 1)
}

/// The indent of the line above, for a new one.
fn indent(text: &str, char: usize) -> String {
    let before = &text[..byte_at(text, char)];
    let Some(line) = before.strip_suffix('\n').map(|b| b.rsplit('\n').next().unwrap_or("")) else { return String::new() };
    line.chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// The next place of the words after the cursor (or before it), round the end; case of Latin letters does not matter.
fn find(text: &str, what: &str, cursor: usize, up: bool) -> Option<(usize, usize)> {
    if what.is_empty() {
        return None;
    }
    // The same letters: only ASCII changes its case, the lengths stay.
    let (low, word) = (text.to_ascii_lowercase(), what.to_ascii_lowercase());
    let at = byte_at(text, cursor);
    let found = if up {
        // The cursor stands at the end of what was found before.
        let before = if low[..at].ends_with(&word) { at - word.len() } else { at };
        low[..before].rfind(&word).or_else(|| low.rfind(&word))
    } else {
        low[at..].find(&word).map(|i| at + i).or_else(|| low.find(&word))
    }?;
    Some(chars(text, Span { from: found as u32, to: (found + word.len()) as u32 }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{folder, game};

    #[test]
    fn places_in_the_text() {
        let t = "\tInt \u{417}a\nb";
        assert_eq!((line_col(t, 6), line_col(t, 8), line_col(t, 99)), ((1, 7), (2, 1), (2, 2)));
        assert_eq!(chars(t, Span { from: 5, to: 8 }), (5, 7));
        assert_eq!((word_at(t, 3), word_at(t, 7), word_at("", 0)), ("Int", "a", ""));
        assert_eq!((indent("  \tx\n", 5), indent("x\n", 2), indent("  x", 3)), ("  \t".into(), String::new(), String::new()));
        // Down, round the end, and up from what was found.
        let t = "one Two \u{417} ONE";
        assert_eq!((find(t, "one", 0, false), find(t, "one", 3, false), find(t, "one", 13, false)), (Some((0, 3)), Some((10, 13)), Some((0, 3))));
        assert_eq!((find(t, "one", 13, true), find(t, "one", 3, true), find(t, "no", 0, false), find(t, "", 0, true)), (Some((0, 3)), Some((10, 13)), None, None));
    }

    #[test]
    fn errors_are_underlined() {
        let t = "int \u{417} = 1 ; x";
        let bad = |from, to| Analysis { errors: vec![openck_session::psc::Error { kind: openck_session::psc::Kind::Other, span: Span { from, to }, text: String::new(), warning: false }], references: Vec::new() };
        let font = FontId::monospace(12.0);
        for (from, to) in [(4, 6), (5, 5), (0, 14), (14, 14), (99, 100)] {
            let job = coloured(t, Some(&bad(from, to)), &font, true, Color32::RED, Color32::YELLOW);
            // The pieces cover the text one after another.
            let mut at = 0;
            for s in &job.sections {
                assert_eq!(s.byte_range.start, at);
                assert!(t.get(s.byte_range.clone()).is_some());
                at = s.byte_range.end;
            }
            assert_eq!(at, t.len());
            assert_eq!(job.sections.iter().any(|s| s.format.underline != Stroke::NONE), from < 14, "{from}");
        }
        assert_eq!(coloured("", None, &font, false, Color32::RED, Color32::RED).sections.len(), 1);
    }

    /// Frames of the window until the texts are checked.
    fn settle(w: &mut CodeWin, ctx: &egui::Context) {
        let from = Instant::now();
        while w.docs.iter().any(|d| d.analysis().is_none()) {
            assert!(from.elapsed() < Duration::from_secs(20));
            let _ = ctx.run(Default::default(), |ctx| drop(w.show(ctx)));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Two scripts, one with letters of a code page: errors, going to a definition and back, saving, a change from outside.
    #[test]
    fn a_script_is_edited() {
        let s = game("code", vec![]);
        let at = folder("code").join("Data").join("Source").join("Scripts");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("Base.psc"), b"Scriptname Base\r\n; \xE9\xE9 Count\r\nint Property Count Auto\r\n").unwrap();
        std::fs::write(at.join("Child.psc"), "Scriptname Child extends Base\r\nint Function F()\r\n\treturn Count\r\nEndFunction\r\n").unwrap();
        let ctx = egui::Context::default();
        let mut w = CodeWin::new(s.script_desk(), &ctx);
        w.open(&ctx, "child");
        settle(&mut w, &ctx);
        assert_eq!((w.docs[0].analysis().unwrap().errors.len(), w.edited()), (0, false));
        w.docs[0].cursor = w.docs[0].text.find("Count").unwrap() + 2;
        w.definition();
        assert_eq!((w.cur, &w.docs[1].file.name[..]), (1, "Base"));
        let (a, b) = w.docs[1].jump.unwrap();
        assert_eq!(line_col(&w.docs[1].text, a), (3, 14));
        assert_eq!(b - a, 5);
        w.go_back();
        assert_eq!(w.cur, 0);

        // The property goes from the other tab, which is not saved.
        w.docs[1].text = "Scriptname Base\n".into();
        w.docs[1].touched();
        w.files_changed();
        w.docs[0].touched();
        settle(&mut w, &ctx);
        assert_eq!(w.docs[0].analysis().unwrap().errors.len(), 1);
        assert_eq!(w.unsaved(), ["Base"]);
        std::fs::write(at.join("Base.psc"), "Scriptname Base Hidden\r\n").unwrap();
        assert!(!w.save_all() && matches!(w.ask, Some(Ask::Changed(1, false))));
        assert!(w.save(1, true, false) && !w.edited());
        assert_eq!(std::fs::read_to_string(at.join("Base.psc")).unwrap(), "Scriptname Base\r\n");
        w.close_tab(0);
        assert_eq!((w.cur, w.open), (0, true));
        w.close_tab(0);
        assert!(!w.open);
        w.ask = None;
        w.open(&ctx, "Nobody");
        assert!(matches!(w.ask, Some(Ask::Message(_))));
        std::fs::remove_dir_all(folder("code")).ok();
    }
}
