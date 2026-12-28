//! Parsing and checks on small sources (the rules were taken from PapyrusCompiler: the `ask` example).
use openck_papyrus::psc::{Kind, Library, check, line_col, parse};

fn errors(body: &str) -> Vec<(u32, Kind, bool)> {
    let mut lib = Library::default();
    lib.set_text("Form", b"Scriptname Form\nInt Function GetFormID() native\n".to_vec());
    lib.set_text("Actor", b"Scriptname Actor extends Form\nFunction Kill(Actor who = None) native\nInt Property Level = 1 AutoReadOnly\n".to_vec());
    lib.set_text("Util", b"Scriptname Util\nFunction Wait(Float t) native global\n".to_vec());
    let text = format!("Scriptname Zz extends Form\n{body}");
    lib.set_text("Zz", text.clone().into_bytes());
    let a = check(&lib, "zz");
    a.errors.iter().map(|e| (line_col(text.as_bytes(), e.span.from).0 - 1, e.kind, e.warning)).collect()
}

#[test]
fn good() {
    for b in [
        "Int a = -1\nActor Property p = None Auto Hidden\nInt[] v\n",
        "Function F(Actor a = None, Int n = 2)\nif !a || n < 3 && (a as Form) != self\nUtil.Wait(n)\nelseif n\na.Kill()\nelse\na.Kill(who = a)\nendif\nEndFunction\n",
        "Int[] v\nFunction F()\nv = new Int[3]\nInt i = v.Length - 1\nwhile i >= 0\nv[i] = v.Find(i)\ni -= 1\nendwhile\nEndFunction\n",
        "Event E()\nEndEvent\nAuto State S\nEvent E()\nGoToState(\"\")\nEndEvent\nEvent OnBeginState()\nEndEvent\nEndState\n",
        "Import Util\n;/ много\nстрок /;\nFunction F()\n{описание}\nWait( \\ ; перенос\n 1.5)\nEndFunction\n",
        "Int Property P\nInt Function Get()\nreturn 0x1F\nEndFunction\nFunction Set(Int x)\nEndFunction\nEndProperty\n",
        "String Function F()\nreturn \"a\\n\\\"\" + 1 + self\nEndFunction\n",
    ] {
        assert_eq!(errors(b), [], "{b}");
    }
}

#[test]
fn bad() {
    use Kind::*;
    for (b, line, kind) in [
        ("Function F()\nInt x = \"a\"\nEndFunction\n", 2, TypeMismatch),
        ("Function F()\nx = 1\nEndFunction\n", 2, UndefinedVariable),
        ("Function F()\nInt x = 5-1\nEndFunction\n", 2, Syntax),
        ("Function F(Int[] a)\na[0] += 1\nEndFunction\n", 2, Syntax),
        ("Function F()\nBool x = !!true\nEndFunction\n", 2, Syntax),
        ("Function F()\nActor a = None as Actor\nEndFunction\n", 2, TypeMismatch),
        ("Function F()\nActor a = self\nEndFunction\n", 2, TypeMismatch),
        ("Function F(Actor a)\na.Level = 2\nEndFunction\n", 2, ReadOnly),
        ("Function F(Actor a)\na.Nope()\nEndFunction\n", 2, UnknownMember),
        ("Function F(Actor a)\na.Kill(1)\nEndFunction\n", 2, TypeMismatch),
        ("Function F(Actor a)\na.Kill(a, a)\nEndFunction\n", 2, Arguments),
        ("Function F(Actor a)\na.Kill(a,)\nEndFunction\n", 2, Syntax),
        ("Function F()\nUtil.Wait()\nEndFunction\n", 2, Arguments),
        ("Nope Property p Auto\n", 1, UnknownType),
        ("Float a = 1\n", 1, TypeMismatch),
        ("Int Property p AutoReadOnly\n", 1, Syntax),
        ("Function F() Global\nself.GetFormID()\nEndFunction\n", 2, UndefinedVariable),
        ("State S\nFunction New2()\nEndFunction\nEndState\n", 2, UnknownMember),
        ("Float Function GetFormID()\nreturn 1.0\nEndFunction\n", 1, TypeMismatch),
        ("Function F()\nInt[] a = new Int[129]\nEndFunction\n", 2, Other),
        ("Function F()\nif true\nEndFunction\n", 3, Syntax),
    ] {
        let e = errors(b);
        assert_eq!(e.first().map(|e| (e.0, e.1, e.2)), Some((line, kind, false)), "{b}");
    }
    // The compiler accepts it, but it is almost certainly a mistake.
    let e = errors("Function C()\nEndFunction\nFunction F()\nBool b = C()\nk = 1\nInt k\nEndFunction\n");
    assert_eq!(e, [(4, TypeMismatch, true), (5, UndefinedVariable, true)]);
}

#[test]
fn cycles_and_missing() {
    let mut lib = Library::default();
    lib.set_text("A", b"Scriptname A extends B\nFunction F()\nG()\nEndFunction\n".to_vec());
    lib.set_text("B", b"Scriptname B extends A\n".to_vec());
    assert!(!check(&lib, "a").errors.is_empty());
    assert_eq!(check(&lib, "нет").errors[0].kind, Kind::MissingScript);
    lib.set_text("C", b"Scriptname D\n".to_vec());
    assert_eq!(check(&lib, "c").errors[0].kind, Kind::FileName);
}

#[test]
fn hostile() {
    let deep = |a: &str, b: &str| format!("Scriptname Z\nFunction F()\nInt x = {}1{}\nEndFunction\n", a.repeat(100_000), b.repeat(100_000));
    for t in [deep("(", ")"), deep("a[", "]"), deep("f(", ")"), deep("1 + ", ""), deep("x.", ""), deep("!", ""), deep("new Int[", "]")] {
        assert!(!parse(t.as_bytes()).1.is_empty());
    }
    let ifs = format!("Scriptname Z\nFunction F()\n{}EndFunction\n", "if 1\n".repeat(50_000));
    assert!(!parse(ifs.as_bytes()).1.is_empty());
    for t in [&b""[..], b"\xFF\xFE", b"\"", b"{", b";/", b"\\", b"Scriptname", b"Scriptname A extends", b"\xEF\xBB\xBF"] {
        parse(t);
    }
    // Random bytes and truncations of a real source.
    let base = b"Scriptname A extends B Hidden\n{d}\nInt Property p = 1 Auto\nState S\nEvent E(Int a = 1)\nif a[1].b(c = 2) as D\nx += -1.5\nendif\nEndEvent\nEndState\n";
    let mut r = 7u64;
    for _ in 0..200_000 {
        let mut t = base.to_vec();
        for _ in 0..4 {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            let i = (r >> 8) as usize % t.len().max(1);
            if t.len() < 2 {
                break;
            }
            match r & 3 {
                0 => t[i] = (r >> 40) as u8,
                1 => drop(t.remove(i)),
                2 => t.insert(i, b"(){}[]\"\\;/.,=-"[(r >> 40) as usize % 14]),
                _ => t.truncate(i.max(1)),
            }
        }
        let (_, e) = parse(&t);
        assert!(e.iter().all(|e| e.span.from <= e.span.to && e.span.to as usize <= t.len() + 2));
    }
}
