//! Commands. They return `true` if there are no findings.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use openck_data::PluginStrings;
use openck_esp::{FormId, Plugin, RecordFlags, Sig};
use openck_edit::forms::replace::{Filter, Op, What};
use openck_history::History;
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;

use crate::{Args, Ctx, text, write_file};

type Res = Result<bool, String>;

pub fn run(cmd: &str, a: &Args) -> Res {
    match cmd {
        "release" => crate::release::run(a),
        "info" => info(a),
        "check" => check(a),
        "quests" => quests(a),
        "esl" => esl(a),
        "seq" => seq(a),
        "voice" => voice(a),
        "assets" => assets(a),
        "uses" => uses(a),
        "find" => find(a),
        "diff" => diff(a),
        "clean" => clean(a),
        "upgrade" => upgrade(a),
        "masters" => masters(a),
        "replace" => replace(a),
        "navgen" => navgen(a),
        "region" => region(a),
        "psc" => psc(a),
        "merge" => merge(a),
        "pack" => pack(a),
        "tr-export" => tr_export(a),
        "tr-import" => tr_import(a),
        "dialogue" => dialogue(a),
        _ => Err(tr!("unknown command '{cmd}'; for the list run openck --help",
            "неизвестная команда «{cmd}»; список — openck --help")),
    }
}

fn load(a: &Args) -> Result<Ctx, String> {
    Ctx::load(a, &[a.arg(0, pick("the plugin", "плагин"))?])
}

/// A list with a length limit.
fn list<T>(a: &Args, items: &[T], show: impl Fn(&T) -> String) -> Result<(), String> {
    let n = a.limit()?;
    items.iter().take(n).for_each(|x| println!("  {}", show(x)));
    if items.len() > n {
        println!("{}", tr!("  … {} more (--limit 0 shows all)", "  … ещё {} (--limit 0 — все)", items.len() - n));
    }
    Ok(())
}

/// Save a plugin: the header is recomputed from the set's masters. If there are no edits, the file is not written.
fn save(a: &Args, c: &Ctx, mut p: Plugin) -> Res {
    if p.to_bytes() == c.plugin().to_bytes() {
        println!("{}", tr!("there is nothing to change, no file is written", "менять нечего, файл не записан"));
        return Ok(true);
    }
    // Master indices of the result may have shifted: look them up by name.
    let masters: Vec<Option<usize>> = p.masters().iter().map(|m| c.set.position(m)).collect();
    let deleted: HashSet<FormId> = p
        .records()
        .into_iter()
        .filter(|r| r.header.flags.has(RecordFlags::DELETED))
        .map(|r| r.form_id())
        .collect();
    // Like PluginSet::refresh_header: only deleted records without an original drop out of ONAM.
    p.refresh_header(|id| {
        let original = masters.get(usize::from(id.master_index())).copied().flatten().is_some_and(|m| {
            let g = GlobalId(c.set.plugins[m].entry.slot.global(id.0 & 0x00FF_FFFF));
            c.set.chain(g).first().is_some_and(|q| *q < c.p)
        });
        original || !deleted.contains(&id)
    });
    // Before writing, read it back: a broken file must not reach the disk.
    let bytes = p.to_bytes();
    let again = Plugin::parse(bytes.clone().into()).map_err(|e| tr!("the result cannot be read: {e}",
        "результат не читается: {e}"))?;
    if again.to_bytes() != bytes {
        return Err(pick("the result reads back differently from what was written",
            "результат читается не так, как записан").into());
    }
    write_file(a, &a.out()?, &bytes)?;
    Ok(true)
}

fn tables(c: &Ctx, q: usize) -> Result<PluginStrings, String> {
    PluginStrings::load(&c.fs, &c.set.plugins[q].entry.name, &c.language).map_err(text)
}

pub fn all_tables(c: &Ctx) -> Result<Vec<Option<PluginStrings>>, String> {
    (0..c.set.plugins.len())
        .map(|q| match c.set.plugins[q].plugin.flags().has(RecordFlags::LOCALIZED) {
            true => tables(c, q).map(Some),
            false => Ok(None),
        })
        .collect()
}

fn edid(p: &Plugin, id: FormId) -> String {
    let f = p.find_record(id).and_then(|r| r.fields().ok()).unwrap_or_default();
    f.iter()
        .find(|f| f.sig.0 == *b"EDID")
        .map(|f| String::from_utf8_lossy(&f.data).trim_end_matches('\0').to_string())
        .unwrap_or_default()
}

fn info(a: &Args) -> Res {
    let c = load(a)?;
    let p = c.plugin();
    let h = p.hedr();
    println!("{}: form version {}, HEDR {:.2}", c.name(), p.header.header.form_version, h.as_ref().map_or(0.0, |h| h.version()));
    println!("{}", tr!("master {}, light {}, localized {}",
        "master {}, light {}, локализован {}", p.is_master(), p.is_light(), p.flags().has(RecordFlags::LOCALIZED)));
    println!("{}", tr!("masters: {}", "мастера: {}", p.masters().join(", ")));
    let own = p.masters().len();
    let mut by: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    let mut versions: BTreeMap<u16, usize> = BTreeMap::new();
    for r in p.records() {
        by.entry(r.sig().to_string()).or_default()[usize::from(usize::from(r.form_id().master_index()) < own)] += 1;
        *versions.entry(r.header.form_version).or_default() += 1;
    }
    println!("{}", tr!("{} records (own / override):", "записей {} (своих / override):", p.records().len()));
    for (s, [n, o]) in by {
        println!("  {s} {n} / {o}");
    }
    println!("{}", tr!("form version of the records: {versions:?}", "form version записей: {versions:?}"));
    Ok(true)
}

fn check(a: &Args) -> Res {
    let c = load(a)?;
    let t = match c.plugin().flags().has(RecordFlags::LOCALIZED) {
        true => Some(tables(&c, c.p)?),
        false => None,
    };
    let o = openck_ops::check::Options {
        strings: t.as_ref(),
        editor_ids: true,
    };
    let r = openck_ops::check::check(&c.set, c.p, &o);
    for (s, what, n) in r.summary() {
        println!("{s:?} {what}: {n}");
    }
    let shown: Vec<_> = r
        .issues
        .iter()
        .filter(|i| a.has("--verbose") || i.severity() != openck_ops::check::Severity::Info)
        .collect();
    list(a, &shown, |i| i.to_string())?;
    println!("{}", tr!("{} records, can be saved: {}", "записей {}, можно сохранять: {}", r.records, r.can_save()));
    Ok(r.issues.iter().all(|i| i.severity() == openck_ops::check::Severity::Info))
}

fn quests(a: &Args) -> Res {
    let c = load(a)?;
    let d = openck_dialogue::quest::Dialogue::build(&c.set).map_err(text)?;
    let v = openck_dialogue::quest::check(&c.set, &d, Some(c.p)).map_err(text)?;
    list(a, &v, |i| {
        let l = c.set.to_local(c.p, i.form).unwrap_or(FormId(i.form.0));
        format!("{} {l} {} — {:?}", i.sig, edid(c.plugin(), l), i.problem)
    })?;
    println!("{}", tr!("issues: {}", "замечаний {}", v.len()));
    Ok(v.is_empty())
}

fn esl(a: &Args) -> Res {
    let c = load(a)?;
    let e = openck_ops::esl::check(&c.set, c.p);
    println!("{}", tr!("own forms: {}, outside the light range: {}",
        "своих форм {}, вне диапазона light {}", e.own, e.out_of_range.len()));
    if !e.new_cells.is_empty() {
        println!("{}", tr!("new cells: {}; the game sometimes has errors with them in light plugins",
            "новых ячеек {}: у light-плагинов с ними бывают ошибки игры", e.new_cells.len()));
    }
    if !e.dependents.is_empty() {
        println!("{}", tr!("plugins that depend on this one: {}", "от плагина зависят: {}", e.dependents.join(", ")));
    }
    println!("{}", tr!("to be renumbered: {} NPCs with FaceGen, {} voiced responses",
        "под перенумерацию: NPC с FaceGen {}, реплик с озвучкой {}", e.renumbered_npcs.len(), e.renumbered_infos.len()));
    if !a.has("-o") {
        return Ok(e.out_of_range.is_empty());
    }
    let r = openck_ops::esl::convert(c.plugin()).map_err(text)?;
    println!("{}", tr!("renumbered: {}", "перенумеровано {}", r.renumbered.len()));
    save(a, &c, r.plugin)
}

fn seq(a: &Args) -> Res {
    let c = load(a)?;
    let want = openck_dialogue::seq::quests(c.plugin()).map_err(text)?;
    println!("{}", tr!("Start Game Enabled quests: {}", "квестов Start Game Enabled: {}", want.len()));
    list(a, &want, |x| format!("{x} {}", edid(c.plugin(), *x)))?;
    let have = match c.fs.read(&openck_dialogue::seq::path(c.name())).map_err(text)? {
        None => {
            println!("{}", tr!("there is no SEQ", "SEQ нет"));
            want.is_empty()
        }
        Some(b) => {
            let d = openck_dialogue::seq::diff(&want, &openck_dialogue::seq::decode(&b).map_err(text)?);
            println!("{}", tr!("SEQ: {} missing, {} extra, different order: {}",
                "SEQ: не хватает {}, лишних {}, порядок другой: {}", d.missing.len(), d.extra.len(), d.reordered));
            d.missing.is_empty() && d.extra.is_empty()
        }
    };
    if a.has("-o") && !want.is_empty() {
        let path = a.out()?.join(openck_dialogue::seq::path(c.name()).replace('\\', "/"));
        write_file(a, &path, &openck_dialogue::seq::encode(&want))?;
        return Ok(true);
    }
    Ok(have)
}

/// Splits "missing file" into real ones and those where the response text is empty: nothing to say, no file needed.
pub fn split_silent(c: &Ctx, missing: &[openck_dialogue::voice::Missing], lines: &[openck_dialogue::voice::Line]) -> Result<(Vec<String>, usize), String> {
    let t = all_tables(c)?;
    let silent = |m: &openck_dialogue::voice::Missing| -> Option<bool> {
        let (q, r) = c.set.winner(lines[m.line].info)?;
        let f = r.fields().ok()?;
        let at = f.iter().position(|f| f.sig.0 == *b"TRDT" && f.data.get(12) == Some(&m.response))?;
        let next = f[at + 1..].iter().take_while(|f| f.sig.0 != *b"TRDT").find(|f| f.sig.0 == *b"NAM1")?;
        let text = match &t[q] {
            None => &next.data[..],
            Some(t) => match u32::from_le_bytes(next.data.get(..4)?.try_into().ok()?) {
                0 => &[],
                id => t.lookup(*b"INFO", *b"NAM1", id)?,
            },
        };
        Some(text.iter().all(|b| *b == 0 || b.is_ascii_whitespace()))
    };
    let out: Vec<String> = missing.iter().filter(|m| silent(m) != Some(true)).map(|m| m.path.clone()).collect();
    let n = missing.len() - out.len();
    Ok((out, n))
}

fn voice(a: &Args) -> Res {
    let c = load(a)?;
    let sp = openck_dialogue::voice::Speakers::build(&c.set);
    let r = openck_dialogue::voice::Report::build(&c.set, &c.fs, &sp, Some(&[c.p]));
    let (m, silent) = split_silent(&c, &r.missing, &r.lines)?;
    println!("{}", tr!("{} responses, {} files missing, {} extra, {} without lip sync",
        "реплик {}, файлов не хватает {}, лишних {}, без губ {}", r.lines.len(), m.len(), r.extra.len(), r.no_lip.len()));
    if silent > 0 {
        println!("{}", tr!("with empty text and no file (not needed): {silent}",
            "с пустым текстом и без файла (не нужен): {silent}"));
    }
    list(a, &m, |p| tr!("missing {p}", "нет {p}"))?;
    list(a, &r.extra, |p| tr!("extra {p}", "лишний {p}"))?;
    Ok(m.is_empty() && r.extra.is_empty())
}

/// The plugin's archive files.
pub fn owned(c: &Ctx) -> Vec<String> {
    let stem = c.name().rsplit_once('.').map_or(c.name(), |x| x.0);
    openck_ops::assets::owned(&c.fs, &[&format!("{stem}.bsa"), &format!("{stem} - Textures.bsa")], false)
}

fn assets(a: &Args) -> Res {
    let c = load(a)?;
    let own = owned(&c);
    let u = openck_ops::assets::Usage::build(&c.set, &c.fs, &own).map_err(text)?;
    let mine = |x: &openck_ops::assets::User| match x {
        openck_ops::assets::User::Record(q, ..) => *q == c.p,
        openck_ops::assets::User::File(f) => own.binary_search(f).is_ok(),
    };
    let m = u.missing(&c.fs, mine);
    println!("{}", tr!("{} files of the mod in archives, {} named but missing",
        "файлов мода в архивах {}, названо и нет {}", own.len(), m.len()));
    list(a, &m, |m| tr!("missing {} ← {:?}", "нет {} ← {:?}", m.path, m.users[0]))?;
    for (p, why) in &u.broken {
        println!("{}", tr!("  damaged {p}: {why}", "  повреждён {p}: {why}"));
    }
    let mut ok = m.is_empty() && u.broken.is_empty();
    if a.has("--unused") {
        let v = u.unused_deep(&c.fs, &own);
        println!("{}", tr!("not named by anything: {} (a script may build the name itself, so check)",
            "никто не называет: {} (скрипт мог собрать имя сам — проверьте)", v.len()));
        list(a, &v, String::clone)?;
        ok &= v.is_empty();
    }
    if a.has("--dups") {
        let v = openck_ops::assets::duplicates(&c.fs, &own).map_err(text)?;
        println!("{}", tr!("groups of identical files: {}", "групп одинаковых файлов: {}", v.len()));
        list(a, &v, |g| g.join(" = "))?;
    }
    Ok(ok)
}

fn uses(a: &Args) -> Res {
    let c = load(a)?;
    let g = c.form(a.arg(1, pick("the form", "форма"))?)?;
    let idx = openck_ops::refs::RefIndex::build(&c.set, openck_ops::refs::Scope::Winners);
    let u = idx.uses(g);
    list(a, u, |r| {
        let l = &c.set.plugins[r.plugin as usize];
        let local = c.set.to_local(r.plugin as usize, r.form).unwrap_or(FormId(r.form.0));
        let sig = l.plugin.find_record(local).map_or(String::new(), |r| r.sig().to_string());
        format!("{} {sig} {local} {}", l.entry.name, edid(&l.plugin, local))
    })?;
    println!("{}", tr!("used by: {}", "ссылаются: {}", u.len()));
    Ok(true)
}

fn find(a: &Args) -> Res {
    let c = load(a)?;
    let mut q = openck_edit::find::Query::new(a.arg(1, pick("the text", "текст"))?);
    q.match_case = a.has("--case");
    q.whole_word = a.has("--word");
    let i = openck_edit::find::TextIndex::build(&c.set, Some(&c.fs), &c.language).map_err(text)?;
    let hits: Vec<_> = i.find(&q).into_iter().filter(|e| a.has("--all") || e.plugin == c.p).collect();
    list(a, &hits, |e| {
        let t: String = e.text.chars().take(100).collect();
        format!("{} {} {} {:?} {}: {}", c.set.plugins[e.plugin].entry.name, e.sig, e.form, e.kind, e.name, t.replace(['\r', '\n'], " "))
    })?;
    println!("{}", tr!("found: {}", "найдено {}", hits.len()));
    Ok(true)
}

fn diff(a: &Args) -> Res {
    let open = |i, w| -> Result<Plugin, String> {
        let s = a.arg(i, w)?;
        let path = match Path::new(s).is_file() {
            true => PathBuf::from(s),
            false => crate::game(a)?.join("Data").join(s),
        };
        Plugin::open(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let (x, y) = (open(0, pick("plugin A", "плагин A"))?, open(1, pick("plugin B", "плагин B"))?);
    let map = |p: &Plugin| -> BTreeMap<FormId, openck_esp::Record> {
        p.records().into_iter().map(|r| (r.form_id(), r.clone())).collect()
    };
    let (mx, my) = (map(&x), map(&y));
    let mut st: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    for (id, r) in &mx {
        match my.get(id) {
            None => st.entry(r.sig().to_string()).or_default()[0] += 1,
            Some(q) => {
                let same = r.header.flags == q.header.flags
                    && r.decompressed().map_err(text)? == q.decompressed().map_err(text)?;
                if !same {
                    st.entry(r.sig().to_string()).or_default()[1] += 1;
                }
            }
        }
    }
    for (id, r) in &my {
        if !mx.contains_key(id) {
            st.entry(r.sig().to_string()).or_default()[2] += 1;
        }
    }
    for (s, [gone, changed, new]) in &st {
        println!("{}", tr!("  {s}: {changed} changed, {gone} only in A, {new} only in B",
            "  {s}: изменено {changed}, только в A {gone}, только в B {new}"));
    }
    println!("{}", tr!("{} (by fields: esp-diff)",
        "{} (по полям — esp-diff)", if st.is_empty() { pick("the records are the same",
        "записи одинаковы") } else { pick("there are differences",
        "есть отличия") }));
    Ok(st.is_empty())
}

fn clean(a: &Args) -> Res {
    let c = load(a)?;
    let t = all_tables(&c)?;
    let look = |q: usize, r: [u8; 4], s: [u8; 4], id: u32| -> Option<Vec<u8>> {
        t[q].as_ref()?.lookup(r, s, id).map(<[u8]>::to_vec)
    };
    let cmp = openck_ops::clean::Compare { lstrings: Some(&look) };
    let r = openck_ops::clean::analyze_with(&c.set, c.p, &cmp);
    println!("{}", tr!("ITM: {}, UDR: {}, deleted navmeshes: {}",
        "ITM {}, UDR {}, удалённых навмешей {}", r.itm.len(), r.udr.len(), r.deleted_navmesh.len()));
    let show = |h: &openck_ops::clean::Hit| format!("{} {} {}", h.sig, h.local, edid(c.plugin(), h.local));
    list(a, &r.itm, |h| format!("ITM {}", show(h)))?;
    list(a, &r.udr, |h| format!("UDR {}", show(h)))?;
    if !a.has("-o") {
        return Ok(r.itm.is_empty() && r.udr.is_empty());
    }
    let (p, _) = openck_ops::clean::clean(&c.set, &r).map_err(text)?;
    save(a, &c, p)
}

fn upgrade(a: &Args) -> Res {
    let c = load(a)?;
    let mut p = c.plugin().clone();
    let localized = p.flags().has(RecordFlags::LOCALIZED);
    let (mut n, mut refused) = (0, Vec::new());
    p.for_each_record_mut(|r| match openck_edit::forms::upgrade::upgrade(r, localized) {
        Ok(Some(_)) => n += 1,
        Ok(None) => {}
        Err(e) => refused.push(e.to_string()),
    });
    println!("{}", tr!("converted: {n}, refused: {} (those records are left as they were)",
        "переведено {n}, отказов {} (записи остались как были)", refused.len()));
    list(a, &refused, String::clone)?;
    match a.has("-o") {
        true => save(a, &c, p),
        false => Ok(n == 0 && refused.is_empty()),
    }
}

fn masters(a: &Args) -> Res {
    let c = load(a)?;
    let mut p = c.plugin().clone();
    let gone = openck_edit::forms::remove_unused_masters(&mut p, &mut History::new()).map_err(text)?;
    println!("{}", tr!("not used: {}", "не используются: {}", if gone.is_empty() { pick("none", "нет").into() } else { gone.join(", ") }));
    match a.has("-o") {
        true => save(a, &c, p),
        false => Ok(gone.is_empty()),
    }
}

/// Check Papyrus sources without the compiler: `.psc` files, folders or script names.
fn psc(a: &Args) -> Res {
    let data = crate::game(a)?.join("Data");
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut names = Vec::new();
    for k in 0.. {
        let Ok(s) = a.arg(k, pick("the script", "скрипт")) else { break };
        let p = Path::new(s);
        let files: Vec<PathBuf> = match p.is_dir() {
            true => std::fs::read_dir(p).map_err(|e| format!("{s}: {e}"))?.flatten().map(|e| e.path()).collect(),
            false if p.is_file() => vec![p.to_path_buf()],
            false if p.components().count() > 1 => return Err(tr!("{s}: no such file", "{s}: нет такого файла")),
            false => {
                names.push(s.to_string());
                continue;
            }
        };
        for f in files.iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("psc"))) {
            let dir = f.parent().unwrap_or(Path::new("")).to_path_buf();
            if !folders.contains(&dir) {
                folders.push(dir);
            }
            names.extend(f.file_stem().map(|n| n.to_string_lossy().into_owned()));
        }
    }
    if names.is_empty() {
        return Err(pick("which scripts: a name, a .psc file or a folder", "какие скрипты: имя, файл .psc или папка").into());
    }
    folders.extend([data.join("Scripts").join("Source"), data.join("Source").join("Scripts")]);
    let lib = openck_papyrus::psc::Library::new(&folders);
    names.sort();
    let (mut out, mut errors) = (Vec::new(), 0);
    for n in &names {
        let src = lib.get(n);
        for e in openck_papyrus::psc::check(&lib, n).errors {
            let (line, col) = src.as_ref().map_or((0, 0), |s| openck_papyrus::psc::line_col(&s.text, e.span.from));
            errors += usize::from(!e.warning);
            out.push(format!("{n}.psc({line},{col}): {}{e}", if e.warning { pick("warning:", "внимание: ") } else { "" }));
        }
    }
    println!("{}", tr!("{} scripts, {errors} errors, {} warnings",
        "скриптов {}, ошибок {errors}, предупреждений {}", names.len(), out.len() - errors));
    list(a, &out, String::clone)?;
    if a.has("-o") {
        let dir = a.out()?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let mut built = 0;
        for n in &names {
            let Some(src) = lib.get(n) else { continue };
            let modified = std::fs::metadata(&src.path).and_then(|m| m.modified()).ok();
            let modified = modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(now, |d| d.as_secs());
            // User and computer names are not written into the PEX.
            let stamp = openck_papyrus::psc::Stamp { compiled: now, modified, ..Default::default() };
            let Ok(p) = openck_papyrus::psc::compile(&lib, n, &stamp) else { continue };
            let bytes = p.encode();
            if openck_papyrus::pex::Pex::decode(&bytes).map(|p| p.encode()).as_ref() != Ok(&bytes) {
                return Err(tr!("{n}: the built PEX cannot be read back",
                    "{n}: собранный PEX не читается обратно"));
            }
            write_file(a, &dir.join(&src.script.name.text).with_extension("pex"), &bytes)?;
            built += 1;
        }
        println!("{}", tr!("built {built} of {}", "собрано {built} из {}", names.len()));
    }
    Ok(errors == 0)
}

/// A navmesh for the plugin's cells that do not have one.
fn navgen(a: &Args) -> Res {
    let mut c = load(a)?;
    let world = openck_world::World::build(&c.set).map_err(text)?;
    let mut cells = Vec::new();
    for k in 1.. {
        let Ok(s) = a.arg(k, pick("the cell", "ячейка")) else { break };
        cells.push(c.form(s)?);
    }
    if cells.is_empty() {
        let own = |g: &&openck_world::CellInfo| c.set.record(c.p, g.id).is_some() && !g.deleted && world.navmeshes_in(g.id).is_empty();
        cells = world.cells.values().filter(own).filter(|g| !matches!(g.kind, openck_world::CellKind::Persistent { .. })).map(|g| g.id).collect();
        cells.sort();
        println!("{}", tr!("cells of the plugin without a navmesh: {}", "ячеек плагина без навмеша: {}", cells.len()));
        list(a, &cells, |g| format!("{} {}", c.set.to_local(c.p, *g).unwrap_or(FormId(g.0)), world.cells[g].edid))?;
        return Ok(true);
    }
    let t = all_tables(&c)?;
    let look = |q: usize, r: Sig, s: Sig, id: u32| t[q].as_ref()?.lookup(r.0, s.0, id).map(<[u8]>::to_vec);
    let col = openck_world::collision::Collider::new(&c.set, &c.fs, &world);
    let mut ed = openck_world::navmesh::edit::Editor::new(&world, &c.set, c.p, Some(&look));
    // The parameters are the same as in the user's CK.
    let prefs = std::fs::read(crate::game(a)?.join("CreationKitPrefs.ini")).unwrap_or_default();
    let mut settings = openck_navgen::ck::Settings::from_prefs(&String::from_utf8_lossy(&prefs));
    if a.has("--current") {
        settings.version = openck_navgen::ck::Version::Current;
    }
    for g in &cells {
        let (soup, area, start) = openck_navgen::cell(&col, &world, &c.set, *g).map_err(text)?;
        let m = match a.has("--fit") {
            true => openck_navgen::build(&soup, area, &start, &openck_navgen::Params::default()),
            false => openck_navgen::build_ck(&soup, area, &settings),
        };
        let m = m.map_err(text)?;
        let name = world.cells.get(g).map_or("", |x| &x.edid);
        let b = openck_navgen::place(&mut ed, &world, &c.set, *g, &m, openck_navgen::Extras { soup: Some(&soup), ledges: a.has("--ledges"), ..Default::default() }).map_err(|e| format!("{name} {g}: {e}"))?;
        println!("{}", tr!("{name} {g}: {} triangles, {} doors, {} doors without a floor nearby, {} portals, {} under water, {} with cover, {} ledges",
            "{name} {g}: треугольников {}, дверей {}, дверей без пола рядом {}, порталов {}, под водой {}, с укрытием {}, уступов {}", b.triangles, b.doors, b.lost_doors, b.portals, b.water, b.cover, b.ledges));
    }
    if !a.has("-o") {
        return Ok(true);
    }
    let edits = ed.edits().map_err(text)?;
    let mut h = History::new();
    let mut p = c.plugin().clone();
    openck_world::navmesh::edit::apply(&mut h, &mut p, edits).map_err(text)?;
    let k = c.p;
    let source = std::mem::replace(&mut c.set.plugins[k].plugin, p.clone());
    let navi = openck_world::navmesh::rebuild::rebuild_navi(&c.set, k, Default::default()).map_err(text);
    c.set.plugins[k].plugin = source;
    openck_world::navmesh::rebuild::apply(&mut h, &mut p, navi?).map_err(text)?;
    println!("{}", tr!("preferred paths are not set; such a navmesh has not been tested in the game",
        "предпочтительные пути не расставляются; в игре такой навмеш не проверялся"));
    save(a, &c, p)
}

/// Place a region's objects by its RDOT.
fn region(a: &Args) -> Res {
    let c = load(a)?;
    let id = c.form(a.arg(1, pick("the region", "регион"))?)?;
    let seed = match a.value("--seed") {
        Some(s) => s.parse().map_err(|_| tr!("--seed: '{s}' is not a number", "--seed: «{s}» — не число"))?,
        None => 1,
    };
    let mut avoid = openck_world::region::objects::Avoid::default();
    for s in a.value("--avoid").unwrap_or("").split(',').filter(|s| !s.is_empty()) {
        match s.split_once('=').unwrap_or((s, "")) {
            ("roads", r) => avoid.roads = Some(if r.is_empty() { 256.0 } else { r.parse().map_err(|_| format!("--avoid: «{s}»"))? }),
            ("water", "") => avoid.water = true,
            ("refs", "") => avoid.refs = true,
            _ => return Err(tr!("--avoid: '{s}': roads, roads=N, water or refs is needed",
                "--avoid: «{s}» — нужно roads, roads=N, water, refs")),
        }
    }
    let world = openck_world::World::build(&c.set).map_err(text)?;
    let t = all_tables(&c)?;
    let look = |q: usize, r: Sig, s: Sig, id: u32| t[q].as_ref()?.lookup(r.0, s.0, id).map(<[u8]>::to_vec);
    let region = openck_world::region::edit::region(&c.set, c.p, id, Some(&look)).map_err(text)?;
    let rows = region.data.iter().find_map(|d| d.objects()).unwrap_or_default();
    if rows.is_empty() {
        return Err(pick("the region has no objects (RDOT)", "в регионе нет объектов (RDOT)").into());
    }
    let made = openck_world::region::objects::scatter(&c.set, &world, c.p, &region, &rows, seed, avoid).map_err(text)?;
    for (i, o) in rows.iter().enumerate() {
        println!("{}: {}", FormId(o.object), made.iter().filter(|m| m.row == i).count());
    }
    println!("{}", tr!("placed: {}; whether the CK places them this way is not checked: there are no samples",
        "поставлено {}; так ли расставляет CK, не проверялось: образцов нет", made.len()));
    if !a.has("-o") {
        return Ok(true);
    }
    let e = openck_world::region::objects::plan(&c.set, &world, c.p, &rows, &made, Some(&look)).map_err(text)?;
    let mut p = c.plugin().clone();
    openck_world::region::objects::apply(&mut History::new(), &mut p, e).map_err(text)?;
    save(a, &c, p)
}

fn replace(a: &Args) -> Res {
    let c = load(a)?;
    let mut to_type = None;
    let what = if let Some([f, t]) = a.values("--text") {
        What::Text {
            from: f.clone(),
            to: t.clone(),
            match_case: a.has("--case"),
            whole_word: a.has("--word"),
            paths: a.has("--paths"),
        }
    } else if let Some([f, t]) = a.values("--form").or(a.values("--base")) {
        to_type = c.set.winner(c.form(t)?).map(|(_, r)| r.sig());
        let (from, to) = (c.local(f)?, c.local(t)?);
        match a.has("--form") {
            true => What::Form { from, to },
            false => What::Base { from, to },
        }
    } else if let Some([field, op]) = a.values("--field") {
        let n = |s: &str| s.parse::<f64>().map_err(|_| tr!("--field: '{op}': =N, +N, -N or *N is needed",
            "--field: «{op}» — нужно =N, +N, -N или *N"));
        let op = match op.split_at_checked(1) {
            Some(("=", x)) => Op::Set(n(x)?),
            Some(("+", x)) => Op::Add(n(x)?),
            Some(("-", x)) => Op::Add(-n(x)?),
            Some(("*", x)) => Op::Mul(n(x)?),
            _ => return Err(tr!("--field: '{op}': =N, +N, -N or *N is needed",
                "--field: «{op}» — нужно =N, +N, -N или *N")),
        };
        What::Number { field: field.clone(), op }
    } else {
        return Err(pick("what to replace: --text, --form, --base or --field",
            "что заменить: --text, --form, --base или --field").into());
    };
    let mut types = Vec::new();
    for s in a.value("--type").unwrap_or("").split(',').filter(|s| !s.is_empty()) {
        types.push(Sig(s.as_bytes().try_into().map_err(|_| tr!("--type: '{s}' is not 4 characters",
            "--type: «{s}» — не 4 символа"))?));
    }
    let f = Filter {
        types,
        edid: a.value("--edid").unwrap_or("").into(),
        ..Filter::default()
    };
    let mut p = c.plugin().clone();
    let r = openck_edit::forms::replace::replace(&mut p, &mut History::new(), &what, &f, to_type).map_err(text)?;
    list(a, &r.hits, |h| format!("{} {} {} [{}] {}: {} → {}", h.sig, h.form, h.edid, h.sub, h.field, h.old, h.new))?;
    list(a, &r.skipped, |s| tr!("skipped {} {}: {}", "пропущено {} {}: {}", s.sig, s.form, s.why))?;
    println!("{}", tr!("{} replacements, {} skipped", "замен {}, пропущено {}", r.hits.len(), r.skipped.len()));
    match a.has("-o") && !r.hits.is_empty() {
        true => save(a, &c, p),
        false => Ok(r.skipped.is_empty()),
    }
}

fn merge(a: &Args) -> Res {
    let names: Vec<&str> = a.rest.iter().map(String::as_str).collect();
    if names.len() < 2 {
        return Err(pick("at least two plugins are needed to merge", "для слияния нужно хотя бы два плагина").into());
    }
    let c = Ctx::load(a, &names)?;
    let members: Vec<usize> = names
        .iter()
        .map(|n| {
            let n = Path::new(n).file_name().unwrap().to_string_lossy();
            c.set.position(&n).ok_or(tr!("{n}: not loaded", "{n}: не загрузился"))
        })
        .collect::<Result<_, _>>()?;
    let out = a.out()?;
    let name = out.file_name().ok_or(pick("-o: a file name is needed",
        "-o: нужно имя файла"))?.to_string_lossy().into_owned();
    if c.set.position(&name).is_some() {
        return Err(tr!("{name}: a plugin with this name takes part in the merge or is loaded",
            "{name}: плагин с таким именем участвует в слиянии или есть в наборе"));
    }
    let o = openck_ops::merge::Options {
        esm: name.to_lowercase().ends_with(".esm"),
        name,
        description: None,
    };
    let m = openck_ops::merge::merge_localized(&c.set, &c.fs, &members, &o, &openck_ops::merge::Mode::Auto).map_err(text)?;
    println!("{}", tr!("{} renumbered, {} conflicts", "перенумеровано {}, конфликтов {}", m.renumbered.len(), m.conflicts.len()));
    for (k, n) in openck_ops::merge::conflict_summary(&m) {
        println!("  {k}: {n}");
    }
    m.warnings.iter().for_each(|w| println!("{}", tr!("  warning: {w}", "  внимание: {w}")));
    if !m.dependents.is_empty() {
        println!("{}", tr!("  plugins that depend on the merged ones: {}",
            "  от участников зависят: {}", m.dependents.join(", ")));
    }
    let plan = openck_ops::merge::assets::plan(&c.set, &c.fs, &m);
    let dir = out.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let seq = openck_dialogue::seq::quests(&m.plugin).map_err(text)?;
    if !a.has("--no-assets") {
        // Check the whole destination first: half a merge is worse than nothing.
        let busy: Vec<PathBuf> = plan
            .moves
            .keys()
            .map(|to| dir.join(to.replace('\\', std::path::MAIN_SEPARATOR_STR)))
            .filter(|p| p.exists())
            .collect();
        if !busy.is_empty() && !a.has("--force") {
            list(a, &busy, |p| tr!("already exists: {}", "уже есть {}", p.display()))?;
            return Err(pick("the assets would land on existing files; to overwrite them use --force",
                "ресурсы легли бы поверх существующих файлов; чтобы перезаписать — --force").into());
        }
        let data = c.fs.layers.iter().filter_map(|l| std::fs::canonicalize(l).ok());
        std::fs::create_dir_all(dir).map_err(text)?;
        let me = std::fs::canonicalize(dir).map_err(text)?;
        if data.into_iter().any(|d| me.starts_with(&d)) {
            return Err(tr!("{}: a merge with assets is not written to Data or a mod folder; use a separate folder or --no-assets",
                "{}: в Data и папки модов слияние с ресурсами не пишется; нужна отдельная папка или --no-assets", dir.display()));
        }
    }
    let bytes = m.plugin.to_bytes();
    write_file(a, &out, &bytes)?;
    if let Some(s) = &m.strings {
        for p in s.write(out.parent().unwrap_or(Path::new(".")), &m.name).map_err(text)? {
            println!("{}", tr!("written: {}", "записан {}", p.display()));
        }
    }
    if a.has("--no-assets") {
        println!("{}", tr!("assets are not copied (--no-assets): {} files",
            "ресурсы не перенесены (--no-assets): файлов {}", plan.moves.len()));
        return Ok(true);
    }
    let (n, size) = openck_ops::merge::assets::write(&c.fs, &plan, dir).map_err(text)?;
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    plan.moves.values().for_each(|m| *by.entry(format!("{:?}", m.kind)).or_default() += 1);
    println!("{}", tr!("{n} assets, {size} bytes: {by:?}, {} renamed",
        "ресурсов {n}, байт {size}: {by:?}, переименовано {}", plan.moves.values().filter(|m| m.renamed).count()));
    if n != plan.moves.len() {
        return Err(tr!("{n} files of {} are copied", "перенесено {n} файлов из {}", plan.moves.len()));
    }
    if !seq.is_empty() {
        write_file(a, &dir.join(openck_dialogue::seq::path(&m.name).replace('\\', "/")), &openck_dialogue::seq::encode(&seq))?;
    }
    if !plan.orphans.is_empty() {
        println!("{}", tr!("files without a form, the name is kept: {}", "файлы без формы, имя прежнее: {}", plan.orphans.len()));
        list(a, &plan.orphans, String::clone)?;
    }
    if !plan.notes.is_empty() {
        println!("{}", tr!("to check by hand: {}", "проверить руками: {}", plan.notes.len()));
        list(a, &plan.notes, |n| format!("{}: {}", n.path, n.text))?;
    }
    println!("{}", tr!("to pack into an archive: openck pack \"{}\" {} -o folder",
        "упаковать в архив: openck pack \"{}\" {} -o папка", dir.display(), m.name));
    Ok(true)
}

fn pack(a: &Args) -> Res {
    let plan = openck_ops::assets::pack::plan(Path::new(a.arg(0, pick("the folder of the mod",
        "папка мода"))?), a.arg(1, pick("the plugin",
        "плагин"))?).map_err(text)?;
    for (n, f) in &plan.archives {
        println!("{}", tr!("{n}: {} files", "{n}: файлов {}", f.len()));
    }
    println!("{}", tr!("left out: {}", "не войдут: {}", plan.skipped.len()));
    list(a, &plan.skipped, |(p, w)| format!("{w:?} {}", p.display()))?;
    if !a.has("-o") {
        return Ok(true);
    }
    let out = a.out()?;
    std::fs::create_dir_all(&out).map_err(text)?;
    for w in openck_ops::assets::pack::write(&plan, &out, a.has("--force")).map_err(text)? {
        println!("{}", tr!("written: {}, {} files, {} bytes",
            "записан {}, файлов {}, байт {}", w.path.display(), w.files, w.bytes));
    }
    Ok(true)
}

fn codepage(a: &Args) -> Result<openck_translate::Codepage, String> {
    let s = a.value("--encoding").unwrap_or("windows-1252");
    encoding_rs::Encoding::for_label(s.as_bytes()).ok_or(tr!("--encoding: unknown encoding '{s}'",
        "--encoding: неизвестная кодировка «{s}»"))
}

fn is_xml(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"))
}

fn tr_export(a: &Args) -> Res {
    let c = load(a)?;
    let t = tables(&c, c.p)?;
    let units = openck_translate::extract(c.plugin(), Some(&t), codepage(a)?).map_err(text)?;
    let out = a.out()?;
    let data = match is_xml(&out) {
        true => openck_translate::xml::write(c.name(), &c.language, "", &units),
        false => openck_translate::json::write(&openck_translate::json::File {
            plugin: c.name().into(),
            source_language: c.language.clone(),
            dest_language: String::new(),
            strings: units.clone(),
        })
        .map_err(text)?,
    };
    println!("{}", tr!("{} strings", "строк {}", units.len()));
    write_file(a, &out, data.as_bytes())?;
    Ok(true)
}

fn tr_import(a: &Args) -> Res {
    let c = load(a)?;
    let file = Path::new(a.arg(1, pick("the translation file", "файл перевода"))?);
    let s = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let cp = codepage(a)?;
    let t = tables(&c, c.p)?;
    let mut units = openck_translate::extract(c.plugin(), Some(&t), cp).map_err(text)?;
    if is_xml(file) {
        let lost = openck_translate::xml::read(&s, &mut units).map_err(text)?;
        println!("{}", tr!("strings of the file that are not in the plugin: {}",
            "строк файла, которых нет в плагине: {}", lost.len()));
        list(a, &lost, |u| format!("{} {}: {}", u.edid, u.rec, u.source))?;
    } else {
        units = openck_translate::json::read(&s).map_err(text)?.strings;
    }
    let done: Vec<_> = units.into_iter().filter(|u| !u.dest.is_empty()).collect();
    let mut bad = 0;
    for u in &done {
        for p in openck_translate::check(u, encoding_rs::UTF_8) {
            if !matches!(p, openck_translate::Problem::Same) {
                bad += 1;
                if bad <= a.limit()? {
                    println!("  {}: {p:?}", openck_translate::xml::describe(&u.place));
                }
            }
        }
    }
    println!("{}", tr!("{} translated, {bad} issues", "переведено {}, замечаний {bad}", done.len()));
    if c.plugin().flags().has(RecordFlags::LOCALIZED) {
        // A localized one has string tables: -o points to a folder.
        let lang = a.value("--language").unwrap_or("english");
        let (tables, r) = openck_translate::tables(c.plugin(), &t, &done, cp).map_err(text)?;
        println!("{}", tr!("{} strings replaced, {} out of date, {} not found",
            "строк заменено {}, устарело {}, не найдено {}", r.changed, r.stale.len(), r.missing.len()));
        for (k, t) in &tables {
            let p = a.out()?.join(openck_translate::table_path(c.name(), lang, *k).replace('\\', "/"));
            write_file(a, &p, &t.to_bytes())?;
        }
        return Ok(r.stale.is_empty() && r.missing.is_empty());
    }
    let mut p = c.plugin().clone();
    let r = openck_translate::apply(&mut p, &mut History::new(), &done, cp, encoding_rs::UTF_8).map_err(text)?;
    println!("{}", tr!("{} strings replaced, {} out of date, {} not found",
        "строк заменено {}, устарело {}, не найдено {}", r.changed, r.stale.len(), r.missing.len()));
    list(a, &r.stale, |p| tr!("the source text is different: {}",
        "исходный текст другой: {}", openck_translate::xml::describe(p)))?;
    save(a, &c, p)?;
    Ok(r.stale.is_empty() && r.missing.is_empty() && bad == 0)
}

fn dialogue(a: &Args) -> Res {
    let c = load(a)?;
    let t = all_tables(&c)?;
    let look = |q: usize, r: Sig, f: Sig, id: u32| t[q].as_ref()?.lookup(r.0, f.0, id).map(<[u8]>::to_vec);
    // As in the CK: the whole set, not only the plugin; --all is not needed.
    let d = openck_dialogue::quest::export::dialogue(&c.set, &look, |_| true).map_err(text)?;
    println!("{}", tr!("{} lines", "строк {}", d.iter().filter(|x| **x == b'\n').count()));
    write_file(a, &a.out()?, &d)?;
    Ok(true)
}
