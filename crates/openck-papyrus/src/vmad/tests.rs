use openck_conditions::NoNames;

use super::*;

fn prop(name: &str, flags: u8, value: Value) -> Property {
    Property {
        name: name.into(),
        flags,
        value,
    }
}

fn sample(object_format: i16) -> Vmad {
    let o = Object {
        form: 0x0001_2345,
        alias: -1,
        unused: 0xBEEF,
    };
    Vmad {
        version: 5,
        object_format,
        scripts: vec![Script {
            name: b"MyScript".to_vec(),
            flags: script_flag::LOCAL,
            properties: vec![
                prop("None", 1, Value::None(0)),
                prop("Odd", 1, Value::None(7)),
                prop("Obj", 1, Value::Object(o)),
                prop("Str", 1, Value::String(b"text".to_vec())),
                prop("I", 1, Value::Int(-5)),
                prop("F", 1, Value::Float(1.5)),
                prop("B", 3, Value::Bool(2)),
                prop("Objs", 1, Value::Objects(vec![o, Object::form(0x14)])),
                prop("Strs", 1, Value::Strings(vec![b"a".to_vec(), vec![]])),
                prop("Is", 1, Value::Ints(vec![1, 2])),
                prop("Fs", 1, Value::Floats(vec![0.5])),
                prop("Bs", 1, Value::Bools(vec![0, 1])),
            ],
        }],
        fragments: None,
        tail: vec![],
    }
}

fn roundtrip(v: &Vmad, sig: &[u8; 4]) -> Vmad {
    let bytes = v.encode();
    let back = Vmad::decode(&bytes, Sig(*sig)).unwrap();
    assert_eq!(back.encode(), bytes);
    back
}

#[test]
fn values_both_object_formats() {
    for fmt in [1, 2] {
        let mut v = sample(fmt);
        // A NaN with a payload: the bits are kept (we compare bytes, NaN ≠ NaN).
        let nan = prop("Nan", 1, Value::Float(f32::from_bits(0x7FC0_0001)));
        v.scripts[0].properties.push(nan);
        let back = roundtrip(&v, b"ACTI");
        assert_eq!(back.scripts[0].properties.len(), 13);
        assert_eq!(
            back.scripts[0].property("obj").unwrap().value,
            Value::Object(Object {
                form: 0x0001_2345,
                alias: -1,
                unused: 0xBEEF
            })
        );
    }
    // Format 1: FormID first.
    let b = sample(1).encode();
    let at = b.windows(3).position(|w| w == b"Obj").unwrap() + 5;
    assert_eq!(&b[at..at + 4], &0x0001_2345u32.to_le_bytes());
}

#[test]
fn fragments_all_kinds() {
    let frag = |f: &str| Fragment {
        unknown: 0,
        script: b"TIF__0001ABCD".to_vec(),
        function: f.into(),
    };
    let mut v = sample(2);
    v.fragments = Some(Fragments::Info(EventFragments {
        version: 2,
        flags: 0b11,
        file: b"TIF__0001ABCD".to_vec(),
        fragments: vec![frag("Fragment_0"), frag("Fragment_1")],
    }));
    roundtrip(&v, b"INFO");

    v.fragments = Some(Fragments::Pack(EventFragments {
        version: 2,
        flags: 0b101,
        file: b"PF_X".to_vec(),
        fragments: vec![frag("Begin"), frag("Change")],
    }));
    roundtrip(&v, b"PACK");

    v.fragments = Some(Fragments::Scene(SceneFragments {
        events: EventFragments {
            version: 2,
            flags: 0b10,
            file: b"SF_X".to_vec(),
            fragments: vec![frag("End")],
        },
        phases: vec![PhaseFragment {
            flags: 1,
            phase: 3,
            unknown: 0,
            script: b"SF_X".to_vec(),
            function: b"Fragment_3".to_vec(),
        }],
    }));
    roundtrip(&v, b"SCEN");

    v.fragments = Some(Fragments::Perk(PerkFragments {
        version: 2,
        file: b"PRKF_X".to_vec(),
        fragments: vec![PerkFragment {
            index: 1,
            unknown: 0,
            script: b"PRKF_X".to_vec(),
            function: b"Fragment_1".to_vec(),
        }],
    }));
    roundtrip(&v, b"PERK");

    for aliases in [
        None,
        Some(vec![]),
        Some(vec![AliasScripts {
            object: Object {
                form: 0,
                alias: 2,
                unused: 0,
            },
            version: 5,
            object_format: 2,
            scripts: sample(2).scripts,
        }]),
    ] {
        v.fragments = Some(Fragments::Quest(QuestFragments {
            version: 2,
            file: b"QF_MyQuest_0001ABCD".to_vec(),
            fragments: vec![QuestFragment {
                stage: 10,
                log_entry: 0,
                unknown: 0,
                script: b"QF_MyQuest_0001ABCD".to_vec(),
                function: b"Fragment_0".to_vec(),
            }],
            aliases,
        }));
        let back = roundtrip(&v, b"QUST");
        assert_eq!(back.fragments, v.fragments);
        let n = 1 + aliases_len(&back);
        assert_eq!(back.all_scripts().count(), n);
    }
}

fn aliases_len(v: &Vmad) -> usize {
    match &v.fragments {
        Some(Fragments::Quest(q)) => q.aliases.iter().flatten().map(|a| a.scripts.len()).sum(),
        _ => 0,
    }
}

#[test]
fn tail_and_truncated() {
    let mut v = sample(2);
    v.tail = vec![1, 2, 3];
    // ACTI has no fragments: extra bytes go to tail.
    assert_eq!(roundtrip(&v, b"ACTI").tail, vec![1, 2, 3]);
    let b = sample(2).encode();
    let e = Vmad::decode(&b[..b.len() - 1], Sig(*b"ACTI")).unwrap_err();
    assert!(matches!(e, Error::Eof { .. }), "{e}");
    // A huge counter does not eat memory.
    let mut b = vec![5, 0, 2, 0, 1, 0, 1, 0, b'X', 0, 0xFF, 0xFF];
    b.extend([0; 4]);
    assert!(Vmad::decode(&b, Sig(*b"ACTI")).is_err());
}

#[test]
fn checks() {
    let mut v = sample(2);
    v.scripts.push(Script {
        name: b"myscript".to_vec(),
        flags: script_flag::REMOVED,
        properties: vec![],
    });
    v.scripts[0].properties.push(prop("i", 1, Value::Int(1)));
    v.fragments = Some(Fragments::Info(EventFragments {
        version: 2,
        flags: 0b11,
        file: b"TIF__X".to_vec(),
        fragments: vec![Fragment {
            unknown: 0,
            script: b"TIF__X".to_vec(),
            function: b"Fragment_0".to_vec(),
        }],
    }));
    let ps = check(&v, &NoNames, &|n| n == "MyScript");
    assert_eq!(
        ps,
        vec![
            Problem::DuplicateProperty {
                script: "MyScript".into(),
                property: "i".into()
            },
            // A removed script is not checked against its PEX, but the repeated name is visible.
            Problem::DuplicateScript("myscript".into()),
            Problem::FragmentCount {
                flags: 2,
                fragments: 1
            },
            Problem::MissingFragmentScript("TIF__X".into()),
        ]
    );
    assert_eq!(pex_path("TIF__X"), "scripts\\TIF__X.pex");
}

#[test]
fn text() {
    let v = sample(2);
    let t: Vec<String> = v.scripts[0]
        .properties
        .iter()
        .map(|p| format!("{} {}", p.value.type_name(), p.value.to_text(&NoNames)))
        .collect();
    assert_eq!(t[2], "Form 0x00012345");
    assert_eq!(t[6], "Bool bool(2)");
    assert_eq!(t[7], "Form[] [0x00012345, 0x00000014]");
    assert_eq!(t[8], "String[] [\"a\", \"\"]");
    let a = Value::Object(Object {
        form: 0x10,
        alias: 3,
        unused: 0,
    });
    assert_eq!(a.to_text(&NoNames), "alias 3 of 0x00000010");
}
