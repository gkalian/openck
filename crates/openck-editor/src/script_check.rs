//! Checking the scripts open in the editor, in a thread of its own: the sources of the parents and of everything a script
//! names are read there and kept.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use eframe::egui;
use openck_session::psc::{Analysis, Library, check};

enum Ask {
    /// A script and its text now; the number tells the texts apart.
    Text { name: String, text: String, version: u64 },
    /// Forget what was read: files changed.
    Fresh,
}

/// The answer for one text.
pub struct Checked {
    pub name: String,
    pub version: u64,
    pub analysis: Analysis,
}

pub struct Checker {
    tx: Sender<Ask>,
    rx: Receiver<Checked>,
}

impl Checker {
    pub fn new(folders: Vec<PathBuf>, ctx: egui::Context) -> Checker {
        let (tx, asks) = channel();
        let (answers, rx) = channel();
        std::thread::spawn(move || work(&folders, &asks, &answers, &ctx));
        Checker { tx, rx }
    }

    /// The text goes to the thread in UTF-8: the places in the answer are then places in the text of the window.
    pub fn text(&self, name: &str, text: &str, version: u64) {
        let _ = self.tx.send(Ask::Text { name: name.to_ascii_lowercase(), text: text.into(), version });
    }

    pub fn fresh(&self) {
        let _ = self.tx.send(Ask::Fresh);
    }

    pub fn poll(&self) -> Option<Checked> {
        self.rx.try_recv().ok()
    }
}

fn work(folders: &[PathBuf], asks: &Receiver<Ask>, answers: &Sender<Checked>, ctx: &egui::Context) {
    let mut lib = None;
    while let Ok(first) = asks.recv() {
        let mut now: Vec<(String, u64)> = Vec::new();
        let mut next = Some(first);
        // Of several texts of one script only the last is worth checking.
        while let Some(a) = next {
            match a {
                Ask::Fresh => lib = None,
                Ask::Text { name, text, version } => {
                    lib.get_or_insert_with(|| Library::new(folders)).set_text(&name, text.into_bytes());
                    now.retain(|n| n.0 != name);
                    now.push((name, version));
                }
            }
            next = match asks.try_recv() {
                Ok(a) => Some(a),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            };
        }
        let Some(lib) = &lib else { continue };
        for (name, version) in now {
            let analysis = check(lib, &name);
            if answers.send(Checked { name, version, analysis }).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    }
}
