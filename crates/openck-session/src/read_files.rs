//! The two reports of the World menu that are read from a file: BetaComment data and the failures of the render test
//! (docs/ck/reports.md). ⚠ Both formats are by the code of the CK alone, there are no files to compare with.

use openck_esp::FormId;
use openck_lang::pick;
use openck_plugins::GlobalId;

use crate::{Report, ReportTable, Result, Session, other};

impl Session {
    /// The table of `what` out of the text of a file.
    pub fn read_report(&self, what: Report, text: &str) -> Result<ReportTable> {
        match what {
            Report::Comments => Ok(self.comments(text)),
            Report::RenderFailures => Ok(self.render_failures(text)),
            _ => other(pick("this report is not read from a file", "этот отчёт не читается из файла")),
        }
    }

    /// Fifteen columns with tabs: the plugin is the second, the reference the fifth, the cell the eighth, then the place,
    /// the turn and the comment. A line with fewer is skipped, as the CK does.
    fn comments(&self, text: &str) -> ReportTable {
        let mut t = ReportTable::new(&["Plugin", "Reference", "Cell", "X", "Y", "Z", "Comment"]);
        for l in text.lines() {
            let c: Vec<&str> = l.split('\t').collect();
            if c.len() < 15 {
                continue;
            }
            let plugin = self.set.plugins.iter().position(|p| p.entry.name.eq_ignore_ascii_case(c[1].trim()));
            let form = |s: &str| {
                let id = u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok().filter(|x| *x != 0)?;
                let g = plugin.map_or(GlobalId(id), |p| self.set.to_global(p, FormId(id)));
                self.set.winner(g).map(|_| g)
            };
            let (r, cell) = (form(c[4]), form(c[7]));
            let name = |g: Option<GlobalId>, s: &str| g.map_or_else(|| s.trim().to_string(), |g| self.describe(g));
            t.add(r.or(cell), vec![c[1].into(), name(r, c[4]), name(cell, c[7]), c[8].into(), c[9].into(), c[10].into(), c[14..].join(" ")]);
        }
        t
    }

    /// The first line is a heading. Then: the cell in brackets, the place, the turn in degrees, the time of drawing and
    /// four counts, of which the CK shows all but the third.
    fn render_failures(&self, text: &str) -> ReportTable {
        let mut t = ReportTable::new(&["Cell", "Position", "Rotation", "Draw Time", "Geom Count", "Tri Count", "Light Count"]);
        for l in text.lines().skip(1) {
            let c: Vec<&str> = l.split('\t').map(|x| x.trim().trim_start_matches('(').trim_end_matches(')')).collect();
            if c.len() < 8 {
                continue;
            }
            let cell = u32::from_str_radix(c[0], 16).ok().map(GlobalId).filter(|g| self.set.winner(*g).is_some());
            t.add(cell, vec![cell.map_or_else(|| c[0].to_string(), |g| self.describe(g)), c[1].into(), c[2].into(), c[3].into(), c[4].into(), c[5].into(), c[7].into()]);
        }
        t
    }
}
