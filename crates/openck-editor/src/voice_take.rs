//! Record Voice: a take of a response from a microphone or from a WAV file, which becomes the FUZ of the game
//! (docs/ck/dialogue.md#запись-голоса).

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use eframe::egui::{self, RichText};
use openck_session::{Pcm, VoiceLine, VoiceMade, VoiceMaker};

use crate::i18n::tl;
use crate::microphone::{Recorder, devices};
use crate::{dock, look, sound};

type Answer = Result<VoiceMade, String>;

pub struct TakeWin {
    pub open: bool,
    /// Whose voice it is and where the file goes.
    pub line: VoiceLine,
    maker: VoiceMaker,
    devices: Vec<String>,
    device: Option<usize>,
    recorder: Option<Recorder>,
    take: Option<Pcm>,
    trim: bool,
    lips: bool,
    /// The file is being made.
    work: Option<Receiver<Answer>>,
    /// What went wrong, or what to know.
    note: Option<String>,
}

impl TakeWin {
    pub fn new(line: VoiceLine, maker: VoiceMaker) -> TakeWin {
        TakeWin { open: true, line, lips: maker.has_lips(), maker, devices: devices(), device: None, recorder: None, take: None, trim: true, work: None, note: None }
    }

    /// The take as it will be written.
    fn ready(&self) -> Option<Pcm> {
        self.take.as_ref().map(|t| if self.trim { t.trimmed() } else { t.clone() })
    }

    fn stop(&mut self) {
        let Some(r) = self.recorder.take() else { return };
        let (take, error) = r.finish();
        self.note = error;
        if take.samples.is_empty() {
            return;
        }
        // Windows gives zeros in place of the sound when the microphone is closed to programs.
        if self.note.is_none() && take.peak() == 0.0 {
            self.note = Some(tl("Only silence was recorded: is the microphone on, and is it allowed in the privacy settings of Windows?").into());
        }
        self.take = Some(take);
    }

    fn import(&mut self) {
        let Some(f) = rfd::FileDialog::new().set_title(tl("Import WAV…")).add_filter("WAV", &["wav"]).pick_file() else { return };
        self.read(&f);
    }

    fn read(&mut self, f: &std::path::Path) {
        let r = std::fs::read(f).map_err(|e| e.to_string()).and_then(|b| Pcm::from_wav(&b).map_err(|e| e.to_string()));
        match r {
            Ok(p) if !p.samples.is_empty() => (self.take, self.note) = (Some(p), None),
            Ok(_) => self.note = Some(format!("{}: {}", f.display(), tl("There is no sound"))),
            Err(e) => self.note = Some(format!("{}: {e}", f.display())),
        }
    }

    fn save(&mut self, ctx: &egui::Context) {
        let Some(take) = self.ready() else { return };
        let (tx, rx) = channel();
        let (maker, line, lips, ctx) = (self.maker.clone(), self.line.clone(), self.lips, ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(maker.make(&take, &line.text, &line.file, lips).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        (self.work, self.note) = (Some(rx), None);
    }

    /// The answer of the thread that makes the file.
    fn poll(&mut self) -> Option<VoiceMade> {
        let r = match self.work.as_ref()?.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(tl("Error").to_string()),
        };
        self.work = None;
        match r {
            Ok(m) => {
                // The window stays if there is something to tell.
                match m.no_lips.as_ref().filter(|_| self.lips) {
                    Some(why) => self.note = Some(format!("{}: {why}", tl("The file is saved, but the lips will not move"))),
                    None => self.open = false,
                }
                Some(m)
            }
            Err(e) => {
                self.note = Some(e);
                None
            }
        }
    }

    /// The file that was written, once.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<VoiceMade> {
        let made = self.poll();
        if self.recorder.as_ref().is_some_and(Recorder::over) {
            self.stop();
        }
        let mut open = self.open;
        let mut close = false;
        dock::window(ctx, tl("Record Voice")).id(egui::Id::new("voice_take")).open(&mut open).default_size([460.0, 260.0]).resizable(true).show(ctx, |ui| {
            let (recording, busy) = (self.recorder.is_some(), self.work.is_some());
            ui.label(RichText::new(format!("{} · {}", self.line.number, self.line.voice)).strong());
            ui.add(egui::Label::new(RichText::new(&self.line.text).size(16.0)).wrap());
            let file = std::path::Path::new(&self.line.file).with_extension("fuz");
            ui.add(egui::Label::new(RichText::new(file.display().to_string()).weak()).truncate());
            ui.separator();
            ui.add_enabled_ui(!recording && !busy, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tl("Microphone"));
                    let of = |d: Option<usize>| d.and_then(|i| self.devices.get(i)).map_or(tl("The one chosen in Windows"), |n| n);
                    let mut chosen = self.device;
                    egui::ComboBox::from_id_salt("microphone").width(260.0).selected_text(of(chosen)).show_ui(ui, |ui| {
                        for d in std::iter::once(None).chain((0..self.devices.len()).map(Some)) {
                            ui.selectable_value(&mut chosen, d, of(d));
                        }
                    });
                    self.device = chosen;
                });
            });
            ui.horizontal(|ui| {
                if recording {
                    if ui.button(format!("⏹ {}", tl("Stop"))).clicked() {
                        self.stop();
                    }
                } else if ui.add_enabled(!busy && !self.devices.is_empty(), egui::Button::new(format!("⏺ {}", tl("Record")))).on_disabled_hover_text(tl("There is no microphone")).clicked() {
                    sound::stop();
                    self.note = None;
                    self.recorder = Some(Recorder::start(self.device));
                }
                let there = self.take.is_some() && !recording;
                if ui.add_enabled(there, egui::Button::new(format!("▶ {}", tl("Play")))).clicked()
                    && let Some(t) = self.ready()
                    && !sound::play_wav(t.to_wav())
                {
                    self.note = Some(tl("Windows does not play the file").into());
                }
                if ui.add_enabled(there, egui::Button::new(tl("Stop playing"))).clicked() {
                    sound::stop();
                }
                if ui.add_enabled(!recording && !busy, egui::Button::new(tl("Import WAV…"))).clicked() {
                    self.import();
                }
            });
            if let Some(r) = &self.recorder {
                let (seconds, level) = r.level();
                ui.add(egui::ProgressBar::new(level).text(format!("{seconds:.1} {}", tl("s"))));
                ctx.request_repaint_after(Duration::from_millis(50));
            } else if let Some(t) = self.ready() {
                ui.label(format!("{}: {:.1} {}   {}: {:.0} %", tl("Length"), t.seconds(), tl("s"), tl("Loudness"), t.peak() * 100.0));
            }
            ui.add_enabled_ui(!busy, |ui| {
                ui.checkbox(&mut self.trim, tl("Cut the silence at the ends"));
                let has = self.maker.has_lips();
                ui.add_enabled(has, egui::Checkbox::new(&mut self.lips, tl("Move the lips"))).on_disabled_hover_text(tl("LipGenerator of the Creation Kit is not found"));
            });
            if let Some(n) = &self.note {
                ui.add(egui::Label::new(RichText::new(n).color(ui.visuals().warn_fg_color)).wrap());
            }
            look::buttons(ui, |ui| {
                if busy {
                    ui.spinner();
                }
                if look::push_if(ui, self.take.is_some() && !recording && !busy, "Save").clicked() {
                    self.save(ctx);
                }
                close = look::push(ui, "Cancel").clicked();
            });
        });
        self.open &= open && !close;
        if !self.open {
            sound::stop();
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_game::{folder, game};

    #[test]
    fn a_take_from_a_file() {
        let s = game("take", vec![]);
        let line = VoiceLine { voice: "Man".into(), number: 1, text: "Hi".into(), file: "Data\\sound\\voice\\t.esp\\man\\a_1.wav".into(), there: false };
        let mut w = TakeWin::new(line, s.voice_maker());
        assert!(!w.lips && w.ready().is_none());
        let at = folder("take").join("a.wav");
        w.read(&at);
        assert!(w.note.take().is_some() && w.take.is_none());
        let mut samples = vec![0i16; 8000];
        samples.extend([9000; 800]);
        std::fs::write(&at, Pcm { rate: 8000, samples }.to_wav()).unwrap();
        w.read(&at);
        assert_eq!((w.note.is_none(), w.ready().unwrap().samples.len()), (true, 1600));
        w.trim = false;
        assert_eq!(w.ready().unwrap().samples.len(), 8800);
        // There are no tools in this game: the window tells it and stays.
        let ctx = egui::Context::default();
        w.save(&ctx);
        while w.work.is_some() {
            assert_eq!(w.poll(), None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(w.open && w.note.is_some());
        std::fs::remove_dir_all(folder("take")).ok();
    }
}
