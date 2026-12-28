//! Translating xEdit nodes ([`Def`]) into Rust tables of the `openck-defs` schema.
//!
//! We understand only what the schema supports. Everything else is a record "problem" with its place in the xEdit
//! source: the emitter does not stop at the first one but collects them all, so the coverage report (COVERAGE.md) shows
//! the full list of work. A record goes into the schema only if it has no problems.
//!
//! Methods and flags that affect only display and editing in xEdit are listed explicitly in
//! [`DISPLAY_METHODS`] and [`DISPLAY_FLAGS`]: skipping them does not change bytes. Callbacks needed for parsing
//! (union deciders, array counters) go into the schema by name; `openck-model` implements them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use crate::eval::{Def, V};

/// Chain methods that do not affect parsing and writing bytes (display, editing, summaries, indexes).
const DISPLAY_METHODS: &[&str] = &[
    "setdefaulteditvalue",
    "setdefaulteditvalues",
    "setdefaultnativevalue",
    "settostr",
    "settoint",
    "setsummarykey",
    "setsummarykeyonvalue",
    "setsummaryprefixsuffix",
    "setsummaryprefixsuffixonvalue",
    "setsummarydelimiter",
    "setsummarydelimiteronvalue",
    "setsummarymemberprefixsuffix",
    "setsummarymembermaxdepth",
    "setsummarypassthroughmaxlength",
    "setsummarypassthroughmaxdetails",
    "setsummarypassthroughmaxcount",
    "setsummaryname",
    "setafterset",
    "setaddinfo",
    "setbuildindexkeys",
    "setflaghasdontshow",
    "setdontshow",
    "setlinksto",
    "setlinkstocallback",
    "setlinkstocallbackonvalue",
    "setgetconflictpriority",
    "setnormalizer",
    "setisremovable",
    "setisremovablecallback",
    "setcanadd",
    "setwidth",
    "setformidnamebase",
    "setformidvaluebase",
    "setisunusedcallback",
    "setidentitykey",
    // Subrecord order when saving in xEdit; we always write the original order.
    "setunordered",
    "setpriority",
    "setgetcp",
    "setformidfilter",
    // Text encoding: our strings are bytes, encoding is a display concern.
    "overrideencoding",
    "setmaxcount",
    "setformateronvalue",
    "setissorted",
];

/// `IncludeFlag` flags that do not affect parsing and writing bytes.
const DISPLAY_FLAGS: &[&str] = &[
    "dfchildrecordonly",
    "dfcollapsed",
    "dfelementsfixed",
    "dfexcludefrombuildref",
    "dffastassign",
    "dfhidetext",
    "dfidentityqualifiedbytopic",
    "dfincludevalueindisplaysignature",
    "dfindexeditorid",
    "dfinnewrecord",
    "dfinternaleditonly",
    "dfisrecordflags",
    "dfkeepinpartialform",
    "dfkeptonassign",
    "dfkeptwhendeleted",
    "dfnocopyasnew",
    "dfnocopyasoverride",
    "dfnomove",
    "dfnoreport",
    "dfremovelastonly",
    "dfskipimplicitedit",
    "dfstringtrim",
    "dfsummaryexcludenull",
    "dfsummarymembersnoname",
    "dfsummarymembersshowignore",
    "dfsummarynoname",
    "dfsummarynopassthrough",
    "dfsummarynosortkey",
    "dfsummaryselfasshortname",
    "dfsummaryshowignore",
    "dftemplate",
    "dftranslatable",
    "dfuniqueinfile",
    "dfuseloadorder",
    "dfzerosortkey",
    "dfcancontainformid",
    "dfcancontainreflection",
    "dfcancontainunmappedformid",
    "dfcancontainnamereference",
    "dfisreflection",
    "dfafterSetOnIDUpdate",
    "dfaftersetonidupdate",
    "dfarraycanbeempty",
    "dfnotalignable",
    // A group may start with something other than its first member: our parsing allows this anyway.
    "dfstructfirstnotrequired",
    "dfunionstaticresolve",
    // xEdit does not assign/save the element when editing; we write the original bytes.
    "dfdontassign",
    "dfdontsave",
    // The array cannot grow when editing (TwbArrayDef.GetCanAddTo); the element count comes from the counter.
    "dfarraystaticsize",
];

/// Modifiers from the method chain.
#[derive(Default)]
struct Mods {
    required: bool,
    optional_from: Option<i64>,
    count_path: Option<String>,
    /// `SetCountPath(path, True)`: the element count is taken from the field at the path.
    count_from_path: bool,
    any_order: bool,
}

/// Accounting over all records.
#[derive(Default)]
pub struct Report {
    /// Display callbacks (`ToStr`, `AfterSet`…) are not translated; they do not affect bytes.
    pub display_callbacks: BTreeSet<String>,
    /// Parsing callbacks (union decider, array counter) → records where they are needed.
    pub parse_callbacks: BTreeMap<String, BTreeSet<String>>,
    /// `AfterLoad` (xEdit edits the data after reading) → records. We do not apply them: we write what was there.
    pub after_load: BTreeMap<String, BTreeSet<String>>,
}

/// A record problem: kind (for the summary) and details.
#[derive(Clone, Debug)]
pub struct Problem {
    pub kind: String,
    pub detail: String,
}

/// Shared tables (enums, flags): identical definitions occur in dozens of records; in the
/// generated file they appear once, as a `static`.
#[derive(Default)]
pub struct Shared {
    by_body: std::collections::HashMap<String, String>,
    /// (name, type, body) in order of appearance.
    pub items: Vec<(String, String, String)>,
}

/// Lists and elements shorter than this (in code characters) stay in place, longer ones go into a shared `static`.
const SHARE_MIN: usize = 300;

/// The CK's own table of the kinds of an actor's sound (docs/ck/form-windows.md#актёр). Skyrim.esm has 0, 6 and 7.
const CK_SOUND_TYPES: [&str; 8] = ["Idle", "Aware", "Attack", "Hit", "Death", "Weapon", "Movement Loop", "Conscious Loop"];

/// Subrecords the CK reads and writes (its code, 2026-12-23) that xEdit does not know: the record, the member they
/// follow and the text of the member. No file of the game has them.
const UNKNOWN_TO_XEDIT: &[(&[u8; 4], &[u8; 4], &str)] = &[
    (
        b"REFR",
        b"XESP",
        "MemberDef::Sub(SubRecordDef { sig: *b\"XRTM\", name: \"Random Teleport Marker\", required: false, \
         value: ValueDef::Int(IntDef { name: \"Reference\", ty: IntType::U32, format: IntFormat::FormId(&[*b\"REFR\"]), ignored: false }) })",
    ),
    (
        b"REFR",
        b"XCNT",
        "MemberDef::Sub(SubRecordDef { sig: *b\"XTIM\", name: \"Time Left\", required: false, \
         value: ValueDef::Float(FloatDef { name: \"Time Left\", ignored: false }) })",
    ),
];

impl Shared {
    fn intern(&mut self, ty: impl Into<String>, prefix: &str, body: String) -> String {
        let ty = ty.into();
        let key = format!("{ty}={body}");
        if let Some(n) = self.by_body.get(&key) {
            return n.clone();
        }
        let body_key = key;
        let name = format!("{prefix}_{}", self.items.len());
        self.by_body.insert(body_key, name.clone());
        self.items.push((name.clone(), ty, body));
        name
    }
}

pub struct Emitter<'r> {
    pub report: &'r mut Report,
    pub shared: &'r mut Shared,
    /// The current record's signature (for callback accounting).
    pub record: String,
    pub problems: Vec<Problem>,
    /// Inside a structure xEdit does not compare (`cpIgnore`): its fields are ignored too.
    ignore: bool,
}

const TODO: &str = "todo!()";

fn sig_lit(s: &[u8; 4]) -> String {
    let mut o = String::from("*b\"");
    for &b in s {
        if b.is_ascii_graphic() && b != b'"' && b != b'\\' {
            o.push(b as char);
        } else {
            let _ = write!(o, "\\x{b:02x}");
        }
    }
    o.push('"');
    o
}

fn lit(s: &str) -> String {
    format!("{s:?}")
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

impl Emitter<'_> {
    pub fn new<'a>(report: &'a mut Report, shared: &'a mut Shared, record: String) -> Emitter<'a> {
        Emitter {
            report,
            shared,
            record,
            problems: Vec::new(),
            ignore: false,
        }
    }

    fn problem(&mut self, kind: impl Into<String>, detail: impl Into<String>) {
        self.problems.push(Problem {
            kind: kind.into(),
            detail: detail.into(),
        });
    }

    fn def(&mut self, v: &V, what: &str) -> Option<std::rc::Rc<Def>> {
        match v {
            V::Def(d) => Some(d.clone()),
            V::Err(m) => {
                self.problem("вычисление", format!("{what}: {}", first_line(m)));
                None
            }
            other => {
                self.problem("не определение", format!("{what}: {other:?}"));
                None
            }
        }
    }

    fn arg<'a>(&mut self, d: &'a Def, name: &str) -> Option<&'a V> {
        match d.arg(name) {
            Some(V::Err(m)) => {
                self.problem(
                    "вычисление",
                    format!("{}: {}.{name}: {}", d.pos, d.ctor, first_line(m)),
                );
                None
            }
            Some(v) => Some(v),
            None => {
                self.problem(
                    "параметр",
                    format!("{}: у {} нет параметра {name}", d.pos, d.ctor),
                );
                None
            }
        }
    }

    fn str_arg(&mut self, d: &Def, name: &str) -> String {
        match self.arg(d, name) {
            Some(V::Str(s)) => s.clone(),
            Some(other) => {
                let o = other.brief();
                self.problem(
                    "тип аргумента",
                    format!("{}: {}.{name} — не строка: {o}", d.pos, d.ctor),
                );
                String::new()
            }
            None => String::new(),
        }
    }

    fn opt_bool(&mut self, d: &Def, name: &str) -> bool {
        match d.arg(name) {
            None | Some(V::Bool(false)) => false,
            Some(V::Bool(true)) => true,
            Some(other) => {
                let o = other.brief();
                self.problem(
                    "тип аргумента",
                    format!("{}: {}.{name} — не Boolean: {o}", d.pos, d.ctor),
                );
                false
            }
        }
    }

    fn opt_int(&mut self, d: &Def, name: &str) -> Option<i64> {
        match d.arg(name) {
            None => None,
            Some(V::Int(n)) => Some(*n),
            Some(other) => {
                let o = other.brief();
                self.problem(
                    "тип аргумента",
                    format!("{}: {}.{name} — не целое: {o}", d.pos, d.ctor),
                );
                None
            }
        }
    }

    fn parse_callback(&mut self, name: &str) {
        self.report
            .parse_callbacks
            .entry(name.to_string())
            .or_default()
            .insert(self.record.clone());
    }

    /// A method chain: what affects the schema is returned; display is skipped; anything else is a problem.
    fn methods(&mut self, d: &Def) -> Mods {
        let mut m = Mods::default();
        for (name, args) in &d.calls {
            match name.as_str() {
                "setrequired" => m.required = !matches!(args.first(), Some(V::Bool(false))),
                "setoptionalfrom" => match args.first() {
                    Some(V::Int(n)) => m.optional_from = Some(*n),
                    other => {
                        let o = other.brief();
                        self.problem(
                            "метод .setoptionalfrom",
                            format!("{}: {}.SetOptionalFrom({o})", d.pos, d.ctor),
                        );
                    }
                },
                "setcountpath" | "setcountpathonvalue" => match args.first() {
                    Some(V::Str(p)) => {
                        m.count_path = Some(p.clone());
                        m.count_from_path = matches!(args.get(1), Some(V::Bool(true)));
                    }
                    Some(V::Sig(sg)) => {
                        m.count_path = Some(String::from_utf8_lossy(sg).into_owned())
                    }
                    other => {
                        let o = other.brief();
                        self.problem(
                            "метод .setcountpath",
                            format!("{}: {}.{name}({o})", d.pos, d.ctor),
                        );
                    }
                },
                "includeflag" | "excludeflag" | "includeflagonvalue" => match args.first() {
                    Some(V::Enum(_, f, _)) if f == "dfallowanymember" => m.any_order = true,
                    Some(V::Enum(_, f, _)) if DISPLAY_FLAGS.contains(&f.as_str()) => {}
                    Some(V::Enum(_, f, _)) => {
                        let f = f.clone();
                        self.problem(
                            format!("флаг {f}"),
                            format!("{}: {}.{name}({f})", d.pos, d.ctor),
                        );
                    }
                    other => {
                        let o = other.brief();
                        self.problem("флаг ?", format!("{}: {}.{name}({o})", d.pos, d.ctor));
                    }
                },
                "setafterload" => {
                    let f = match args.first() {
                        Some(V::Func(f)) => f.clone(),
                        _ => "?".into(),
                    };
                    self.report
                        .after_load
                        .entry(f)
                        .or_default()
                        .insert(self.record.clone());
                }
                n if DISPLAY_METHODS.contains(&n) || n.starts_with("setsummary") => {
                    for a in args {
                        match a {
                            V::Func(f) => {
                                self.report.display_callbacks.insert(f.clone());
                            }
                            V::Lambda(c) => {
                                self.report.display_callbacks.insert(c.name.clone());
                            }
                            _ => {}
                        }
                    }
                }
                n => self.problem(format!("метод .{n}"), format!("{}: {}.{n}", d.pos, d.ctor)),
            }
        }
        m
    }

    fn decider(&mut self, v: Option<&V>, d: &Def) -> Option<String> {
        let f = match v {
            Some(V::Func(f)) => f.clone(),
            Some(V::Lambda(c)) => c.name.clone(),
            other => {
                let o = other.brief();
                self.problem("decider", format!("{}: {}", d.pos, first_line(&o)));
                return None;
            }
        };
        let num = |x: &str| x.parse::<i64>().ok();
        if let Some(rest) = f
            .strip_prefix("wbformversiondecider(")
            .and_then(|r| r.strip_suffix(')'))
        {
            let a: Vec<Option<i64>> = rest.split(',').map(num).collect();
            return Some(match a.as_slice() {
                [Some(v)] => format!("Decider::FormVersionAtLeast({v})"),
                [Some(a), Some(b)] => format!("Decider::FormVersionIn({a}, {b})"),
                _ => {
                    self.problem("decider", format!("{}: {f}", d.pos));
                    return None;
                }
            });
        }
        if let Some(rest) = f
            .strip_prefix("wbrecordsizedecider(")
            .and_then(|r| r.strip_suffix(')'))
        {
            return Some(match num(rest) {
                Some(v) => format!("Decider::SubrecordSizeAtLeast({v})"),
                None => {
                    self.problem("decider", format!("{}: {f}", d.pos));
                    return None;
                }
            });
        }
        self.parse_callback(&f);
        Some(format!("Decider::Callback({})", lit(&f)))
    }

    /// `&[a, b, ...]` for a slice field; a long list becomes a shared `static` array.
    fn share_list(&mut self, ty: &str, items: Vec<String>) -> String {
        let body = items.join(", ");
        if body.len() < SHARE_MIN {
            return format!("&[{body}]");
        }
        let prefix = if ty == "MemberDef" {
            "MEMBERS"
        } else {
            "VALUES"
        };
        let name = self.shared.intern(
            format!("[{ty}; {}]", items.len()),
            prefix,
            format!("[{body}]"),
        );
        format!("&{name}")
    }

    /// `&x` for a reference field; a long one becomes a shared `static`.
    fn share_one(&mut self, ty: &str, item: String) -> String {
        if item.len() < SHARE_MIN {
            return format!("&{item}");
        }
        let prefix = if ty == "MemberDef" { "MEMBER" } else { "VALUE" };
        let name = self.shared.intern(ty.to_string(), prefix, item);
        format!("&{name}")
    }

    fn member_list(&mut self, members: &[V]) -> String {
        let mut items = Vec::new();
        for m in members {
            if !matches!(m, V::Nil) {
                items.push(self.member(m));
            }
        }
        self.share_list("MemberDef", items)
    }

    fn value_list(&mut self, values: &[V]) -> String {
        let mut items = Vec::new();
        for v in values {
            if !matches!(v, V::Nil) {
                items.push(self.value(v, "", None));
            }
        }
        self.share_list("ValueDef", items)
    }

    fn opt_str(p: &Option<String>) -> String {
        match p {
            Some(p) => format!("Some({})", lit(p)),
            None => "None".into(),
        }
    }

    /// `pub static XXXX: RecordDef = ...;` into `out`.
    /// One record type.
    pub fn record(&mut self, v: &V, out: &mut String) {
        let Some(d) = self.def(v, "запись") else {
            return;
        };
        if d.ctor != "registerrecorddef" && d.ctor != "registerrefrecorddef" {
            self.problem("не запись", format!("{}: {}", d.pos, d.ctor));
            return;
        }
        let req = self.methods(&d).required;
        let Some(V::Sig(sig)) = self.arg(&d, "asignature").cloned() else {
            self.problem("сигнатура", format!("{}", d.pos));
            return;
        };
        let name = self.str_arg(&d, "aname");
        // A record's aRequired means "must be in the file" (TES4): it does not affect parsing.
        let _ = req;
        if d.arg("aknownsrs").is_some_and(|v| !matches!(v, V::Nil)) {
            self.problem("aKnownSRs", format!("{}", d.pos));
        }
        let flags = match d.arg("arecordflags") {
            None | Some(V::Nil) => "None".to_string(),
            Some(f) => match self.def(f, "флаги записи") {
                // wbFormaterUnion (REFR): flag names depend on the base object type. This is display
                // only; the schema has variant 0 (the common one), choosing by base is the UI's job.
                Some(fd) if fd.ctor == "wbformaterunion" => match fd.arg("amembers") {
                    Some(V::Arr(a)) if !a.is_empty() => match self.def(&a[0], "флаги записи")
                    {
                        Some(f0) => format!("Some(&{})", self.flags_def(&f0)),
                        None => TODO.into(),
                    },
                    _ => {
                        self.problem("флаги wbformaterunion", format!("{}", fd.pos));
                        TODO.into()
                    }
                },
                Some(fd) => format!("Some(&{})", self.flags_def(&fd)),
                None => TODO.into(),
            },
        };
        let members = match self.arg(&d, "amembers") {
            Some(V::Arr(m)) => m.clone(),
            _ => {
                self.problem("члены", format!("{}: не массив", d.pos));
                return;
            }
        };
        let ident =
            String::from_utf8_lossy(&sig).replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        let _ = writeln!(out, "pub static {ident}: RecordDef = RecordDef {{");
        let _ = writeln!(out, "sig: {},", sig_lit(&sig));
        let _ = writeln!(out, "name: {},", lit(&name));
        let _ = writeln!(out, "flags: {flags},");
        out.push_str("members: &[\n");
        for m in &members {
            if matches!(m, V::Nil) {
                continue;
            }
            let s = self.member(m);
            out.push_str(&s);
            out.push_str(",\n");
            for (rec, after, own) in UNKNOWN_TO_XEDIT {
                if sig == **rec && s.starts_with(&format!("MemberDef::Sub(SubRecordDef {{ sig: {},", sig_lit(after))) {
                    out.push_str(own);
                    out.push_str(",\n");
                }
            }
        }
        out.push_str("],\n};\n");
    }

    fn member(&mut self, v: &V) -> String {
        let Some(d) = self.def(v, "член записи") else {
            return TODO.into();
        };
        let mods = self.methods(&d);
        let required = mods.required | self.opt_bool(&d, "arequired");
        let name = match d.arg("aname") {
            Some(V::Str(s)) => s.clone(),
            _ => String::new(),
        };
        let skip_sigs = |this: &mut Self| {
            if matches!(d.arg("askipsigs"), Some(V::Arr(a)) if !a.is_empty()) {
                this.problem("aSkipSigs", format!("{}", d.pos));
            }
        };
        match d.ctor.as_str() {
            "wbsubrecord" => {
                let sig = match self.arg(&d, "asignature") {
                    Some(V::Sig(s)) => *s,
                    Some(V::Arr(_)) => {
                        self.problem(
                            "wbSubRecord с несколькими сигнатурами",
                            format!("{}", d.pos),
                        );
                        return TODO.into();
                    }
                    _ => return TODO.into(),
                };
                let Some(value) = self.arg(&d, "avalue").cloned() else {
                    return TODO.into();
                };
                // SetOptionalFrom/SetCountPath on a subrecord (wbStruct(sig, ...)) apply to the value.
                let value = self.value_with(
                    &value,
                    &name,
                    mods.optional_from,
                    mods.count_path.clone(),
                    mods.count_from_path,
                );
                format!(
                    "MemberDef::Sub(SubRecordDef {{ sig: {}, name: {}, required: {required}, value: {value} }})",
                    sig_lit(&sig),
                    lit(&name)
                )
            }
            "wbrstruct" | "wbrstructsk" | "wbrstructexsk" => {
                // aSkipSigs: a subrecord not from the group but from this list does not close the group
                // (TwbSubRecordStruct.Create in wbImplementation); the level above parses it.
                let mut skip = Vec::new();
                if let Some(V::Arr(a)) = d.arg("askipsigs") {
                    for x in a {
                        match x {
                            V::Sig(s) => skip.push(sig_lit(s)),
                            other => {
                                let o = other.brief();
                                self.problem("aSkipSigs", format!("{}: {o}", d.pos));
                                return TODO.into();
                            }
                        }
                    }
                }
                let members = match self.arg(&d, "amembers") {
                    Some(V::Arr(m)) => m.clone(),
                    _ => return TODO.into(),
                };
                let list = self.member_list(&members);
                format!(
                    "MemberDef::Struct(RStructDef {{ name: {}, required: {required}, any_order: {}, skip: &[{}], members: {list} }})",
                    lit(&name),
                    mods.any_order,
                    skip.join(", ")
                )
            }
            "wbrunion" => {
                skip_sigs(self);
                let decider = match d.arg("adecider") {
                    None | Some(V::Nil) => "None".to_string(),
                    v => match self.decider(v, &d) {
                        Some(x) => format!("Some({x})"),
                        None => return TODO.into(),
                    },
                };
                let members = match self.arg(&d, "amembers") {
                    Some(V::Arr(m)) => m.clone(),
                    _ => return TODO.into(),
                };
                let list = self.member_list(&members);
                format!(
                    "MemberDef::Union(RUnionDef {{ name: {}, required: {required}, decider: {decider}, members: {list} }})",
                    lit(&name)
                )
            }
            "wbrarray" | "wbrarrays" => {
                let count = self.opt_int(&d, "acount").unwrap_or(0).max(0);
                let Some(el) = self.arg(&d, "aelement").cloned() else {
                    return TODO.into();
                };
                let el = self.member(&el);
                let el = self.share_one("MemberDef", el);
                format!(
                    "MemberDef::Array(RArrayDef {{ name: {}, required: {required}, sorted: {}, count: {count}, count_path: {}, element: {el} }})",
                    lit(&name),
                    d.ctor == "wbrarrays",
                    Self::opt_str(&mods.count_path)
                )
            }
            // A value constructor with a signature that did not reduce to wbSubRecord (its body in
            // wbInterface is more complex than one Result := ...): a subrecord with this same value.
            _ if matches!(d.arg("asignature"), Some(V::Sig(_))) => {
                let Some(V::Sig(sig)) = d.arg("asignature").cloned() else {
                    unreachable!()
                };
                let value = self.value_with(
                    v,
                    &name,
                    mods.optional_from,
                    mods.count_path.clone(),
                    mods.count_from_path,
                );
                format!(
                    "MemberDef::Sub(SubRecordDef {{ sig: {}, name: {}, required: {required}, value: {value} }})",
                    sig_lit(&sig),
                    lit(&name)
                )
            }
            c => {
                self.problem(format!("член {c}"), format!("{}", d.pos));
                TODO.into()
            }
        }
    }

    fn value(&mut self, v: &V, outer: &str, opt_from: Option<i64>) -> String {
        self.value_with(v, outer, opt_from, None, false)
    }

    /// A value; `outer` is the subrecord name if the value has no name of its own; `opt_from` and
    /// `count_path` are modifiers from the outer subrecord.
    fn value_with(
        &mut self,
        v: &V,
        outer: &str,
        opt_from: Option<i64>,
        count_path: Option<String>,
        count_from_path: bool,
    ) -> String {
        let Some(d) = self.def(v, "значение") else {
            return TODO.into();
        };
        // SetRequired on a value inside a structure affects only the creation of a new record.
        let mods = self.methods(&d);
        let opt_from = mods.optional_from.or(opt_from);
        let count_from_path = if mods.count_path.is_some() {
            mods.count_from_path
        } else {
            count_from_path
        };
        let count_path = mods.count_path.or(count_path);
        let name = match d.arg("aname") {
            Some(V::Str(s)) if !s.is_empty() => s.clone(),
            _ => outer.to_string(),
        };
        let n = lit(&name);
        // xEdit's conflict priority: `cpIgnore` means the value takes no part in comparison.
        let cp_ignore = matches!(d.arg("apriority"), Some(V::Enum(_, p, _)) if p == "cpignore");
        let ig = self.ignore || cp_ignore;
        match d.ctor.as_str() {
            "wbinteger" | "wbintegert" => {
                let ty = match self.arg(&d, "ainttype") {
                    Some(V::Enum(_, t, _)) => match t.as_str() {
                        "itu8" => "U8",
                        "its8" => "S8",
                        "itu16" => "U16",
                        "its16" => "S16",
                        "itu32" => "U32",
                        "its32" => "S32",
                        "itu64" => "U64",
                        "its64" => "S64",
                        // A zero-size integer (always 0): nothing on disk.
                        "it0" => return format!("ValueDef::Empty(NameDef {{ name: {n} }})"),
                        t => {
                            let t = t.to_string();
                            self.problem(format!("тип целого {t}"), format!("{}", d.pos));
                            return TODO.into();
                        }
                    },
                    _ => return TODO.into(),
                };
                let format = match d.arg("aformater") {
                    None => {
                        for p in ["atostr", "atoint"] {
                            if let Some(V::Func(f)) = d.arg(p) {
                                self.report.display_callbacks.insert(f.clone());
                            }
                        }
                        "IntFormat::Plain".to_string()
                    }
                    Some(V::Nil) => "IntFormat::Plain".to_string(),
                    Some(f) => match self.def(f, "формат целого") {
                        Some(fd) => self.int_format(&fd),
                        None => TODO.into(),
                    },
                };
                format!(
                    "ValueDef::Int(IntDef {{ name: {n}, ty: IntType::{ty}, format: {format}, ignored: {ig} }})"
                )
            }
            "wbfloat" | "wbfloatt" | "wbfloatangle" => {
                // aScale, aDigits and an angle in degrees are display only.
                format!("ValueDef::Float(FloatDef {{ name: {n}, ignored: {ig} }})")
            }
            // wbStringForward: there may be leftovers after the zero; such subrecords will stay as bytes.
            "wbstring" | "wbstringkc" | "wbstringt" | "wbstringforward" => match self
                .opt_int(&d, "asize")
            {
                Some(sz) if sz >= 0 => {
                    format!("ValueDef::String(StringDef {{ name: {n}, size: {sz}, prefix: 0, ignored: {ig} }})")
                }
                other => {
                    self.problem("строка с размером", format!("{}: {other:?}", d.pos));
                    TODO.into()
                }
            },
            "wblenstring" | "wblenstringt" => match self.opt_int(&d, "aprefix") {
                Some(p @ (1 | 2 | 4)) => {
                    format!("ValueDef::String(StringDef {{ name: {n}, size: 0, prefix: {p}, ignored: {ig} }})")
                }
                other => {
                    self.problem("lenstring с префиксом", format!("{}: {other:?}", d.pos));
                    TODO.into()
                }
            },
            "wblstring" | "wblstringkc" => match self.opt_int(&d, "asize") {
                Some(0) | None => format!("ValueDef::LString(NameDef {{ name: {n} }})"),
                other => {
                    self.problem("lstring с размером", format!("{}: {other:?}", d.pos));
                    TODO.into()
                }
            },
            "wbbytearray" | "wbunused" | "wbbytearrayt" | "wbunknown" => {
                if let Some(V::Func(f)) = d.arg("acountcallback") {
                    let f = f.clone();
                    self.problem("байты по коллбэку", format!("{}: {f}", d.pos));
                    return TODO.into();
                }
                // wbUnused without a size is wbEmpty (wbInterface), not "bytes to the end".
                if d.ctor == "wbunused" && d.arg("asize").is_none() {
                    return format!("ValueDef::Empty(NameDef {{ name: {} }})", lit("Unused"));
                }
                let size = self.opt_int(&d, "asize").unwrap_or(0);
                let unused = d.ctor == "wbunused";
                if size == -255 {
                    return format!("ValueDef::Empty(NameDef {{ name: {n} }})");
                }
                if size < 0 {
                    self.problem("байты с префиксом длины", format!("{}: {size}", d.pos));
                    return TODO.into();
                }
                let n = if unused && name.is_empty() {
                    lit("Unused")
                } else {
                    n
                };
                format!("ValueDef::Bytes(BytesDef {{ name: {n}, size: {size}, unused: {unused}, ignored: {ig} }})")
            }
            "wbempty" | "wbmarker" => format!("ValueDef::Empty(NameDef {{ name: {n} }})"),
            "wbstruct" | "wbstructsk" | "wbstructexsk" => {
                // aElementMap is the field display order in xEdit, it does not affect bytes.
                // xEdit drops nil members in the constructor, before SetOptionalFrom
                // (TwbStructDef.Create): field indices are already without them.
                let fields: Vec<V> = match self.arg(&d, "amembers") {
                    Some(V::Arr(f)) => f.iter().filter(|x| !matches!(x, V::Nil)).cloned().collect(),
                    _ => return TODO.into(),
                };
                let opt = match opt_from {
                    Some(k) if k >= 0 && (k as usize) <= fields.len() => k as usize,
                    Some(k) => {
                        self.problem("SetOptionalFrom вне структуры", format!("{}: {k}", d.pos));
                        fields.len()
                    }
                    None => fields.len(),
                };
                let outer_ignore = std::mem::replace(&mut self.ignore, ig);
                let list = self.value_list(&fields);
                self.ignore = outer_ignore;
                format!(
                    "ValueDef::Struct(StructDef {{ name: {n}, optional_from: {opt}, fields: {list} }})"
                )
            }
            "wbarray" | "wbarrays" => {
                // The overload with labels and without a counter: there are exactly as many elements as labels
                // (wbInterface: TwbArrayDef.Create(..., Length(aLabels), aLabels, ...)).
                let labels = match d.arg("alabels") {
                    Some(V::Arr(a)) => a.len(),
                    _ => 0,
                };
                let count = if let Some(V::Func(f)) = d.arg("acountcallback") {
                    let f = f.clone();
                    self.parse_callback(&f);
                    format!("ArrayCount::Callback({})", lit(&f))
                } else if d.arg("acount").is_none() && labels > 0 {
                    format!("ArrayCount::Fixed({labels})")
                } else if let (true, Some(p), 0) = (
                    count_from_path,
                    &count_path,
                    self.opt_int(&d, "acount").unwrap_or(0),
                ) {
                    format!("ArrayCount::Path({})", lit(p))
                } else {
                    match self.opt_int(&d, "acount").unwrap_or(0) {
                        0 => "ArrayCount::Rest".into(),
                        k if k > 0 => format!("ArrayCount::Fixed({k})"),
                        -1 => "ArrayCount::Prefix(4)".into(),
                        -2 => "ArrayCount::Prefix(2)".into(),
                        -4 => "ArrayCount::Prefix(1)".into(),
                        k => {
                            self.problem(format!("счётчик массива {k}"), format!("{}", d.pos));
                            return TODO.into();
                        }
                    }
                };
                let Some(el) = self.arg(&d, "aelement").cloned() else {
                    return TODO.into();
                };
                let el = self.value(&el, "", None);
                let el = self.share_one("ValueDef", el);
                format!(
                    "ValueDef::Array(ArrayDef {{ name: {n}, element: {el}, count: {count}, sorted: {}, count_path: {} }})",
                    d.ctor == "wbarrays",
                    Self::opt_str(&count_path)
                )
            }
            "wbunion" => {
                let Some(decider) = self.decider(d.arg("adecider"), &d) else {
                    return TODO.into();
                };
                let variants = match self.arg(&d, "amembers") {
                    Some(V::Arr(v)) => v.clone(),
                    _ => return TODO.into(),
                };
                let list = self.value_list(&variants);
                format!(
                    "ValueDef::Union(UnionDef {{ name: {n}, decider: {decider}, variants: {list} }})"
                )
            }
            c => {
                self.problem(format!("значение {c}"), format!("{}", d.pos));
                TODO.into()
            }
        }
    }

    fn int_format(&mut self, d: &Def) -> String {
        self.methods(d);
        match d.ctor.as_str() {
            "wbenum" | "wbenumsummary" => {
                let mut names: Vec<(i64, String)> = Vec::new();
                // In wbEnumSummary names come in pairs (name, short), sparse ones in triples.
                let summary = d.ctor == "wbenumsummary";
                if let Some(V::Arr(a)) = self.arg(d, "anames").cloned() {
                    let a: Vec<V> = if summary {
                        a.iter().step_by(2).cloned().collect()
                    } else {
                        a
                    };
                    for (i, n) in a.iter().enumerate() {
                        match n {
                            V::Str(s) if !s.is_empty() => names.push((i as i64, s.clone())),
                            V::Str(_) => {}
                            other => {
                                let o = other.brief();
                                self.problem("имя enum", format!("{}: {}", d.pos, first_line(&o)));
                            }
                        }
                    }
                }
                if let Some(sparse) = d.arg("asparsenames") {
                    let V::Arr(a) = sparse else {
                        self.problem("aSparseNames", format!("{}", d.pos));
                        return TODO.into();
                    };
                    for pair in a.chunks(if summary { 3 } else { 2 }) {
                        match pair {
                            [V::Int(k), V::Str(s), ..] => names.push((*k, s.clone())),
                            other => {
                                let o = other.brief();
                                self.problem("пара enum", format!("{}: {}", d.pos, first_line(&o)));
                            }
                        }
                    }
                }
                // The CK counts the sounds of actors from Idle; xEdit has the list of a later game, four feet first.
                if names.iter().any(|x| x.1 == "Conscious Loop") {
                    names = (0..).zip(CK_SOUND_TYPES.map(String::from)).collect();
                }
                let mut s = String::from("EnumDef { names: &[");
                for (k, n) in names {
                    let _ = write!(s, "({k}, {}), ", lit(&n));
                }
                s.push_str("] }");
                format!(
                    "IntFormat::Enum(&{})",
                    self.shared.intern("EnumDef", "ENUM", s)
                )
            }
            "wbflags" | "wbflagssummary" => format!("IntFormat::Flags(&{})", self.flags_def(d)),
            "wbformid" | "wbformidnoreach" | "wbformidck" | "wbformidcknoreach" => {
                let mut s = String::from("IntFormat::FormId(&[");
                if let Some(V::Arr(a)) = d.arg("avalidrefs") {
                    for x in a {
                        if let V::Sig(sg) = x {
                            s.push_str(&sig_lit(sg));
                            s.push_str(", ");
                        }
                    }
                }
                s.push_str("])");
                s
            }
            // Multiplier/divisor and text callbacks are display only.
            "wbdiv" | "wbdivf" | "wbmul" | "wbcallback" | "wbformaterunion" => {
                for p in ["atostr", "atoint"] {
                    if let Some(V::Func(f)) = d.arg(p) {
                        self.report.display_callbacks.insert(f.clone());
                    }
                }
                "IntFormat::Plain".into()
            }
            c => {
                self.problem(format!("формат {c}"), format!("{}", d.pos));
                TODO.into()
            }
        }
    }

    fn flags_def(&mut self, d: &Def) -> String {
        self.methods(d);
        if d.ctor != "wbflags" && d.ctor != "wbflagssummary" {
            self.problem(format!("флаги {}", d.ctor), format!("{}", d.pos));
            return TODO.into();
        }
        if d.arg("abaseflagsdef").is_some_and(|v| !matches!(v, V::Nil)) {
            self.problem("wbFlags с базовыми флагами", format!("{}", d.pos));
        }
        let names = match self.arg(d, "anames") {
            Some(V::Arr(a)) => a.clone(),
            _ => return TODO.into(),
        };
        let mut s = String::from("FlagsDef { names: &[");
        for (i, n) in names.iter().enumerate() {
            match n {
                V::Str(n) if !n.is_empty() => {
                    let _ = write!(s, "({i}, {}), ", lit(n));
                }
                V::Str(_) => {}
                other => {
                    let o = other.brief();
                    self.problem("имя флага", format!("{}: {}", d.pos, first_line(&o)));
                }
            }
        }
        s.push_str("] }");
        self.shared.intern("FlagsDef", "FLAGS", s)
    }
}

/// A short description for error messages.
trait Brief {
    fn brief(&self) -> String;
}

impl Brief for V {
    fn brief(&self) -> String {
        crate::eval::brief(self)
    }
}

impl Brief for Option<&V> {
    fn brief(&self) -> String {
        self.map(crate::eval::brief).unwrap_or_else(|| "нет".into())
    }
}

impl Brief for [V] {
    fn brief(&self) -> String {
        crate::eval::brief_list(self)
    }
}
