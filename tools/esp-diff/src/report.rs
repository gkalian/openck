//! The text report.

use openck_lang::{pick, tr};
use std::fmt::Write;

use crate::{Kind, Line, Report, Val};

/// How much detail to print.
#[derive(Clone, Copy, Debug)]
pub struct Render {
    /// Records per type (0 means all).
    pub per_type: usize,
    /// Lines per record (0 means all).
    pub per_record: usize,
}

impl Default for Render {
    fn default() -> Self {
        Render {
            per_type: 20,
            per_record: 40,
        }
    }
}

impl Report {
    /// The whole report. `a`, `b` are the side labels (usually file paths).
    pub fn render(&self, a: &str, b: &str, r: Render) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "A: {a}\nB: {b}");
        if self.identical {
            let _ = writeln!(o, "{}", tr!("\nThe files match byte for byte.", "\nФайлы совпадают байт в байт."));
            return o;
        }
        if self.is_same() {
            let _ = writeln!(
                o,
                "{}", tr!("\nThe records do not differ (the bytes differ in what is not compared: VC fields, group headers).",
                    "\nПо записям отличий нет (байты различаются в том, что не сравнивается: поля VC, заголовки групп)."
            ));
        }
        if self.duplicates != (0, 0) {
            let _ = writeln!(
                o,
                "{}", tr!("\nRepeated FormIDs: A {}, B {} (the first record is compared).",
                    "\nДубликаты FormID: A {}, B {} (сравнивается первая запись).",
                self.duplicates.0, self.duplicates.1
            ));
        }

        let _ = writeln!(o, "{}", tr!("\n== Record types", "\n== Типы записей"));
        let _ = writeln!(
            o,
            "{:<5} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8}",
            pick("type", "тип"), "A", "B", pick("same", "равны"), pick("differ", "разные"), pick("only A", "только A"), pick("only B", "только B")
        );
        let mut total = crate::Stats::default();
        for (sig, s) in &self.stats {
            let _ = writeln!(
                o,
                "{:<5} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8}",
                sig.to_string(),
                s.a,
                s.b,
                s.same,
                s.changed,
                s.only_a,
                s.only_b
            );
            total.a += s.a;
            total.b += s.b;
            total.same += s.same;
            total.changed += s.changed;
            total.only_a += s.only_a;
            total.only_b += s.only_b;
        }
        let _ = writeln!(
            o,
            "{:<5} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8}",
            pick("total", "всего"), total.a, total.b, total.same, total.changed, total.only_a, total.only_b
        );

        if !self.patterns.is_empty() {
            let _ = writeln!(o, "{}", tr!("\n== What changes (records)", "\n== Что меняется (записей)"));
            let mut p: Vec<_> = self.patterns.iter().collect();
            p.sort_by(|x, y| y.1.cmp(x.1).then(x.0.cmp(y.0)));
            for (k, n) in p {
                let _ = writeln!(o, "{n:>8}  {k}");
            }
        }

        if let Some((ta, tb)) = &self.top_order {
            let show = |v: &[openck_esp::Sig]| {
                v.iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let _ = writeln!(
                o,
                "{}", tr!("\n== Order of top groups\nA: {}\nB: {}", "\n== Порядок top-групп\nA: {}\nB: {}",
                show(ta),
                show(tb)
            ));
        }
        if !self.order.is_empty() {
            let _ = writeln!(
                o,
                "{}", tr!("\n== Order of records in groups ({} groups)", "\n== Порядок записей в группах ({} групп)",
                self.order.len()
            ));
            for d in self.order.iter().take(lim(r.per_type)) {
                let _ = writeln!(o, "{}", tr!("{}: from position {}: A {}, B {}",
                    "{}: с позиции {} — A {}, B {}", d.place, d.at, d.a, d.b));
            }
        }

        if !self.header.is_empty() {
            let _ = writeln!(o, "\n== TES4");
            for l in self.header.iter().take(lim(r.per_record)) {
                let _ = writeln!(o, "  {}", line(l));
            }
        }

        if !self.records.is_empty() {
            let _ = writeln!(o, "{}", tr!("\n== Records", "\n== Записи"));
            let mut shown: std::collections::HashMap<openck_esp::Sig, usize> = Default::default();
            let mut hidden = 0usize;
            for d in &self.records {
                let n = shown.entry(d.sig).or_default();
                if *n >= lim(r.per_type) {
                    hidden += 1;
                    continue;
                }
                *n += 1;
                let what = match d.kind {
                    Kind::OnlyA => pick("only in A", "только в A"),
                    Kind::OnlyB => pick("only in B", "только в B"),
                    Kind::Changed => pick("differs", "различается"),
                };
                let edid = d
                    .editor_id
                    .as_deref()
                    .map(|e| format!(" \"{e}\""))
                    .unwrap_or_default();
                let _ = writeln!(o, "\n{} {}{edid} — {what}", d.sig, d.id);
                for l in d.lines.iter().take(lim(r.per_record)) {
                    let _ = writeln!(o, "  {}", line(l));
                }
                if d.lines.len() > lim(r.per_record) {
                    let _ = writeln!(o, "{}", tr!("  … {} more lines", "  … ещё {} строк", d.lines.len() - lim(r.per_record)));
                }
            }
            if hidden > 0 {
                let _ = writeln!(o, "{}", tr!("\n… {hidden} more records are not shown (--limit 0 shows all)",
                    "\n… ещё {hidden} записей не показано (--limit 0 — все)"));
            }
        }
        o
    }
}

fn lim(n: usize) -> usize {
    if n == 0 { usize::MAX } else { n }
}

fn line(l: &Line) -> String {
    match l {
        Line::Header(h) => format!("# {h}"),
        Line::Changed { sig, key, a, b } => match (a, b) {
            (Val::Bytes(x), Val::Bytes(y)) => {
                let at = x
                    .iter()
                    .zip(y)
                    .position(|(p, q)| p != q)
                    .unwrap_or(x.len().min(y.len()));
                tr!(
                    "~ [{sig}] {key}: {} → {} (the first difference is at byte {at})",
                        "~ [{sig}] {key}: {} → {} (первое отличие на байте {at})",
                    bytes(x, at),
                    bytes(y, at)
                )
            }
            _ => format!("~ [{sig}] {key}: {} → {}", val(a), val(b)),
        },
        Line::Removed { sig, key, val: v } => format!("- [{sig}] {key} = {}", val(v)),
        Line::Added { sig, key, val: v } => format!("+ [{sig}] {key} = {}", val(v)),
        Line::Moved { sig, key } => tr!("↕ [{sig}] {key}: in another place", "↕ [{sig}] {key}: на другом месте"),
    }
}

fn val(v: &Val) -> String {
    match v {
        Val::Text(t) => t.clone(),
        Val::Bytes(b) => bytes(b, 0),
    }
}

/// Bytes: the length and up to 24 bytes, starting a little before `at`.
fn bytes(b: &[u8], at: usize) -> String {
    let from = at.saturating_sub(4).min(b.len());
    let to = (from + 24).min(b.len());
    let hex: Vec<String> = b[from..to].iter().map(|x| format!("{x:02X}")).collect();
    tr!(
        "({} bytes) {}{}{}", "({} байт) {}{}{}",
        b.len(),
        if from > 0 { "… " } else { "" },
        hex.join(" "),
        if to < b.len() { " …" } else { "" }
    )
}
