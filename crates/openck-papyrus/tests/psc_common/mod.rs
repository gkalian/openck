//! Randomly corrupted sources and verdicts: ours and PapyrusCompiler's.
use std::collections::HashSet;
use std::path::PathBuf;

use openck_papyrus::{Compiler, Target};
use openck_papyrus::psc::{Library, check, line_col};

pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// Words and operators of the source outside comments and strings.
fn words(s: &[u8]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b';' if s.get(i + 1) == Some(&b'/') => {
                while i < s.len() && !s[i..].starts_with(b"/;") {
                    i += 1;
                }
                i += 2;
            }
            b';' => {
                while i < s.len() && s[i] != b'\n' {
                    i += 1;
                }
            }
            b'{' => {
                while i < s.len() && s[i] != b'}' {
                    i += 1;
                }
                i += 1;
            }
            b'"' => {
                i += 1;
                while i < s.len() && s[i] != b'"' && s[i] != b'\n' {
                    i += if s[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b if b.is_ascii_alphanumeric() || b == b'_' => {
                let f = i;
                while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'_') {
                    i += 1;
                }
                v.push((f, i));
            }
            b if b.is_ascii_whitespace() => i += 1,
            _ => {
                v.push((i, i + 1));
                i += 1;
            }
        }
    }
    v
}

/// One corruption. The first line (Scriptname) is not touched.
pub fn mutate(s: &[u8], r: &mut Rng) -> Option<Vec<u8>> {
    let w: Vec<(usize, usize)> = words(s).into_iter().skip(6).collect();
    if w.len() < 12 {
        return None;
    }
    let (f, t) = w[r.below(w.len())];
    let other = w[r.below(w.len())];
    let new: Vec<u8> = match r.below(7) {
        0 => Vec::new(),
        1 => b"zzNoSuch".to_vec(),
        2 => b"\"text\"".to_vec(),
        3 => b"7".to_vec(),
        4 => s[other.0..other.1].to_vec(),
        5 => [&s[f..t], b" ", &s[other.0..other.1]].concat(),
        _ => b"None".to_vec(),
    };
    (new != s[f..t]).then(|| [&s[..f], &new, &s[t..]].concat())
}

pub struct Case {
    pub name: String,
    /// Error lines: ours and the compiler's.
    pub ours: Vec<u32>,
    pub theirs: Vec<u32>,
    pub what: String,
}

/// Corrupt `n` scripts nobody depends on and build them in one run.
pub fn duel(seed: u64, n: usize) -> Option<Vec<Case>> {
    let data = openck_testdata::data_dir()?;
    let root = data.parent()?;
    let folders = [data.join("Scripts").join("Source"), data.join("Source").join("Scripts")];
    let lib = Library::new(&folders);
    let names = lib.names();
    let mut used = HashSet::new();
    for n in &names {
        let Some(s) = lib.get(n) else { continue };
        let text = String::from_utf8_lossy(&s.text).to_ascii_lowercase();
        used.extend(text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|w| *w != n && lib.contains(w)).map(str::to_string));
    }
    let free: Vec<&String> = names.iter().filter(|n| !used.contains(*n) && !n.starts_with("sheson")).collect();
    let mut r = Rng(seed);
    let dir = std::env::temp_dir().join(format!("openck-psc-{}-{seed}", std::process::id()));
    let (src, out) = (dir.join("src"), dir.join("out"));
    std::fs::create_dir_all(&src).unwrap();
    let mut made: Vec<String> = Vec::new();
    for _ in 0..n * 20 {
        let name = free[r.below(free.len())];
        let s = lib.get(name)?;
        // Small fragments are almost all the same: at most half of them.
        if made.len() >= n || made.contains(name) || (s.text.len() < 900 && r.below(6) > 0) {
            continue;
        }
        if let Some(m) = mutate(&s.text, &mut r) {
            std::fs::write(src.join(s.path.file_name()?), m).unwrap();
            made.push(name.clone());
        }
    }
    let mut c = Compiler::for_game(root, std::slice::from_ref(&src)).unwrap();
    c.output = out;
    let run = c.run(&Target::Folder(src.clone())).unwrap();
    let mut all: Vec<PathBuf> = vec![src];
    all.extend(folders);
    let lib = Library::new(&all);
    let mut cases = Vec::new();
    for name in made {
        let s = lib.get(&name).unwrap();
        let a = check(&lib, &name);
        let hard: Vec<_> = a.errors.iter().filter(|e| !e.warning).collect();
        let ours: Vec<u32> = hard.iter().map(|e| line_col(&s.text, e.span.from).0).collect();
        let d = run.output.for_script(&name);
        let mut theirs: Vec<u32> = d.iter().map(|x| x.line).collect();
        // A whole-file error has line 0: look at the others, if any. Sometimes the compiler writes nothing, but
        // does not produce a PEX either.
        if theirs.iter().any(|l| *l > 0) {
            theirs.retain(|l| *l > 0);
        }
        let pex = c.output.join(s.path.file_stem()?).with_extension("pex");
        if theirs.is_empty() && !pex.is_file() {
            theirs.push(0);
        }
        let text = |l: u32| String::from_utf8_lossy(s.text.split(|b| *b == b'\n').nth(l.saturating_sub(1) as usize).unwrap_or_default()).trim().to_string();
        let l = theirs.iter().chain(&ours).copied().find(|l| *l > 0).unwrap_or(1);
        let what = format!("«{}» наши {:?}; их {:?}", text(l), hard.iter().map(|e| &e.text).take(2).collect::<Vec<_>>(), d.iter().map(|x| &x.message).take(2).collect::<Vec<_>>());
        cases.push(Case { name, ours, theirs, what });
    }
    std::fs::remove_dir_all(&dir).unwrap();
    Some(cases)
}
