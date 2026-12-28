//! Scripts from Data: `scripts\<name>.pex` via [`DataFs`], with a cache and the `extends` chain.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use openck_data::DataFs;

use crate::pex::*;

/// There are never more parents than this; beyond that it is a cycle.
const MAX_DEPTH: usize = 64;

pub struct Library<'a> {
    fs: &'a DataFs,
    /// The key is the lowercase name; `None` means the file is missing or unreadable.
    cache: Mutex<HashMap<String, Option<Arc<ScriptInfo>>>>,
    errors: Mutex<Vec<(String, String)>>,
}

/// Path of a compiled script in Data.
pub fn pex_path(script: &str) -> String {
    format!("scripts\\{script}.pex")
}

impl<'a> Library<'a> {
    pub fn new(fs: &'a DataFs) -> Library<'a> {
        Library {
            fs,
            cache: Mutex::default(),
            errors: Mutex::default(),
        }
    }

    /// A script summary; `None` means there is no PEX or it is broken (then the error is in [`Library::errors`]).
    pub fn get(&self, name: &str) -> Option<Arc<ScriptInfo>> {
        let key = name.to_ascii_lowercase();
        if let Some(v) = self.cache.lock().unwrap().get(&key) {
            return v.clone();
        }
        let v = match self.fs.read(&pex_path(name)) {
            Ok(Some(bytes)) => match Pex::decode(&bytes) {
                Ok(p) => ScriptInfo::from_pex(&p).map(Arc::new),
                Err(e) => {
                    self.errors
                        .lock()
                        .unwrap()
                        .push((name.to_string(), e.to_string()));
                    None
                }
            },
            Ok(None) => None,
            Err(e) => {
                self.errors
                    .lock()
                    .unwrap()
                    .push((name.to_string(), e.to_string()));
                None
            }
        };
        self.cache.lock().unwrap().insert(key, v.clone());
        v
    }

    /// The script and its parents in order. The second value is `false` if the chain broke: a parent's PEX
    /// is missing or there is a cycle.
    pub fn chain(&self, name: &str) -> (Vec<Arc<ScriptInfo>>, bool) {
        let mut out: Vec<Arc<ScriptInfo>> = Vec::new();
        let mut next = Some(name.to_string());
        while let Some(n) = next {
            if out.len() >= MAX_DEPTH || out.iter().any(|s| s.name.eq_ignore_ascii_case(&n)) {
                return (out, false);
            }
            let Some(s) = self.get(&n) else {
                return (out, false);
            };
            next = s.parent.clone();
            out.push(s);
        }
        (out, true)
    }

    /// A property of the script or its parents: (the script where it is declared; the property).
    pub fn property(&self, script: &str, name: &str) -> Option<(Arc<ScriptInfo>, PropertyInfo)> {
        self.chain(script)
            .0
            .into_iter()
            .find_map(|s| s.property(name).cloned().map(|p| (s, p)))
    }

    /// Whether `script` inherits from `base` (or is it). `None` means the chain broke before
    /// `base` was found.
    pub fn extends(&self, script: &str, base: &str) -> Option<bool> {
        let (chain, complete) = self.chain(script);
        if chain.iter().any(|s| s.name.eq_ignore_ascii_case(base)) {
            Some(true)
        } else if complete {
            Some(false)
        } else {
            None
        }
    }

    /// Broken PEX files encountered: (script, error).
    pub fn errors(&self) -> Vec<(String, String)> {
        self.errors.lock().unwrap().clone()
    }
}
