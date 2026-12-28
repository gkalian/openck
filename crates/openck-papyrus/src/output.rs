//! Parsing PapyrusCompiler output: errors from stderr, totals from stdout.
//!
//! An error is a line `<path>(<line>,<column>): <text>`; an error without a file is `<unknown>(0,0): …`,
//! a file-level error (name, parent) has `(0,0)`. Lines and columns are 1-based ⚠ (the column of
//! ANTLR syntax errors is 0-based). With `-all` compilation is multithreaded and lines of different files
//! are interleaved. Assembler errors are `<name>.pas(<line>) : error: <text>` in stdout: the line is in the .pas file,
//! there is no column.

/// What kind of error, judging by the message text (for hints and filters in the log).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Syntax (ANTLR: `no viable alternative`, `mismatched input`, `missing …`).
    Syntax,
    /// `type mismatch …`, `cannot cast …`.
    TypeMismatch,
    /// `unknown type …`.
    UnknownType,
    /// `… is not a function or does not exist`, `… is not a property …`.
    UnknownMember,
    /// `variable … is undefined`.
    UndefinedVariable,
    /// `unable to locate script …`: no `.psc` in the import folders (the parent, an import or the script itself).
    MissingScript,
    /// `filename does not match script name`.
    FileName,
    /// The flags file: no file, or an unknown flag.
    Flags,
    /// `… is read-only, you cannot give it a value`.
    ReadOnly,
    Other,
}

/// One compiler message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Path of the `.psc`; `None` means `<unknown>`.
    pub file: Option<String>,
    pub line: u32,
    pub column: u32,
    pub message: String,
    pub kind: Kind,
    /// A warning rather than an error ⚠ (by the word `warning` at the start; not seen in experiments).
    pub warning: bool,
}

impl Diagnostic {
    /// Script name: the file name without `.psc`.
    pub fn script(&self) -> Option<&str> {
        let f = self.file.as_deref()?;
        let name = f.rsplit(['\\', '/']).next()?;
        Some(name.strip_suffix(".psc").or(name.strip_suffix(".pas")).unwrap_or(name))
    }

    /// An error of the whole file (`(0,0)`), not of a place in it.
    pub fn whole_file(&self) -> bool {
        self.line == 0 && self.column == 0
    }
}

/// The parsed output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub diagnostics: Vec<Diagnostic>,
    /// `Compiling "X"...`: which scripts the compiler took.
    pub compiled: Vec<String>,
    /// `Starting assembly of X` … `Assembly succeeded`.
    pub succeeded: Vec<String>,
    /// `Failed on …`: a path or name, as in the argument.
    pub failed: Vec<String>,
    /// `Batch compile of N files finished. S succeeded, F failed.`
    pub totals: Option<(u32, u32, u32)>,
    /// stderr lines that do not match the pattern.
    pub other: Vec<String>,
}

impl Output {
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics.iter().filter(|d| !d.warning)
    }

    /// Messages for one script (case-insensitive), in line order.
    pub fn for_script(&self, name: &str) -> Vec<&Diagnostic> {
        let mut v: Vec<&Diagnostic> = self
            .diagnostics
            .iter()
            .filter(|d| d.script().is_some_and(|s| s.eq_ignore_ascii_case(name)))
            .collect();
        v.sort_by_key(|d| (d.line, d.column));
        v
    }
}

fn kind(m: &str) -> Kind {
    let l = m.to_ascii_lowercase();
    let has = |s: &str| l.contains(s);
    if has("no viable alternative")
        || has("mismatched input")
        || has("extraneous input")
        || l.starts_with("missing ")
        || has("did not match")
        || has("mismatched character")
    {
        Kind::Syntax
    } else if has("type mismatch") || has("cannot cast") {
        Kind::TypeMismatch
    } else if has("unknown type") {
        Kind::UnknownType
    } else if has("is not a function") || has("is not a property") || has("does not exist") {
        Kind::UnknownMember
    } else if has("is undefined") {
        Kind::UndefinedVariable
    } else if has("unable to locate script") {
        Kind::MissingScript
    } else if has("filename does not match") {
        Kind::FileName
    } else if has("flags file") || has("user flag") {
        Kind::Flags
    } else if has("read-only") {
        Kind::ReadOnly
    } else {
        Kind::Other
    }
}

/// `<path>(<line>,<column>): <text>`. The path may contain parentheses (`Skyrim (1)`), so we look for
/// the first `(number,number): `.
fn diagnostic(line: &str) -> Option<Diagnostic> {
    // Assembler: `<name>.pas(<line>) : error: <text>`; the line is in the .pas file, not in the source.
    if let Some((head, rest)) = line.split_once(") : ")
        && let Some((path, row)) = head.rsplit_once('(')
        && path.to_ascii_lowercase().ends_with(".pas")
        && let Ok(row) = row.trim().parse()
    {
        let (warning, message) = match rest.split_once(": ") {
            Some((w, m)) if w.eq_ignore_ascii_case("error") => (false, m),
            Some((w, m)) if w.eq_ignore_ascii_case("warning") => (true, m),
            _ => (false, rest),
        };
        return Some(Diagnostic { file: Some(path.to_string()), line: row, column: 0, message: message.trim().to_string(), kind: Kind::Other, warning });
    }
    let mut from = 0;
    while let Some(rel) = line[from..].find("): ") {
        let close = from + rel;
        if let Some(open) = line[..close].rfind('(') {
            let inner = &line[open + 1..close];
            if let Some((a, b)) = inner.split_once(',')
                && let (Ok(row), Ok(col)) = (a.trim().parse(), b.trim().parse())
            {
                let path = &line[..open];
                let message = line[close + 3..].trim().to_string();
                return Some(Diagnostic {
                    file: (path != "<unknown>").then(|| path.to_string()),
                    line: row,
                    column: col,
                    kind: kind(&message),
                    warning: message.to_ascii_lowercase().starts_with("warning"),
                    message,
                });
            }
        }
        from = close + 3;
    }
    None
}

/// Parse the compiler's stdout and stderr.
pub fn parse(stdout: &str, stderr: &str) -> Output {
    let mut o = Output::default();
    for l in stderr.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        match diagnostic(l) {
            Some(d) => o.diagnostics.push(d),
            None => o.other.push(l.to_string()),
        }
    }
    let mut assembling: Option<String> = None;
    for l in stdout.lines().map(str::trim) {
        if let Some(n) = l
            .strip_prefix("Compiling \"")
            .and_then(|r| r.strip_suffix("\"..."))
        {
            o.compiled.push(n.to_string());
        } else if let Some(n) = l.strip_prefix("Starting assembly of ") {
            assembling = Some(n.to_string());
        } else if l == "Assembly succeeded" {
            o.succeeded.extend(assembling.take());
        } else if let Some(n) = l.strip_prefix("Failed on ") {
            o.failed.push(n.to_string());
        } else if let Some(r) = l.strip_prefix("Batch compile of ") {
            // "N files finished. S succeeded, F failed."
            let nums: Vec<u32> = r
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|x| x.parse().ok())
                .collect();
            if let [n, s, f] = nums[..] {
                o.totals = Some((n, s, f));
            }
        } else if let Some(d) = diagnostic(l) {
            // The assembler ⚠ may write its messages to stdout.
            o.diagnostics.push(d);
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembler_line() {
        let o = parse("Starting assembly of ZzOpBad\nZzOpBad.pas(88) : error: Error reading argument 2: Unknown assembly argument\nAssembly failed\n", "");
        let d = &o.diagnostics[0];
        assert_eq!((d.line, d.column, d.warning, d.script()), (88, 0, false, Some("ZzOpBad")));
        assert_eq!(d.message, "Error reading argument 2: Unknown assembly argument");
        let d = diagnostic(r"C:\a\B.psc(3,7): variable x is undefined").unwrap();
        assert_eq!((d.line, d.column, d.kind), (3, 7, Kind::UndefinedVariable));
    }
}
