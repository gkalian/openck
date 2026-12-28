//! Windows of the whole-plugin tools: Validate Loaded Data, Clean Plugin, ESL and Text Finder (docs/ROADMAP.md, stage 1).

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use openck_esp::FormId;
use openck_plugins::GlobalId;
use openck_session::{Session, TextEntry, TextIndex, TextKind, TextQuery, check, clean, esl};

use crate::dock;
use crate::look;
use crate::i18n::tl;

/// What a tool window asks the app to do.
pub enum ToolAct {
    Clean,
    EslConvert,
    Open(GlobalId),
}

pub const WARN: Color32 = Color32::from_rgb(200, 120, 0);

fn hit_list(ui: &mut egui::Ui, s: &Session, id: &str, hits: &[GlobalId], act: &mut Option<ToolAct>) {
    // Only the visible rows are drawn: lists run to thousands (renumbering Update.esm is 8458 forms).
    let h = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
    egui::ScrollArea::vertical().id_salt(id).max_height(140.0).auto_shrink([false, true]).show_rows(ui, h, hits.len(), |ui, rows| {
        for &g in &hits[rows] {
            if ui.selectable_label(false, s.describe(g)).double_clicked() {
                *act = Some(ToolAct::Open(g));
            }
        }
    });
}

fn section(ui: &mut egui::Ui, s: &Session, title: &str, hint: &str, hits: &[GlobalId], act: &mut Option<ToolAct>) {
    let head = RichText::new(format!("{title}: {}", hits.len())).strong();
    if hits.is_empty() {
        ui.label(head);
        return;
    }
    egui::CollapsingHeader::new(head).id_salt(title).default_open(hits.len() <= 20).show(ui, |ui| {
        if !hint.is_empty() {
            ui.label(RichText::new(hint).weak());
        }
        hit_list(ui, s, title, hits, act);
    });
}

/// Validate Loaded Data: what is wrong with a plugin of the set, in the CK's place for it — a list of warnings.
pub struct CheckWin {
    pub open: bool,
    /// The plugin's place in the set.
    plugin: usize,
    report: check::Report,
    /// The least severe kind shown.
    least: check::Severity,
    text: String,
    /// The generation the plugin was checked at: after edits the list is stale.
    built_at: u64,
}

const SEVERITIES: [(check::Severity, &str); 3] =
    [(check::Severity::Info, "All"), (check::Severity::Warning, "Warnings and errors"), (check::Severity::Error, "Errors")];

impl CheckWin {
    pub fn new(s: &Session, generation: u64) -> CheckWin {
        CheckWin { open: true, plugin: s.active, report: s.check(s.active), least: check::Severity::Info, text: String::new(), built_at: generation }
    }

    fn shown(&self) -> Vec<(&check::Issue, String)> {
        let want = self.text.trim().to_lowercase();
        let issues = self.report.issues.iter().filter(|i| i.severity() >= self.least).map(|i| {
            // The form has a column of its own.
            let text = i.to_string();
            (i, if i.form.is_some() { text.split_once(": ").map_or(text.clone(), |(_, t)| t.to_string()) } else { text })
        });
        let mut v: Vec<_> = issues.filter(|(_, t)| t.to_lowercase().contains(&want)).collect();
        v.sort_by_key(|(i, _)| std::cmp::Reverse(i.severity()));
        v
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Session, generation: u64) -> Option<ToolAct> {
        let mut act = None;
        let mut open = self.open;
        let name = |p: usize| s.set.plugins[p].entry.name.as_str();
        let mut plugin = self.plugin;
        let mut again = false;
        dock::window(ctx, tl("Validate Loaded Data"))
            .id(egui::Id::new("check"))
            .open(&mut open)
            .default_size([760.0, 460.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("check_plugin").selected_text(name(plugin)).show_ui(ui, |ui| {
                        for p in 0..s.set.plugins.len() {
                            ui.selectable_value(&mut plugin, p, name(p));
                        }
                    });
                    let least = SEVERITIES.iter().find(|(x, _)| *x == self.least).map_or("", |(_, t)| tl(t));
                    egui::ComboBox::from_id_salt("check_least").selected_text(least).show_ui(ui, |ui| {
                        for (x, t) in SEVERITIES {
                            ui.selectable_value(&mut self.least, x, tl(t));
                        }
                    });
                    ui.add(egui::TextEdit::singleline(&mut self.text).hint_text(tl("Filter")).desired_width(180.0));
                    again = ui.button(tl("Check again")).clicked();
                });
                let n = |x| self.report.count(x);
                use check::Severity::{Error, Info, Warning};
                let counts = [("Records", self.report.records), ("Errors", n(Error)), ("Warnings", n(Warning)), ("Notes", n(Info))];
                ui.label(counts.map(|(t, n)| format!("{}: {n}", tl(t))).join("   "));
                if self.built_at != generation {
                    ui.label(RichText::new(tl("The data changed after the check")).weak());
                }
                let rows = self.shown();
                if rows.is_empty() {
                    ui.label(tl("Nothing found"));
                }
                let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                look::list(ui, row_h);
                TableBuilder::new(ui)
                    .id_salt("check_table")
                    .striped(true)
                    .auto_shrink(false)
                    .resizable(true)
                    .sense(egui::Sense::click())
                    .max_scroll_height(f32::INFINITY)
                    .column(Column::initial(100.0).at_least(60.0).clip(true))
                    .column(Column::initial(240.0).at_least(60.0).clip(true))
                    .column(Column::remainder().at_least(80.0).clip(true))
                    .header(row_h, |mut h| {
                        for t in ["Severity", "Form", "Problem"] {
                            h.col(|ui| {
                                ui.strong(tl(t));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(row_h, rows.len(), |mut row| {
                            let (i, text) = &rows[row.index()];
                            let g = i.form.map(|f| s.set.to_global(self.plugin, f));
                            row.col(|ui| {
                                match i.severity() {
                                    Error => ui.colored_label(ui.visuals().error_fg_color, tl("Error")),
                                    Warning => ui.colored_label(WARN, tl("Warning")),
                                    Info => ui.label(tl("Note")),
                                };
                            });
                            row.col(|ui| {
                                ui.label(g.map_or(String::new(), |g| s.describe(g)));
                            });
                            row.col(|ui| {
                                ui.label(text).on_hover_text(text);
                            });
                            if row.response().double_clicked()
                                && let Some(g) = g
                            {
                                act = Some(ToolAct::Open(g));
                            }
                        });
                    });
            });
        if !open {
            self.open = false;
        }
        if again || plugin != self.plugin {
            (self.plugin, self.built_at) = (plugin, generation);
            self.report = s.check(plugin);
        }
        act
    }
}

/// Clean Plugin: ITM and UDR of the active plugin, removed and fixed in one undo step.
pub struct CleanWin {
    pub open: bool,
    report: clean::Report,
}

impl CleanWin {
    pub fn new(s: &Session) -> CleanWin {
        CleanWin { open: true, report: s.clean_report() }
    }

    pub fn report(&self) -> &clean::Report {
        &self.report
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Session) -> Option<ToolAct> {
        let mut act = None;
        let mut open = self.open;
        let r = &self.report;
        let forms = |v: &[clean::Hit]| v.iter().map(|h| h.form).collect::<Vec<_>>();
        dock::window(ctx, format!("{}: {}", tl("Clean Plugin"), s.active_name()))
            .id(egui::Id::new("clean"))
            .open(&mut open)
            .default_size([520.0, 440.0])
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height((ui.available_height() - 40.0).max(120.0)).show(ui, |ui| {
                    section(ui, s, tl("Identical to master (ITM)"), tl("Removed: the override changes nothing"), &forms(&r.itm), &mut act);
                    let kept: Vec<_> = r.itm_kept.iter().map(|(h, _)| h.form).collect();
                    section(ui, s, tl("ITM kept"), tl("Kept: the plugin has records inside them"), &kept, &mut act);
                    section(ui, s, tl("Deleted references (UDR)"), tl("Fixed: undeleted and disabled under the map"), &forms(&r.udr), &mut act);
                    section(ui, s, tl("Deleted navmeshes"), tl("Not fixed: only by hand"), &forms(&r.deleted_navmesh), &mut act);
                    section(ui, s, tl("Other deleted records"), tl("Not fixed"), &forms(&r.deleted_other), &mut act);
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let can = !r.itm.is_empty() || !r.udr.is_empty();
                    if look::push_if(ui, can, "Clean").clicked() {
                        act = Some(ToolAct::Clean);
                    }
                    if look::push(ui, "Close").clicked() {
                        self.open = false;
                    }
                    ui.label(RichText::new(tl("Double click opens the form")).weak());
                });
            });
        if !open {
            self.open = false;
        }
        act
    }
}

/// ESL: whether the active plugin can be light, and the flag.
pub struct EslWin {
    pub open: bool,
    check: esl::EslCheck,
}

impl EslWin {
    pub fn new(s: &Session) -> EslWin {
        EslWin { open: true, check: s.esl_check() }
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Session) -> Option<ToolAct> {
        let mut act = None;
        let mut open = self.open;
        let c = &self.check;
        let p = s.active;
        let global = |v: &[FormId]| v.iter().map(|&f| s.set.to_global(p, f)).collect::<Vec<_>>();
        dock::window(ctx, format!("ESL: {}", s.active_name()))
            .id(egui::Id::new("esl"))
            .open(&mut open)
            .default_size([520.0, 420.0])
            .resizable(true)
            .show(ctx, |ui| {
                if c.already_light {
                    ui.label(RichText::new(tl("The plugin is already light (ESL)")).strong());
                }
                ui.label(format!("{}: {}", tl("Own forms"), c.own));
                let fits = |ok: bool| if ok { tl("yes") } else { tl("no") };
                ui.label(format!("{} (HEDR 1.71, 4095): {}", tl("Fits"), fits(c.fits_171)));
                ui.label(format!("{} (HEDR 1.70, 2048): {}", tl("Fits"), fits(c.fits_170)));
                if c.ready() {
                    ui.label(RichText::new(tl("Can be flagged ESL without renumbering")).color(Color32::from_rgb(60, 160, 60)));
                }
                egui::ScrollArea::vertical().max_height((ui.available_height() - 40.0).max(120.0)).show(ui, |ui| {
                    section(ui, s, tl("To renumber"), tl("FormIDs out of the light range"), &global(&c.out_of_range), &mut act);
                    section(ui, s, tl("New cells"), tl("Changes to new cells of a light plugin may not be saved by the game"), &global(&c.new_cells), &mut act);
                    section(ui, s, tl("Renumbered NPCs"), tl("FaceGen files are named by FormID: export them again"), &global(&c.renumbered_npcs), &mut act);
                    section(ui, s, tl("Renumbered responses"), tl("Voice files are named by FormID: rename them"), &global(&c.renumbered_infos), &mut act);
                    if !c.dependents.is_empty() {
                        ui.colored_label(WARN, format!("{}: {}", tl("Plugins that use this one break on renumbering"), c.dependents.join(", ")));
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let can = !c.already_light && c.fits_171;
                    if look::push_if(ui, can, "Flag ESL").clicked() {
                        act = Some(ToolAct::EslConvert);
                    }
                    if look::push(ui, "Close").clicked() {
                        self.open = false;
                    }
                });
            });
        if !open {
            self.open = false;
        }
        act
    }
}

/// Text Finder: Editor IDs, strings, script and property names over the whole set.
pub struct FinderWin {
    pub open: bool,
    pub text: String,
    match_case: bool,
    whole_word: bool,
    winners_only: bool,
    kinds: [bool; 4],
    index: Option<TextIndex>,
    /// The generation the index was built at: after edits it is stale.
    built_at: u64,
    results: Vec<TextEntry>,
    searched: bool,
    error: Option<String>,
}

const KINDS: [(TextKind, &str); 4] =
    [(TextKind::EditorId, "Editor ID"), (TextKind::Text, "Text"), (TextKind::Script, "Script"), (TextKind::Property, "Property")];
const LIMIT: usize = 5000;

impl FinderWin {
    pub fn new(text: &str) -> FinderWin {
        FinderWin {
            open: true,
            text: text.into(),
            match_case: false,
            whole_word: false,
            winners_only: false,
            kinds: [true; 4],
            index: None,
            built_at: 0,
            results: Vec::new(),
            searched: false,
            error: None,
        }
    }

    /// Search; the index is (re)built first if there is none or the data changed since.
    /// ⚠ Building takes 2–3 s on the game masters and the window waits.
    pub fn search(&mut self, s: &Session, generation: u64) {
        if self.index.is_none() || self.built_at != generation {
            match s.text_index() {
                Ok(i) => {
                    self.index = Some(i);
                    self.built_at = generation;
                    self.error = None;
                }
                Err(e) => {
                    self.error = Some(e.to_string());
                    return;
                }
            }
        }
        let Some(idx) = &self.index else { return };
        let mut q = TextQuery::new(self.text.trim());
        q.match_case = self.match_case;
        q.whole_word = self.whole_word;
        q.winners_only = self.winners_only;
        q.kinds = KINDS.iter().zip(self.kinds).filter(|(_, on)| *on).map(|((k, _), _)| *k).collect();
        q.limit = LIMIT;
        self.results = idx.find(&q).into_iter().cloned().collect();
        self.searched = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Session, generation: u64) -> Option<ToolAct> {
        let mut act = None;
        let mut open = self.open;
        let mut go = false;
        dock::window(ctx, tl("Text Finder"))
            .id(egui::Id::new("finder"))
            .open(&mut open)
            .default_size([760.0, 520.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.text).hint_text(tl("Text to find")).desired_width(320.0));
                    go |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    go |= ui.add_enabled(!self.text.trim().is_empty(), egui::Button::new(tl("Find"))).clicked();
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.match_case, tl("Match case"));
                    ui.checkbox(&mut self.whole_word, tl("Whole word"));
                    ui.checkbox(&mut self.winners_only, tl("Winners only"));
                    ui.separator();
                    for ((_, name), on) in KINDS.iter().zip(self.kinds.iter_mut()) {
                        ui.checkbox(on, tl(name));
                    }
                });
                if let Some(e) = &self.error {
                    ui.colored_label(WARN, e.as_str());
                }
                if self.index.is_some() && self.built_at != generation {
                    ui.label(RichText::new(tl("The data changed: the next search rebuilds the index")).weak());
                }
                if self.searched {
                    let more = if self.results.len() >= LIMIT { format!(" ({} {LIMIT})", tl("first")) } else { String::new() };
                    ui.label(format!("{}: {}{more}", tl("Found"), self.results.len()));
                }
                let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                look::list(ui, row_h);
                TableBuilder::new(ui)
                    .id_salt("finder_table")
                    .striped(true)
                    .resizable(true)
                    .sense(egui::Sense::click())
                    .max_scroll_height(f32::INFINITY)
                    .column(Column::initial(140.0).at_least(60.0).clip(true))
                    .column(Column::initial(48.0).at_least(40.0))
                    .column(Column::initial(200.0).at_least(60.0).clip(true))
                    .column(Column::initial(120.0).at_least(60.0).clip(true))
                    .column(Column::remainder().at_least(80.0).clip(true))
                    .header(row_h, |mut h| {
                        for t in ["Plugin", "Type", "Form", "Field", "Text"] {
                            h.col(|ui| {
                                ui.strong(tl(t));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(row_h, self.results.len(), |mut row| {
                            let e = &self.results[row.index()];
                            row.col(|ui| {
                                ui.label(&s.set.plugins[e.plugin].entry.name);
                            });
                            row.col(|ui| {
                                ui.label(e.sig.to_string());
                            });
                            row.col(|ui| {
                                ui.label(s.describe(e.global));
                            });
                            row.col(|ui| {
                                let kind = KINDS.iter().find(|(k, _)| *k == e.kind).map_or("", |(_, n)| tl(n));
                                let text = if e.kind == TextKind::EditorId { kind.to_string() } else { format!("{kind}: {}", e.name) };
                                ui.label(text).on_hover_text(e.field.to_string());
                            });
                            row.col(|ui| {
                                ui.label(e.text.replace(['\r', '\n'], " ")).on_hover_text(&e.text);
                            });
                            if row.response().double_clicked() {
                                act = Some(ToolAct::Open(e.global));
                            }
                        });
                    });
            });
        if !open {
            self.open = false;
        }
        if go && !self.text.trim().is_empty() {
            self.search(s, generation);
        }
        act
    }
}
