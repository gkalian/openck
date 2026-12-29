//! `openck release`: all plugin checks before a release, and a report. Changes nothing.

use std::fmt::Write as _;

use openck_conditions::{EditorIds, SetNames};
use openck_data::PluginStrings;
use openck_esp::{FormId, RecordFlags};
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;

use crate::{Args, Ctx, text, write_file};

/// A report section.
#[derive(Default)]
struct Section {
    name: &'static str,
    /// Cannot be released with this.
    errors: Vec<String>,
    /// Worth a look.
    warnings: Vec<String>,
    /// Information in one line.
    info: Vec<String>,
    /// The check itself did not run: it cannot be called "clean".
    failed: Option<String>,
}

type Check = fn(&Job, &mut Section) -> Result<(), String>;

struct Job<'a> {
    c: &'a Ctx,
    world: openck_world::World,
    ids: EditorIds,
    tables: Option<PluginStrings>,
}

impl Job<'_> {
    fn name(&self, g: GlobalId) -> String {
        let sig = self.c.set.winner(g).map_or(String::new(), |(_, r)| r.sig().to_string());
        let id = self.c.set.to_local(self.c.p, g).unwrap_or(FormId(g.0));
        format!("{sig} {id} {}", self.ids.name(g).unwrap_or(""))
    }

    fn own(&self, id: FormId) -> GlobalId {
        self.c.set.to_global(self.c.p, id)
    }
}

/// The names in English and in Russian.
const CHECKS: &[(&str, &str, Check)] = &[
    ("Plugin", "Плагин", plugin),
    ("Records", "Записи", records),
    ("Cleanness", "Чистота", clean),
    ("Scripts", "Скрипты", scripts),
    ("Quests, dialogue", "Квесты и диалоги", quests),
    ("SEQ", "SEQ", seq),
    ("Voice", "Озвучка", voice),
    ("Assets", "Ресурсы", assets),
    ("World links", "Ссылки мира", world),
    ("Interiors", "Интерьеры", interiors),
    ("Navmesh", "Навмеш", navmesh),
    ("Landscape", "Ландшафт", land),
    ("FaceGen", "FaceGen", facegen),
    ("LOD", "LOD", lod),
    ("Logic", "Логика", logic),
    ("ESL", "ESL", esl),
];

fn plugin(j: &Job, s: &mut Section) -> Result<(), String> {
    let p = j.c.plugin();
    let ver = p.hedr().map_or(0.0, |h| h.version());
    s.info.push(tr!("file {}", "файл {}", j.c.path.display()));
    s.info.push(tr!("HEDR {ver:.2}, master {}, light {}, {} records",
        "HEDR {ver:.2}, master {}, light {}, записей {}", p.is_master(), p.is_light(), p.records().len()));
    let h = j.c.set.header_changes(j.c.p);
    if h.any() {
        s.warnings.push(tr!("the header is out of date: {h:?}", "заголовок устарел: {h:?}"));
    }
    let mut copy = p.clone();
    let gone = openck_edit::forms::remove_unused_masters(&mut copy, &mut openck_history::History::new()).map_err(text)?;
    if !gone.is_empty() {
        s.warnings.push(tr!("masters not used: {}", "мастера не используются: {}", gone.join(", ")));
    }
    let old = p.records().iter().filter(|r| r.header.form_version < 44).count();
    if old > 0 {
        s.warnings.push(tr!("records with a form version below 44: {old}",
            "записей с form version меньше 44: {old}"));
    }
    if p.flags().has(RecordFlags::LOCALIZED) && j.tables.as_ref().is_some_and(|t| !t.missing.is_empty()) {
        s.errors.push(tr!("the plugin is localized, but there are no {} string tables",
            "плагин локализован, нет таблиц строк языка {}", j.c.language));
    }
    Ok(())
}

fn records(j: &Job, s: &mut Section) -> Result<(), String> {
    let o = openck_ops::check::Options {
        strings: j.tables.as_ref(),
        editor_ids: true,
    };
    let r = openck_ops::check::check(&j.c.set, j.c.p, &o);
    for i in &r.issues {
        match i.severity() {
            openck_ops::check::Severity::Error => s.errors.push(i.to_string()),
            openck_ops::check::Severity::Warning => s.warnings.push(i.to_string()),
            openck_ops::check::Severity::Info => {}
        }
    }
    s.info.push(tr!("{} notes", "сведений {}", r.count(openck_ops::check::Severity::Info)));
    Ok(())
}

fn clean(j: &Job, s: &mut Section) -> Result<(), String> {
    let t = crate::commands::all_tables(j.c)?;
    let look = |q: usize, r: [u8; 4], f: [u8; 4], id: u32| t[q].as_ref()?.lookup(r, f, id).map(<[u8]>::to_vec);
    let r = openck_ops::clean::analyze_with(&j.c.set, j.c.p, &openck_ops::clean::Compare { lstrings: Some(&look) });
    s.warnings.extend(r.itm.iter().map(|h| format!("ITM {}", j.name(j.own(h.local)))));
    s.errors.extend(r.udr.iter().map(|h| format!("UDR {}", j.name(j.own(h.local)))));
    // Deleted navmeshes are shown in the "Records" section.
    let n = r.deleted_navmesh.len();
    s.info.extend((n > 0).then(|| tr!("{n} deleted navmeshes, see 'Records'",
        "удалённых навмешей {n}, см. «Записи»")));
    Ok(())
}

fn scripts(j: &Job, s: &mut Section) -> Result<(), String> {
    let lib = openck_papyrus::pex::Library::new(&j.c.fs);
    let names = SetNames { set: &j.c.set, plugin: j.c.p, ids: &j.ids };
    let exists = |n: &str| j.c.fs.exists(&openck_papyrus::pex::pex_path(n));
    let mut n = 0;
    for r in j.c.plugin().records() {
        let f = r.fields().map_err(text)?;
        for x in f.iter().filter(|x| x.sig == openck_papyrus::vmad::VMAD) {
            n += 1;
            let at = j.name(j.own(r.form_id()));
            match openck_papyrus::vmad::Vmad::decode(&x.data, r.sig()) {
                Err(e) => s.errors.push(format!("{at}: {e}")),
                Ok(v) => {
                    use openck_papyrus::vmad::Problem as P;
                    let all = openck_papyrus::vmad::check(&v, &names, &exists).into_iter();
                    for p in all.chain(openck_papyrus::vmad::check_properties(&v, &names, &lib)) {
                        let hard = matches!(p, P::MissingScript(_) | P::MissingFragmentScript(_) | P::MissingForm { .. });
                        if hard { &mut s.errors } else { &mut s.warnings }.push(format!("{at}: {p}"));
                    }
                }
            }
        }
    }
    s.info.push(tr!("{n} records with scripts", "записей со скриптами {n}"));
    for (n, e) in lib.errors() {
        s.errors.push(format!("{n}.pex: {e}"));
    }
    Ok(())
}

fn quests(j: &Job, s: &mut Section) -> Result<(), String> {
    let d = openck_dialogue::quest::Dialogue::build(&j.c.set).map_err(text)?;
    for i in openck_dialogue::quest::check(&j.c.set, &d, Some(j.c.p)).map_err(text)? {
        s.warnings.push(format!("{}: {:?}", j.name(i.form), i.problem));
    }
    Ok(())
}

fn seq(j: &Job, s: &mut Section) -> Result<(), String> {
    let want = openck_dialogue::seq::quests(j.c.plugin()).map_err(text)?;
    s.info.push(tr!("Start Game Enabled quests: {}", "квестов Start Game Enabled: {}", want.len()));
    match j.c.fs.read(&openck_dialogue::seq::path(j.c.name())).map_err(text)? {
        None if want.is_empty() => {}
        None => s.errors.push(pick("there is no SEQ file: openck seq -o folder",
            "файла SEQ нет: openck seq -o папка").into()),
        Some(b) => {
            let d = openck_dialogue::seq::diff(&want, &openck_dialogue::seq::decode(&b).map_err(text)?);
            s.errors.extend(d.missing.iter().map(|x| tr!("the SEQ lacks {}", "в SEQ нет {}", j.name(j.own(*x)))));
            s.warnings.extend(d.extra.iter().map(|x| tr!("extra in the SEQ: {}",
                "в SEQ лишний {}", j.name(j.own(*x)))));
        }
    }
    Ok(())
}

fn voice(j: &Job, s: &mut Section) -> Result<(), String> {
    let sp = openck_dialogue::voice::Speakers::build(&j.c.set);
    let r = openck_dialogue::voice::Report::build(&j.c.set, &j.c.fs, &sp, Some(&[j.c.p]));
    s.info.push(tr!("{} responses, {} without lip sync", "реплик {}, без губ {}", r.lines.len(), r.no_lip.len()));
    let (missing, silent) = crate::commands::split_silent(j.c, &r.missing, &r.lines)?;
    s.info.push(tr!("{silent} with empty text and no file (not needed), {} extra files",
        "с пустым текстом и без файла (не нужен) {silent}, лишних файлов {}", r.extra.len()));
    s.warnings.extend(missing.iter().map(|p| tr!("missing {p}", "нет {p}")));
    // Extra files by response: one extra response is present for every voice type.
    let mut by: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
    for p in &r.extra {
        let mut it = p.rsplit(['\\', '/']);
        let (file, voice) = (it.next().unwrap_or(p), it.next().unwrap_or(""));
        by.entry(file).or_default().push(voice);
    }
    s.warnings.extend(by.iter().map(|(f, v)| tr!("extra {f}: {}", "лишний {f}: {}", v.join(", "))));
    Ok(())
}

fn user(j: &Job, x: &openck_ops::assets::User) -> String {
    match x {
        openck_ops::assets::User::Record(q, id, _) => j.name(j.c.set.to_global(*q, *id)),
        openck_ops::assets::User::File(f) => f.clone(),
    }
}

fn assets(j: &Job, s: &mut Section) -> Result<(), String> {
    let own = crate::commands::owned(j.c);
    let u = openck_ops::assets::Usage::build(&j.c.set, &j.c.fs, &own).map_err(text)?;
    let mine = |x: &openck_ops::assets::User| match x {
        openck_ops::assets::User::Record(q, ..) => *q == j.c.p,
        openck_ops::assets::User::File(f) => own.binary_search(f).is_ok(),
    };
    for m in u.missing(&j.c.fs, mine) {
        // The file is requested only by a model that nobody names itself.
        let dead = |x: &openck_ops::assets::User| match x {
            openck_ops::assets::User::File(f) => u.classify(&j.c.fs, f) == openck_ops::assets::Status::Unused,
            _ => false,
        };
        match m.users.iter().find(|x| !dead(x)) {
            Some(x) => s.errors.push(tr!("missing {} ← {}", "нет {} ← {}", m.path, user(j, x))),
            None => s.warnings.push(tr!("missing {} ← {}, which nothing names",
                "нет {} ← {}, который никто не называет", m.path, user(j, &m.users[0]))),
        }
    }
    s.errors.extend(u.broken.iter().map(|(p, w)| tr!("damaged {p}: {w}", "повреждён {p}: {w}")));
    s.info.push(tr!("{} files of the mod in archives", "файлов мода в архивах {}", own.len()));
    Ok(())
}

fn world(j: &Job, s: &mut Section) -> Result<(), String> {
    for p in openck_world::check::check(&j.world, &j.c.set, &[j.c.p]) {
        s.warnings.push(format!("{}: {p:?}", j.name(p.reference())));
    }
    Ok(())
}

fn interiors(j: &Job, s: &mut Section) -> Result<(), String> {
    let mut bare = 0;
    for c in j.world.interiors().into_iter().filter(|c| c.plugin == j.c.p && !c.deleted) {
        let at = j.name(c.id);
        for (id, p) in openck_world::rooms::Rooms::of_cell(&j.world, &j.c.set, c.id).check(&j.c.set) {
            s.warnings.push(format!("{at}, {id}: {p:?}"));
        }
        if let Some((_, _, v)) = openck_world::lighting::of_cell(&j.c.set, c.id) {
            // Inheritance without a template is normal: 23 of the 24 template-less Skyrim.esm interiors are like this.
            for p in v {
                match p {
                    openck_world::lighting::Problem::NoTemplate => bare += 1,
                    p => s.warnings.push(tr!("{at}: lighting {p:?}", "{at}: освещение {p:?}")),
                }
            }
        }
    }
    s.info.push(tr!("{bare} without a lighting template", "без шаблона освещения {bare}"));
    for c in j.world.cells.values() {
        for o in openck_world::occlusion::of_cell(&j.world, &j.c.set, c.id).into_iter().filter(|o| j.world.refs[&o.id].plugin == j.c.p && o.stale()) {
            s.warnings.push(tr!("{}: the occlusion plane was moved but its XOCP is old: the game will hide the wrong place",
                "{}: плоскость окклюзии сдвинута, а XOCP прежний: игра закроет не то место", j.name(o.id)));
        }
    }
    Ok(())
}

fn navmesh(j: &Job, s: &mut Section) -> Result<(), String> {
    for p in openck_world::navmesh::check::check(&j.world, &j.c.set, Some(j.c.p)) {
        use openck_world::navmesh::check::Kind as K;
        let hard = matches!(p.kind, K::Unreadable(_) | K::BadVertex { .. } | K::BadEdge { .. } | K::BadLinkIndex { .. });
        if hard { &mut s.errors } else { &mut s.warnings }.push(format!("{}: {:?}", j.name(p.navmesh), p.kind));
    }
    Ok(())
}

fn land(j: &Job, s: &mut Section) -> Result<(), String> {
    let exists = |m: &str| j.c.fs.exists(&format!("meshes\\{}", m.trim_start_matches("meshes\\")));
    for p in openck_world::land::check::check(&j.world, &j.c.set, Some(j.c.p), Some(&exists)) {
        s.warnings.push(format!("{}: {:?}", j.name(p.record), p.kind));
    }
    Ok(())
}

fn facegen(j: &Job, s: &mut Section) -> Result<(), String> {
    for p in openck_facegen::check::check(&j.c.set, &j.c.fs, Some(j.c.p)) {
        let at = p.npc.map_or(String::new(), |g| j.name(g));
        let hard = matches!(p.kind, openck_facegen::check::Kind::Missing(_));
        if hard { &mut s.errors } else { &mut s.warnings }.push(format!("{at}: {:?}", p.kind));
    }
    Ok(())
}

fn lod(j: &Job, s: &mut Section) -> Result<(), String> {
    for p in openck_lod::check::check_statics(&j.c.set, &j.c.fs, Some(j.c.p)).map_err(text)? {
        let at = match &p.subject {
            openck_lod::check::Subject::Form(g) => j.name(*g),
            x => format!("{x:?}"),
        };
        s.warnings.push(format!("{at}: {:?}", p.kind));
    }
    Ok(())
}

fn logic(j: &Job, s: &mut Section) -> Result<(), String> {
    use openck_logic::{conditions, package::Package, perk::Perk};
    for r in j.c.plugin().records() {
        let f = r.fields().map_err(text)?;
        let at = || j.name(j.own(r.form_id()));
        match conditions::bad_counts(&f) {
            Err(e) => s.errors.push(tr!("{}: the conditions cannot be read: {e}",
                "{}: условия не читаются: {e}", at())),
            Ok(v) => s.errors.extend(v.into_iter().map(|(_, a, b)| tr!("{}: CITC {a}, {b} conditions",
                "{}: CITC {a}, условий {b}", at()))),
        }
        match &r.sig().0 {
            b"PERK" => match Perk::read(&f) {
                Err(e) => s.errors.push(format!("{}: {e}", at())),
                Ok(p) => s.warnings.extend(p.check().into_iter().map(|(i, p)| tr!("{}: effect {i}: {p:?}",
                    "{}: эффект {i}: {p:?}", at()))),
            },
            b"PACK" => match Package::read(&f) {
                Err(e) => s.errors.push(format!("{}: {e}", at())),
                Ok(p) => {
                    if !p.count_ok() {
                        s.errors.push(tr!("{}: the number of input data in PKCU is wrong",
                            "{}: число входных данных в PKCU неверно", at()));
                    }
                    let t = (!p.is_template()).then(|| j.c.set.winner(j.own(p.template))).flatten();
                    let t = t.and_then(|(_, r)| Package::read(&r.fields().ok()?).ok());
                    if let Some(t) = t.filter(|t| t.version != p.version) {
                        s.warnings.push(tr!("{}: the template has version {}, the package was built by version {}",
                            "{}: версия шаблона {}, пакет разложен по {}", at(), t.version, p.version));
                    }
                }
            },
            _ => {}
        }
    }
    Ok(())
}

fn esl(j: &Job, s: &mut Section) -> Result<(), String> {
    let e = openck_ops::esl::check(&j.c.set, j.c.p);
    s.info.push(tr!("{} own forms, fit for light without renumbering: {}",
        "своих форм {}, под light без перенумерации: {}", e.own, if e.ready() { pick("yes",
        "да") } else { pick("no",
        "нет") }));
    if e.already_light && !e.out_of_range.is_empty() {
        s.errors.push(tr!("the plugin is light, but {} forms are out of range",
            "плагин light, а форм вне диапазона {}", e.out_of_range.len()));
    }
    Ok(())
}

pub fn run(a: &Args) -> Result<bool, String> {
    let c = Ctx::load(a, &[a.arg(0, pick("the plugin", "плагин"))?])?;
    let tables = match c.plugin().flags().has(RecordFlags::LOCALIZED) {
        true => Some(PluginStrings::load(&c.fs, c.name(), &c.language).map_err(text)?),
        false => None,
    };
    let job = Job {
        world: openck_world::World::build(&c.set).map_err(text)?,
        ids: EditorIds::build(&c.set),
        c: &c,
        tables,
    };
    // The checks are independent; a failed one does not hide the others.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let one = || {
        let mut out = Vec::new();
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some((en, ru, f)) = CHECKS.get(i) else { return out };
            let mut s = Section { name: pick(en, ru), ..Section::default() };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&job, &mut s)));
            s.failed = match r {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e),
                Err(_) => Some(pick("the check failed (an error of the program)",
                    "проверка упала (ошибка программы)").into()),
            };
            out.push((i, s));
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(6);
    let mut all: Vec<(usize, Section)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads).map(|_| s.spawn(one)).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    all.sort_by_key(|x| x.0);
    let lost = all.len() != CHECKS.len();
    let errors: usize = all.iter().map(|x| x.1.errors.len()).sum();
    let warnings: usize = all.iter().map(|x| x.1.warnings.len()).sum();
    let failed = all.iter().filter(|x| x.1.failed.is_some()).count();
    let n = a.limit()?;
    println!("{}", tr!("{}: {errors} errors, {warnings} warnings, {failed} checks not done",
        "{}: ошибок {errors}, предупреждений {warnings}, не выполнено проверок {failed}", c.name()));
    for (_, s) in &all {
        let mark = if s.failed.is_some() {
            pick("NOT DONE", "НЕ ВЫПОЛНЕНО")
        } else if !s.errors.is_empty() {
            pick("ERRORS", "ОШИБКИ")
        } else if !s.warnings.is_empty() {
            pick("look", "смотреть")
        } else {
            pick("clean", "чисто")
        };
        println!("{}", tr!("{:<18} {mark:<13} {} errors, {} warnings. {}",
            "{:<18} {mark:<13} ошибок {}, предупреждений {}. {}", s.name, s.errors.len(), s.warnings.len(), s.info.join("; ")));
        if let Some(f) = &s.failed {
            println!("  {f}");
        }
        for (kind, v) in [(pick("error", "ошибка"), &s.errors), (pick("warning", "внимание"), &s.warnings)] {
            v.iter().take(n.min(if a.has("--limit") { n } else { 5 })).for_each(|x| println!("  {kind}: {x}"));
        }
    }
    if a.has("-o") {
        let mut t = tr!("# {}\n\n{errors} errors, {warnings} warnings, {failed} checks not done.\n",
            "# {}\n\nОшибок {errors}, предупреждений {warnings}, не выполнено проверок {failed}.\n", c.name());
        for (_, s) in &all {
            let _ = write!(t, "\n## {}\n\n{}\n", s.name, s.info.join("; "));
            if let Some(f) = &s.failed {
                let _ = write!(t, "{}", tr!("\n**Not done:** {f}\n", "\n**Не выполнено:** {f}\n"));
            }
            for (kind, v) in [(pick("Errors", "Ошибки"), &s.errors), (pick("Warnings", "Предупреждения"), &s.warnings)] {
                if !v.is_empty() {
                    let _ = write!(t, "\n{kind}: {}\n\n", v.len());
                    v.iter().for_each(|x| t.push_str(&format!("- {}\n", x.replace(['\r', '\n'], " "))));
                }
            }
        }
        write_file(a, &a.out()?, t.as_bytes())?;
    }
    if lost {
        return Err(pick("some of the checks are lost", "часть проверок потеряна").into());
    }
    if failed > 0 {
        return Err(tr!("checks not done: {failed}", "не выполнено проверок: {failed}"));
    }
    Ok(errors == 0)
}
