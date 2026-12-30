//! Checking the scripts open in the editor, in a thread of its own: the sources of the parents and of everything a script
//! names are read there and kept. The same thread looks for the names to offer; the uses of a
//! name are looked for in another one: all the scripts of the game take seconds.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use eframe::egui;
use openck_session::ScriptDesk;
use openck_session::psc::{Analysis, Completion, Def, Library, Span, check, complete, line_col, references};

enum Ask {
    /// A script and its text now; the number tells the texts apart.
    Text { name: String, text: String, version: u64 },
    /// Forget what was read: files changed.
    Fresh,
    /// What suits a place (a byte) of the text of a script.
    Offers { name: String, text: String, at: u32 },
    /// Where a name is used.
    Uses(Def),
}

pub enum Told {
    Checked(Checked),
    Offers { name: String, found: Completion },
    Uses { def: Def, places: Vec<Place> },
}

/// A use of a name; the first of them is its definition.
pub struct Place {
    /// As the file is named.
    pub script: String,
    /// The place is in the text of the window, else in the file.
    pub open: bool,
    pub span: Span,
    pub line: u32,
    pub text: String,
}

/// The answer for one text.
pub struct Checked {
    pub name: String,
    pub version: u64,
    pub analysis: Analysis,
}

pub struct Checker {
    tx: Sender<Ask>,
    rx: Receiver<Told>,
}

impl Checker {
    pub fn new(desk: ScriptDesk, ctx: egui::Context) -> Checker {
        let (tx, asks) = channel();
        let (answers, rx) = channel();
        std::thread::spawn(move || work(&desk, &asks, &answers, &ctx));
        Checker { tx, rx }
    }

    /// The text goes to the thread in UTF-8: the places in the answer are then places in the text of the window.
    pub fn text(&self, name: &str, text: &str, version: u64) {
        let _ = self.tx.send(Ask::Text { name: name.to_ascii_lowercase(), text: text.into(), version });
    }

    pub fn fresh(&self) {
        let _ = self.tx.send(Ask::Fresh);
    }

    pub fn offers(&self, name: &str, text: &str, at: u32) {
        let _ = self.tx.send(Ask::Offers { name: name.to_ascii_lowercase(), text: text.into(), at });
    }

    pub fn uses(&self, def: &Def) {
        let _ = self.tx.send(Ask::Uses(def.clone()));
    }

    pub fn poll(&self) -> Option<Told> {
        self.rx.try_recv().ok()
    }
}

fn uses(lib: &Library, desk: &ScriptDesk, open: &HashSet<String>, def: &Def) -> Vec<Place> {
    let place = |(name, span): (String, Span)| {
        let src = lib.get(&name)?;
        let at = (span.from as usize).min(src.text.len());
        let from = src.text[..at].iter().rposition(|b| matches!(b, b'\n' | b'\r')).map_or(0, |i| i + 1);
        let to = src.text[at..].iter().position(|b| matches!(b, b'\n' | b'\r')).map_or(src.text.len(), |i| at + i);
        let script = src.path.file_stem()?.to_string_lossy().into_owned();
        Some(Place { script, open: open.contains(&name), span, line: line_col(&src.text, span.from).0, text: desk.decode(&src.text[from..to]).trim().into() })
    };
    references(lib, def).into_iter().filter_map(place).collect()
}

fn work(desk: &ScriptDesk, asks: &Receiver<Ask>, answers: &Sender<Told>, ctx: &egui::Context) {
    let mut lib = None;
    let mut open = HashSet::new();
    while let Ok(first) = asks.recv() {
        let mut now: Vec<(String, u64)> = Vec::new();
        let (mut offer, mut used) = (None, None);
        let mut next = Some(first);
        // Of several texts of one script only the last is worth checking.
        while let Some(a) = next {
            match a {
                Ask::Fresh => {
                    lib = None;
                    open.clear();
                }
                Ask::Offers { name, text, at } => offer = Some((name, text, at)),
                Ask::Uses(def) => used = Some(def),
                Ask::Text { name, text, version } => {
                    lib.get_or_insert_with(|| Library::new(&desk.folders)).set_text(&name, text.into_bytes());
                    open.insert(name.clone());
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
        if lib.is_none() && offer.is_none() && used.is_none() {
            continue;
        }
        let lib = &*lib.get_or_insert_with(|| Library::new(&desk.folders));
        // One waits for these with every letter.
        if let Some((name, text, at)) = offer {
            let found = complete(lib, &name, text.as_bytes(), at);
            if answers.send(Told::Offers { name, found }).is_err() {
                return;
            }
            ctx.request_repaint();
        }
        for (name, version) in now {
            let analysis = check(lib, &name);
            if answers.send(Told::Checked(Checked { name, version, analysis })).is_err() {
                return;
            }
            ctx.request_repaint();
        }
        if let Some(def) = used {
            let (lib, desk, open, answers, ctx) = (lib.snapshot(), desk.clone(), open.clone(), answers.clone(), ctx.clone());
            std::thread::spawn(move || {
                let places = uses(&lib, &desk, &open, &def);
                let _ = answers.send(Told::Uses { def, places });
                ctx.request_repaint();
            });
        }
    }
}
