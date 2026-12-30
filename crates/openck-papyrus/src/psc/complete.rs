//! Names that suit a place of a source while it is being typed (docs/ck/papyrus-manager.md#подсказки-при-наборе).
//!
//! The text there is not finished, so its copy is mended first: the name being typed becomes a call of its own, open
//! brackets and blocks are closed. Then the copy is checked as usual, and what the checker knows at that name is offered.

use std::collections::HashSet;
use std::sync::Arc;

use crate::psc::ast::*;
use crate::psc::check::{On, Seen, probe};
use crate::psc::lexer::{Paint, Tok, Token, lex, paint};
use crate::psc::library::{Library, Source};
use crate::psc::{Type, parse};

/// In the order they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OfferKind {
    /// A parameter or a variable of the function.
    Local,
    Variable,
    Property,
    Function,
    Event,
    Keyword,
    Script,
}

/// A name to put into the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub name: String,
    pub kind: OfferKind,
    /// The type or the parameters.
    pub detail: String,
    /// What follows the name: brackets, for a new event with its parameters.
    pub tail: String,
    /// The cursor goes inside the brackets.
    pub inside: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completion {
    /// Where the name being typed starts.
    pub from: u32,
    pub offers: Vec<Offer>,
}

const TYPES: [&str; 4] = ["Bool", "Float", "Int", "String"];
/// Inside a function.
const BODY: [&str; 16] = [
    "As", "Else", "ElseIf", "EndEvent", "EndFunction", "EndIf", "EndWhile", "False", "If", "New", "None", "Parent", "Return", "Self", "True", "While",
];
/// Outside functions.
const TOP: [&str; 19] = [
    "Auto", "AutoReadOnly", "Conditional", "EndEvent", "EndFunction", "EndProperty", "EndState", "Event", "Extends", "False", "Function", "Global",
    "Hidden", "Import", "Native", "None", "Property", "State", "True",
];

/// The name of the mended copy.
const HOLE: &[u8] = b"zz";

/// Names for the place `at` (a byte) of the text; without a name there, for one that would start there. All that suit
/// are given: choosing by the letters typed is up to the window.
pub fn complete(lib: &Library, script: &str, text: &[u8], at: u32) -> Completion {
    let end = (at as usize).min(text.len());
    let name = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let from = end - text[..end].iter().rev().take_while(|b| name(b)).count();
    let to = end + text[end..].iter().take_while(|b| name(b)).count();
    let offers = match text.get(from) {
        // A number.
        Some(b) if from < end && b.is_ascii_digit() => Vec::new(),
        _ if silent(text, from) => Vec::new(),
        _ => Place::new(text, from, to).offers(lib, script),
    };
    Completion { from: from as u32, offers }
}

/// The place is in a comment or in a string.
fn silent(text: &[u8], at: usize) -> bool {
    paint(text).into_iter().take_while(|(s, _)| (s.from as usize) < at).any(|(s, p)| {
        let (from, to) = (s.from as usize, s.to as usize);
        let closed = |end: u8| to - from > 1 && text[to - 1] == end;
        match p {
            Paint::Comment if text[from..].starts_with(b";/") => at < to || !text[from..to].ends_with(b"/;"),
            Paint::Comment => at <= to,
            Paint::Str => at < to || at == to && !closed(b'"'),
            Paint::Doc => at < to || at == to && !closed(b'}'),
            _ => false,
        }
    })
}

/// A place of a text and what surrounds it.
struct Place<'a> {
    text: &'a [u8],
    from: usize,
    to: usize,
    /// The tokens of its line (continued lines are one) before the place and after the name there.
    before: Vec<Token>,
    after: Vec<Token>,
    /// The lines after its own.
    rest: Vec<Vec<Token>>,
    /// The words that close the open blocks, the function's first; empty outside functions.
    open: Vec<&'static str>,
    /// The line is the header of a function.
    header: bool,
    in_state: bool,
}

impl<'a> Place<'a> {
    fn new(text: &'a [u8], from: usize, to: usize) -> Place<'a> {
        let mut lines: Vec<Vec<Token>> = vec![Vec::new()];
        for t in lex(text, &mut Vec::new()) {
            match t.tok {
                Tok::Newline => {
                    // The end of the line is kept: it tells where the line is.
                    lines.last_mut().unwrap().push(t);
                    lines.push(Vec::new());
                }
                Tok::End => {}
                _ => lines.last_mut().unwrap().push(t),
            }
        }
        let k = lines.iter().position(|l| l.last().is_some_and(|t| from <= t.span.from as usize)).unwrap_or(lines.len() - 1);
        let rest = lines.split_off((k + 1).min(lines.len()));
        let line = lines.pop().unwrap_or_default();
        let mut p = Place { text, from, to, before: Vec::new(), after: Vec::new(), rest, open: Vec::new(), header: false, in_state: false };
        for l in &lines {
            p.walk(l);
        }
        p.before = line.iter().filter(|t| t.span.to as usize <= from && t.tok != Tok::Newline).copied().collect();
        p.after = line.iter().filter(|t| t.span.from as usize >= to && t.tok != Tok::Newline).copied().collect();
        p.header = p.opens(&p.before).is_some();
        if !p.header {
            let own = p.before.clone();
            p.walk(&own);
        }
        p
    }

    fn word(&self, t: &Token) -> String {
        match t.tok {
            Tok::Ident => String::from_utf8_lossy(&self.text[t.span.from as usize..t.span.to as usize]).to_ascii_lowercase(),
            _ => String::new(),
        }
    }

    /// The word that ends the function whose header the line is.
    fn opens(&self, line: &[Token]) -> Option<&'static str> {
        // `Function`, `Type Function`, `Type[] Function`.
        line.iter().take(4).find_map(|t| match &*self.word(t) {
            "function" => Some("EndFunction"),
            "event" => Some("EndEvent"),
            _ => None,
        })
    }

    /// Follow the blocks through a line.
    fn walk(&mut self, line: &[Token]) {
        let Some(first) = line.first().map(|t| self.word(t)) else { return };
        match &*first {
            "endfunction" | "endevent" => self.open.clear(),
            "endstate" => self.in_state = false,
            "state" => self.in_state = true,
            "auto" if line.get(1).is_some_and(|t| self.word(t) == "state") => self.in_state = true,
            "if" if !self.open.is_empty() => self.open.push("EndIf"),
            "while" if !self.open.is_empty() => self.open.push("EndWhile"),
            "endif" | "endwhile" if self.open.len() > 1 => {
                self.open.pop();
            }
            _ => {
                if let Some(end) = self.opens(line)
                    && !line.iter().any(|t| self.word(t) == "native")
                {
                    self.open = vec![end];
                }
            }
        }
    }

    /// The text with the name replaced and everything open closed.
    fn mended(&self) -> Vec<u8> {
        let mut out = self.text[..self.from].to_vec();
        out.extend(HOLE);
        if self.after.is_empty() {
            // A call may stand both as a statement and in an expression.
            out.extend(b"()");
            let mut open = Vec::new();
            for t in &self.before {
                match t.tok {
                    Tok::Op("(") => open.push(b')'),
                    Tok::Op("[") => open.push(b']'),
                    Tok::Op(")" | "]") => {
                        open.pop();
                    }
                    _ => {}
                }
            }
            out.extend(open.iter().rev());
        }
        // The rest of the function is of no use, and its blocks may not match.
        let line_end = self.after.last().map_or(self.to, |t| t.span.to as usize);
        out.extend(&self.text[self.to..line_end]);
        for w in self.open.iter().rev() {
            out.push(b'\n');
            out.extend(w.as_bytes());
        }
        out.push(b'\n');
        for l in &self.rest {
            let Some(first) = l.first() else { continue };
            let next = match &*self.word(first) {
                "endfunction" | "endevent" => l.last().map(|t| t.span.from as usize),
                "endstate" | "state" | "endproperty" => Some(first.span.from as usize),
                _ => self.opens(l).map(|_| first.span.from as usize),
            };
            if let Some(at) = next {
                out.extend(&self.text[at..]);
                break;
            }
        }
        out
    }

    fn offers(&self, lib: &Library, script: &str) -> Vec<Offer> {
        let prev = self.before.last();
        let word = prev.map(|t| self.word(t)).unwrap_or_default();
        let inside = !self.open.is_empty() && !self.header;
        let types = || [words(&TYPES), scripts(lib)].concat();
        match prev.map(|t| t.tok) {
            Some(Tok::Op(".")) if inside => self.sight(lib, script),
            Some(Tok::Op(".") | Tok::Int | Tok::Float | Tok::Str | Tok::Doc) => Vec::new(),
            Some(Tok::Ident) => match &*word {
                "as" | "new" => types(),
                "extends" | "import" => scripts(lib),
                "event" | "function" if self.header => self.inherited(lib, script, word == "event"),
                "scriptname" | "property" | "state" => Vec::new(),
                "if" | "elseif" | "while" | "return" if inside => self.sight(lib, script),
                // A name is being given to something, or an operator follows.
                _ if inside => Vec::new(),
                _ if self.header && !self.closed() => Vec::new(),
                _ => words(&TOP),
            },
            Some(Tok::Op(")" | "]")) if inside => Vec::new(),
            Some(Tok::Op(")" | "]")) => words(&TOP),
            Some(Tok::Op("(" | ",")) if self.header => types(),
            Some(_) if inside => self.sight(lib, script),
            Some(_) => words(&["False", "None", "True"]),
            None if inside => self.sight(lib, script),
            None => [words(&TOP), types()].concat(),
        }
    }

    /// The parameters of the header are over.
    fn closed(&self) -> bool {
        self.before.iter().any(|t| t.tok == Tok::Op(")"))
    }

    fn source(&self, lib: &Library, script: &str, text: Vec<u8>) -> Arc<Source> {
        let (tree, errors) = parse(&text);
        let path = lib.get(script).map(|s| s.path.clone()).unwrap_or_default();
        Arc::new(Source { path, text, script: tree, errors })
    }

    /// Functions or events of the ancestors, to be declared again; in a state, also those of the script itself.
    fn inherited(&self, lib: &Library, script: &str, event: bool) -> Vec<Offer> {
        let own = self.source(lib, script, self.text.to_vec());
        let mut taken: HashSet<String> = HashSet::new();
        let mut chain = lib.chain(own.script.parent.as_ref().map_or("", |p| &p.text));
        if self.in_state {
            chain.insert(0, own);
        } else {
            taken.extend(own.script.functions.iter().map(|f| f.name.key()));
        }
        let mut out = Vec::new();
        for s in &chain {
            for f in s.script.functions.iter().filter(|f| f.event == event && !f.global && !f.native) {
                if taken.insert(f.name.key()) {
                    let params = params(s, f);
                    out.push(Offer { tail: params.clone(), inside: false, detail: params, ..function(s, f) });
                }
            }
        }
        if self.in_state && event {
            let new = |n: &str| Offer { name: n.into(), kind: OfferKind::Event, detail: "()".into(), tail: "()".into(), inside: false };
            out.extend(["OnBeginState", "OnEndState"].into_iter().filter(|n| taken.insert(n.to_ascii_lowercase())).map(new));
        }
        out
    }

    /// What the checker sees at the place.
    fn sight(&self, lib: &Library, script: &str) -> Vec<Offer> {
        let member = matches!(self.before.last().map(|t| t.tok), Some(Tok::Op(".")));
        let src = self.source(lib, script, self.mended());
        let (chain, seen) = probe(lib, script, src.clone(), self.from as u32);
        let everywhere = || [words(&BODY), words(&TYPES), scripts(lib)].concat();
        let Some(Seen { on, locals, global }) = seen else {
            return if member { Vec::new() } else { everywhere() };
        };
        match on {
            On::Script(n) => {
                let Some(s) = lib.get(&n) else { return Vec::new() };
                s.script.functions.iter().filter(|f| f.global).map(|f| function(&s, f)).collect()
            }
            On::Of(Type::Array(t)) => {
                let find = |n: &str| Offer { name: n.into(), kind: OfferKind::Function, detail: format!("Int ({t}, Int)"), tail: "()".into(), inside: true };
                vec![plain("Length", OfferKind::Property, "Int"), find("Find"), find("RFind")]
            }
            On::Of(Type::Object(n)) => {
                let own = n.eq_ignore_ascii_case(script);
                let mut out = members(&if own { chain } else { lib.chain(&n) }, false);
                out.extend(states());
                out
            }
            On::Of(_) => Vec::new(),
            On::Names => {
                let mut out = Vec::new();
                for (at, ty) in locals {
                    let name = String::from_utf8_lossy(&src.text[at.from as usize..at.to as usize]).into_owned();
                    out.push(plain(&name, OfferKind::Local, &ty.to_string()));
                }
                let mut taken: HashSet<String> = out.iter().map(|o| o.name.to_ascii_lowercase()).collect();
                let mut more = Vec::new();
                if global {
                    more.extend(src.script.functions.iter().filter(|f| f.global).map(|f| function(&src, f)));
                } else {
                    more.extend(src.script.variables.iter().map(|v| plain(&v.name.text, OfferKind::Variable, &type_text(&v.ty))));
                    more.extend(members(&chain, true));
                    more.extend(states());
                }
                for s in src.script.imports.iter().filter_map(|i| lib.get(&i.text)) {
                    more.extend(s.script.functions.iter().filter(|f| f.global).map(|f| function(&s, f)));
                }
                more.extend(everywhere());
                out.extend(more.into_iter().filter(|o| taken.insert(o.name.to_ascii_lowercase())));
                out
            }
        }
    }
}

fn plain(name: &str, kind: OfferKind, detail: &str) -> Offer {
    Offer { name: name.into(), kind, detail: detail.into(), tail: String::new(), inside: false }
}

fn words(list: &[&str]) -> Vec<Offer> {
    list.iter().map(|w| plain(w, OfferKind::Keyword, "")).collect()
}

fn scripts(lib: &Library) -> Vec<Offer> {
    let mut v: Vec<Offer> = lib.titles().iter().map(|n| plain(n, OfferKind::Script, "")).collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Built in: they are not in the sources.
fn states() -> [Offer; 2] {
    let new = |n: &str, detail: &str, inside| Offer { name: n.into(), kind: OfferKind::Function, detail: detail.into(), tail: "()".into(), inside };
    [new("GotoState", "(String)", true), new("GetState", "String ()", false)]
}

/// Properties and functions of a script and its ancestors. `own`: its own global functions too.
fn members(chain: &[Arc<Source>], own: bool) -> Vec<Offer> {
    let mut taken = HashSet::new();
    let mut out = Vec::new();
    for (i, s) in chain.iter().enumerate() {
        for p in &s.script.properties {
            if taken.insert(p.name.key()) {
                out.push(plain(&p.name.text, OfferKind::Property, &type_text(&p.ty)));
            }
        }
        for f in s.script.functions.iter().filter(|f| !f.global || own && i == 0) {
            if taken.insert(f.name.key()) {
                out.push(function(s, f));
            }
        }
    }
    out
}

fn type_text(t: &TypeName) -> String {
    format!("{}{}", t.name.text, if t.array { "[]" } else { "" })
}

/// The parameters as they are written, in brackets.
fn params(s: &Source, f: &Function) -> String {
    let one = |p: &Param| {
        let value = p.default.as_ref().and_then(|e| s.text.get(e.span.from as usize..e.span.to as usize)).map(|v| format!(" = {}", String::from_utf8_lossy(v)));
        format!("{} {}{}", type_text(&p.ty), p.name.text, value.unwrap_or_default())
    };
    format!("({})", f.params.iter().map(one).collect::<Vec<_>>().join(", "))
}

fn function(s: &Source, f: &Function) -> Offer {
    let ret = f.ret.as_ref().map(|t| format!("{} ", type_text(t))).unwrap_or_default();
    let kind = if f.event { OfferKind::Event } else { OfferKind::Function };
    Offer { name: f.name.text.clone(), kind, detail: format!("{ret}{}", params(s, f)), tail: "()".into(), inside: !f.params.is_empty() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Library {
        let mut l = Library::default();
        l.set_text("Form", b"Scriptname Form\nInt Function GetFormID() native\nEvent OnInit()\nEndEvent\n".to_vec());
        l.set_text("Actor", b"Scriptname Actor extends Form\nFunction Kill(Actor who = None, Bool loud = false) native\nInt Property Level Auto\nEvent OnDeath(Actor killer)\nEndEvent\n".to_vec());
        l.set_text("Util", b"Scriptname Util\nFunction Wait(Float t) native global\nFunction Own() native\n".to_vec());
        l
    }

    /// The offers at `|` in a script that extends Actor.
    fn at(body: &str) -> Vec<Offer> {
        let text = format!("Scriptname Zz extends Actor\n{body}");
        let at = text.find('|').unwrap();
        complete(&lib(), "zz", text.replacen('|', "", 1).as_bytes(), at as u32).offers
    }

    fn names(body: &str) -> Vec<String> {
        at(body).into_iter().map(|o| o.name).collect()
    }

    #[test]
    fn members_after_a_dot() {
        let actor = ["Level", "Kill", "OnDeath", "GetFormID", "OnInit", "GotoState", "GetState"];
        // Unfinished lines of every kind, with blocks not closed below.
        for b in [
            "Function F(Actor a)\na.|\nEndFunction\n",
            "Function F(Actor a)\na.Ki|\nEndFunction\n",
            "Function F(Actor a)\nIf a.|\nEndFunction\n",
            "Function F(Actor a)\nWhile true\nIf (a.Le|\nInt after = 1\nEndIf\nEndFunction\nFunction G()\nEndFunction\n",
            "Function F(Actor a)\nInt x = 1 + a.| ; the level\nEndFunction\n",
            "Function F(Actor a)\nUtil.Wait(a.|\nEndFunction\n",
            "Function F(Actor a)\nUtil.Wait(a.|)\nEndFunction\n",
            "Function F(Actor a)\na.Lev| = 2\nEndFunction\n",
            "Function F(Actor[] a)\na[0].|\nEndFunction\n",
            "Function F(Form a)\n(a as Actor).|",
            "State S\nEvent OnInit()\nActor a\na.|\nEndEvent\nEndState\n",
        ] {
            assert_eq!(names(b), actor, "{b}");
        }
        assert_eq!(names("Function F()\nUtil.|\nEndFunction\n"), ["Wait"]);
        assert_eq!(names("Function F()\nInt x = G(Util.|)\nEndFunction\n"), ["Wait"]);
        assert_eq!(names("Function F(Int[] v)\nv.|\nEndFunction\n"), ["Length", "Find", "RFind"]);
        // Its own members, also those written below.
        let own = names("Function F()\nself.|\nEndFunction\nInt Property Late Auto\nFunction Last()\nEndFunction\n");
        assert_eq!(own[..3], ["Late", "F", "Last"]);
        assert!(names("Function F(Int a)\na.|\nEndFunction\n").is_empty());
        assert!(names("Function F()\nnobody.|\nEndFunction\n").is_empty());
    }

    #[test]
    fn names_in_sight() {
        let b = "Int count\nFunction F(Actor who)\nInt near = 1\nIf near > 0\nInt deep\nEndIf\n|\nInt later\nEndFunction\nFunction G() Global\nInt own\n%\nEndFunction\n";
        let v = at(&b.replace('%', ""));
        let of = |k: OfferKind| v.iter().filter(|o| o.kind == k).map(|o| &o.name[..]).collect::<Vec<_>>();
        let mut locals = of(OfferKind::Local);
        locals.sort_unstable();
        assert_eq!(locals, ["near", "who"]);
        assert_eq!((of(OfferKind::Variable), of(OfferKind::Property)), (vec!["count"], vec!["Level"]));
        assert_eq!(of(OfferKind::Function), ["F", "G", "Kill", "GetFormID", "GotoState", "GetState"]);
        assert!(of(OfferKind::Script).contains(&"Util") && of(OfferKind::Keyword).contains(&"EndIf"));
        let kill = v.iter().find(|o| o.name == "Kill").unwrap();
        assert_eq!((&kill.detail[..], &kill.tail[..], kill.inside), ("(Actor who = None, Bool loud = false)", "()", true));

        // A global function has no members.
        let v = names(&b.replace('|', "").replace('%', "|"));
        assert!(v.contains(&"own".into()) && v.contains(&"G".into()) && !v.contains(&"F".into()) && !v.contains(&"Level".into()));
        // An import brings its global functions.
        assert!(names("Import Util\nFunction F()\nWa|\nEndFunction\n").contains(&"Wait".into()));
    }

    #[test]
    fn declarations() {
        assert_eq!(at("Event On|\n").into_iter().map(|o| o.name + &o.tail).collect::<Vec<_>>(), ["OnDeath(Actor killer)", "OnInit()"]);
        // What the script already has is not offered, except in a state.
        assert_eq!(names("Event OnInit()\nEndEvent\nEvent |\n"), ["OnDeath"]);
        assert_eq!(names("Event OnInit()\nEndEvent\nState S\nEvent |\nEndState\n"), ["OnInit", "OnDeath", "OnBeginState", "OnEndState"]);
        for b in ["Function F(Ac|)\nEndFunction\n", "Function F(Int a, |\n", "Function F()\nForm f = self as |\nEndFunction\n"] {
            let v = names(b);
            assert!(v.contains(&"Actor".into()) && v.contains(&"Int".into()) && !v.contains(&"If".into()), "{b}");
        }
        assert_eq!(names("Import |\n"), ["Actor", "Form", "Util"]);
        assert!(names("Actor |\n").contains(&"Property".into()));
        // A new name, a number, a comment, a string.
        for b in ["Int Property Ab|\n", "Function F()\nInt co|\nEndFunction\n", "Function F()\nInt a = 12|\nEndFunction\n", "Function F()\n; a.|\nEndFunction\n",
            "Function F()\n;/ a.| /;\nEndFunction\n", "Function F()\nString s = \"a|\"\nEndFunction\n", "Function F()\nString s = \"a|\nEndFunction\n", "Function F(Actor a|)\nEndFunction\n"] {
            assert!(names(b).is_empty(), "{b}");
        }
    }

    /// Any place of a source gives an answer.
    #[test]
    fn every_place() {
        let text = b"Scriptname Zz extends Actor Hidden\n{doc}\nInt[] v\nAuto State S\nEvent OnInit()\n\tIf (v[0] + \\\n 1) > Level ; c\n\t\tKill(self, loud = true)\n\tElseIf \"\xE9\"\n\tEndIf\nEndEvent\nEndState\nInt Property P\nInt Function Get()\nReturn 1.5 as Int\nEndFunction\nEndProperty";
        let l = lib();
        for end in 0..=text.len() {
            for at in [0, end / 2, end] {
                let c = complete(&l, "zz", &text[..end], at as u32);
                assert!(c.from as usize <= at);
            }
            complete(&l, "zz", text, end as u32);
        }
        complete(&l, "Nobody", b"", 7);
    }
}
