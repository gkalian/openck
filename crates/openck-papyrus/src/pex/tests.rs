use super::*;

fn s(x: &str) -> Str {
    x.as_bytes().to_vec()
}

fn func(code: Vec<Instruction>) -> Function {
    Function {
        ret: 0,
        doc: 0,
        user_flags: 0,
        flags: 0,
        params: vec![(5, 6)],
        locals: vec![],
        code,
    }
}

/// Strings: 0 "", 1 MyScript, 2 Form, 3 Count, 4 int, 5 akTarget, 6 Actor, 7 hidden, 8 conditional,
/// 9 ::Count_var, 10 OnInit, 11 Target.
fn sample() -> Pex {
    let names = [
        "",
        "MyScript",
        "Form",
        "Count",
        "int",
        "akTarget",
        "Actor",
        "hidden",
        "conditional",
        "::Count_var",
        "OnInit",
        "Target",
    ];
    Pex {
        major: 3,
        minor: 2,
        game: 1,
        compiled: 0x1122_3344_5566_7788,
        source: s("MyScript.psc"),
        user: s("user"),
        machine: s("pc"),
        strings: names.iter().map(|n| s(n)).collect(),
        has_debug: 1,
        debug: Some(DebugInfo {
            modified: 7,
            functions: vec![DebugFunction {
                object: 1,
                state: 0,
                function: 10,
                kind: 0,
                lines: vec![3, 4],
            }],
        }),
        user_flags: vec![UserFlag { name: 7, bit: 0 }, UserFlag { name: 8, bit: 1 }],
        objects: vec![Object {
            name: 1,
            size: 0,
            parent: 2,
            doc: 0,
            user_flags: 0b10,
            auto_state: 0,
            variables: vec![Variable {
                name: 9,
                ty: 4,
                user_flags: 0,
                value: Data::Int(-3),
            }],
            properties: vec![
                Property {
                    name: 3,
                    ty: 4,
                    doc: 0,
                    user_flags: 0b01,
                    flags: 7,
                    auto_var: Some(9),
                    read: None,
                    write: None,
                },
                Property {
                    name: 11,
                    ty: 6,
                    doc: 0,
                    user_flags: 0,
                    flags: property_flag::READ,
                    auto_var: None,
                    read: Some(func(vec![Instruction {
                        op: 26,
                        args: vec![Data::None],
                    }])),
                    write: None,
                },
            ],
            states: vec![State {
                name: 0,
                functions: vec![(
                    10,
                    func(vec![
                        // callmethod: 3 fixed + count + 2 arguments.
                        Instruction {
                            op: 23,
                            args: vec![
                                Data::Ident(10),
                                Data::Ident(5),
                                Data::Ident(0),
                                Data::Int(2),
                                Data::Float(0.5),
                                Data::Str(3),
                            ],
                        },
                        Instruction {
                            op: 13,
                            args: vec![Data::Ident(9), Data::Bool(1)],
                        },
                    ]),
                )],
            }],
        }],
    }
}

#[test]
fn roundtrip() {
    let p = sample();
    let b = p.encode();
    let back = Pex::decode(&b).unwrap();
    assert_eq!(back.encode(), b);
    // The object size is written anew: object data + 4.
    let mut want = p.clone();
    want.objects[0].size = back.objects[0].size;
    assert_eq!(back, want);
    assert_eq!(&b[..4], &[0xFA, 0x57, 0xC0, 0xDE]);
}

#[test]
fn info() {
    let i = ScriptInfo::from_pex(&sample()).unwrap();
    assert_eq!(i.name, "MyScript");
    assert_eq!(i.parent.as_deref(), Some("Form"));
    assert_eq!(i.flags, vec!["conditional"]);
    let c = i.property("count").unwrap();
    assert!(c.auto && !c.read_only && c.has_flag("hidden"));
    assert_eq!(c.ty, "int");
    let t = i.property("Target").unwrap();
    assert!(!t.auto && t.read_only);
    assert_eq!(i.functions[0].name, "OnInit");
    assert_eq!(
        i.functions[0].params,
        vec![("akTarget".into(), "Actor".into())]
    );
}

#[test]
fn errors() {
    let b = sample().encode();
    assert_eq!(Pex::decode(&b[1..]).unwrap_err(), Error::Magic(0x57C0_DE03));
    assert!(matches!(
        Pex::decode(&b[..b.len() - 1]),
        Err(Error::Eof { .. })
    ));
    let mut extra = b.clone();
    extra.push(0);
    assert!(Pex::decode(&extra).is_err());
    // Skyrim does not know opcode 36: put it in place of assign (13).
    let mut p = sample();
    p.objects[0].states[0].functions[0].1.code[1].op = 36;
    assert!(matches!(
        Pex::decode(&p.encode()),
        Err(Error::Opcode { op: 36, .. })
    ));
}

#[test]
fn sorted_strings() {
    let p = sample();
    let mut a = p.clone();
    a.sort_strings();
    let mut sorted = p.strings.clone();
    sorted.sort();
    assert_eq!(a.strings, sorted);
    // The same meaning: names still read.
    let i = ScriptInfo::from_pex(&a).unwrap();
    assert_eq!(i.name, "MyScript");
    assert_eq!(i.property("Count").unwrap().ty, "int");
    // Permuting the table and sorting give the same result.
    let mut b = p.clone();
    b.strings.reverse();
    let n = b.strings.len() as StrId;
    b.for_each_str_id(|s| *s = n - 1 - *s);
    b.sort_strings();
    assert_eq!(a, b);
    assert_eq!(a.encode().len(), p.encode().len());
}
