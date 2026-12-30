//! Scripts of import folders with a cache.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::psc::ast::Script;
use crate::psc::{Error, parse};

/// A parsed script.
#[derive(Debug)]
pub struct Source {
    pub path: PathBuf,
    pub text: Vec<u8>,
    pub script: Script,
    pub errors: Vec<Error>,
}

/// Scripts by name; can be queried from several threads.
#[derive(Debug, Default)]
pub struct Library {
    files: HashMap<String, PathBuf>,
    cache: Mutex<HashMap<String, Option<Arc<Source>>>>,
}

impl Library {
    /// Folders in descending priority, like the compiler's `-i` switch. Unreadable folders are treated as absent.
    pub fn new(folders: &[PathBuf]) -> Library {
        let mut files = HashMap::new();
        for d in folders {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("psc"))
                    && let Some(n) = p.file_stem()
                {
                    files.entry(n.to_string_lossy().to_ascii_lowercase()).or_insert(p);
                }
            }
        }
        Library { files, cache: Mutex::default() }
    }

    /// Substitute text for a file: an unsaved editor change.
    pub fn set_text(&mut self, name: &str, text: Vec<u8>) {
        let path = self.files.get(&name.to_ascii_lowercase()).cloned().unwrap_or_else(|| Path::new(&format!("{name}.psc")).to_path_buf());
        let (script, errors) = parse(&text);
        let s = Source { path: path.clone(), text, script, errors };
        self.files.insert(name.to_ascii_lowercase(), path);
        self.cache.lock().unwrap().insert(name.to_ascii_lowercase(), Some(Arc::new(s)));
    }

    /// The library as it is now, for another thread: what is read already is shared.
    pub fn snapshot(&self) -> Library {
        Library { files: self.files.clone(), cache: Mutex::new(self.cache.lock().unwrap().clone()) }
    }

    /// Names of all scripts (lowercase).
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.files.keys().cloned().collect();
        v.sort();
        v
    }

    /// Names of all scripts as their files are named.
    pub fn titles(&self) -> Vec<String> {
        self.files.values().filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect()
    }

    /// Whether the source has these bytes, in any case. A script not read yet is not parsed for that.
    pub fn mentions(&self, name: &str, word: &[u8]) -> bool {
        let key = name.to_ascii_lowercase();
        let Some(first) = word.first() else { return true };
        let has = |t: &[u8]| t.windows(word.len()).any(|w| w[0].eq_ignore_ascii_case(first) && w.eq_ignore_ascii_case(word));
        let cached = self.cache.lock().unwrap().get(&key).cloned();
        match cached {
            Some(s) => s.is_some_and(|s| has(&s.text)),
            None => self.files.get(&key).and_then(|p| std::fs::read(p).ok()).is_some_and(|t| has(&t)),
        }
    }

    pub fn contains(&self, name: &str) -> bool {
        self.files.contains_key(&name.to_ascii_lowercase())
    }

    pub fn get(&self, name: &str) -> Option<Arc<Source>> {
        let key = name.to_ascii_lowercase();
        if let Some(s) = self.cache.lock().unwrap().get(&key) {
            return s.clone();
        }
        let path = self.files.get(&key)?;
        let s = std::fs::read(path).ok().map(|text| {
            let (script, errors) = parse(&text);
            Arc::new(Source { path: path.clone(), text, script, errors })
        });
        self.cache.lock().unwrap().insert(key, s.clone());
        s
    }

    /// The script and its ancestors; a cycle is cut off.
    pub fn chain(&self, name: &str) -> Vec<Arc<Source>> {
        let mut out: Vec<Arc<Source>> = Vec::new();
        let mut next = Some(name.to_string());
        while let Some(n) = next {
            let Some(s) = self.get(&n) else { break };
            if out.iter().any(|x| Arc::ptr_eq(x, &s)) {
                break;
            }
            next = s.script.parent.as_ref().map(|p| p.text.clone());
            out.push(s);
        }
        out
    }
}
