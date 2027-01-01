use super::*;

use crate::vmad::Vmad;

const QF: &str = ";BEGIN FRAGMENT CODE - Do not edit anything between this and the end comment\r
;NEXT FRAGMENT INDEX 3\r
Scriptname QF_Foo_01000D62 Extends Quest Hidden\r
\r
;BEGIN ALIAS PROPERTY Boss\r
;ALIAS PROPERTY TYPE ReferenceAlias\r
ReferenceAlias Property Alias_Boss Auto\r
;END ALIAS PROPERTY\r
\r
;BEGIN FRAGMENT Fragment_2\r
Function Fragment_2()\r
;BEGIN AUTOCAST TYPE FooScript\r
Quest __temp = self as Quest\r
FooScript kmyQuest = __temp as FooScript\r
;END AUTOCAST\r
;BEGIN CODE\r
kmyQuest.Go()\r
;END CODE\r
EndFunction\r
;END FRAGMENT\r
\r
;END FRAGMENT CODE - Do not edit anything between this and the begin comment\r
\r
Quest Property Other  Auto  \r
";

#[test]
fn parse_render() {
    let s = Source::parse(QF).unwrap();
    assert_eq!(s.render(), QF);
    assert_eq!((s.next_index, &s.script[..], &s.extends[..]), (3, "QF_Foo_01000D62", "Quest"));
    assert_eq!(s.flags, ["Hidden"]);
    let f = s.fragment("fragment_2").unwrap();
    assert_eq!(f.index(), Some(2));
    assert_eq!(f.autocast, Some(Autocast::quest("FooScript")));
    assert_eq!(f.code, ["kmyQuest.Go()"]);
    assert_eq!(s.aliases().next().unwrap().alias, "Boss");
    assert_eq!(s.tail, "\r\n\r\nQuest Property Other  Auto  \r\n");
    assert_eq!(s.other_lines(), 0);
    // Non-ASCII bytes are lossless.
    let b = QF.replace("Go()", "Go() ; \u{e9}").chars().map(|c| c as u8).collect::<Vec<u8>>();
    assert_eq!(Source::parse_bytes(&b).unwrap().to_bytes(), b);
    assert!(Source::parse("Scriptname Foo").is_err());
}

#[test]
fn hand_edited_lines_kept() {
    let t = QF.replace(";BEGIN FRAGMENT Fragment_2", "Int x\r\n;BEGIN FRAGMENT Fragment_2");
    let s = Source::parse(&t).unwrap();
    assert_eq!(s.other_lines(), 1);
    assert_eq!(s.render(), t);
}

#[test]
fn new_like_ck() {
    let mut s = Source::new(Kind::Info, "TIF__0001362F");
    let n = s.add_fragment(Kind::Info, &["GetOwningQuest().SetStage(10)"], None);
    assert_eq!(n, "Fragment_0");
    let want = ";BEGIN FRAGMENT CODE - Do not edit anything between this and the end comment\r
;NEXT FRAGMENT INDEX 1\r
Scriptname TIF__0001362F Extends TopicInfo Hidden\r
\r
;BEGIN FRAGMENT Fragment_0\r
Function Fragment_0(ObjectReference akSpeakerRef)\r
Actor akSpeaker = akSpeakerRef as Actor\r
;BEGIN CODE\r
GetOwningQuest().SetStage(10)\r
;END CODE\r
EndFunction\r
;END FRAGMENT\r
\r
;END FRAGMENT CODE - Do not edit anything between this and the begin comment\r
";
    assert_eq!(s.render(), want);
    assert_eq!(Source::parse(want).unwrap(), s);
}

#[test]
fn add_remove_aliases() {
    let mut s = Source::parse(QF).unwrap();
    // The counter lags: the number after the largest is used.
    s.next_index = 1;
    let n = s.add_fragment(Kind::Quest, &["Stop()"], None);
    assert_eq!((n.as_str(), s.next_index), ("Fragment_3", 4));
    let names: Vec<&str> = s.fragments().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Fragment_3", "Fragment_2"]);
    assert!(s.remove_fragment("Fragment_2").is_some());
    assert!(s.remove_fragment("Fragment_2").is_none());
    s.set_aliases(&[
        AliasProperty { alias: "A".into(), type_name: "ReferenceAlias".into() },
        AliasProperty { alias: "L".into(), type_name: "LocationAlias".into() },
    ]);
    let t = s.render();
    assert!(t.contains("\r\n\r\n;BEGIN ALIAS PROPERTY A\r\n;ALIAS PROPERTY TYPE ReferenceAlias\r\nReferenceAlias Property Alias_A Auto\r\n;END ALIAS PROPERTY\r\n\r\n;BEGIN ALIAS PROPERTY L\r\n"));
    assert!(!t.contains("Boss"));
    assert!(t.contains(";END ALIAS PROPERTY\r\n\r\n;BEGIN FRAGMENT Fragment_3\r\n"));
    assert_eq!(Source::parse(&t).unwrap(), s);
}

#[test]
fn names() {
    let f = FormId(0x0100_0D62);
    assert_eq!(script_name(Kind::Quest, "", "Foo", f), "QF_Foo_01000D62");
    assert_eq!(script_name(Kind::Info, "", "", FormId(0x1362F)), "TIF__0001362F");
    // The CK rule: the whole name is at most 38 characters (37 without a prefix).
    let long = "AstridNightMotherEnterSceneLong";
    assert_eq!(script_name(Kind::Scene, "DLC1", long, f), "DLC1_SF_AstridNightMotherEnte_01000D62");
    assert_eq!(script_name(Kind::Quest, "", long, f), "QF_AstridNightMotherEnterSce_01000D62");
    assert_eq!(script_name(Kind::Info, "", long, f), "TIF_AstridNightMotherEnterSc_01000D62");
    assert_eq!(script_name(Kind::Perk, "", long, f), "PRKF_AstridNightMotherEnterS_01000D62");
    assert_eq!(script_name(Kind::Scene, "AP_", "LO_NB01_Confrontation", f), "AP__SF_LO_NB01_Confrontation_01000D62");
    assert_eq!(script_name_n(Kind::Quest, "", long, f, 1), "QF_AstridNightMotherEnterS_01000D62_1");
    assert_eq!(Kind::of(Sig(*b"PERK")), Some(Kind::Perk));
    assert_eq!(Kind::of(Sig(*b"WEAP")), None);
}

#[test]
fn bind_and_check() {
    let mut v = Vmad { version: 5, object_format: 2, ..Default::default() };
    assert_eq!(bind(&mut v, Slot::InfoEnd, "TIF_X_01000801", "Fragment_0").unwrap(), None);
    assert_eq!(bind(&mut v, Slot::InfoBegin, "TIF_X_01000801", "Fragment_1").unwrap(), None);
    let Some(crate::vmad::Fragments::Info(e)) = &v.fragments else { panic!() };
    assert_eq!(e.flags, 3);
    // In bit order: Begin, End.
    let fs: Vec<&[u8]> = e.fragments.iter().map(|f| &f.function[..]).collect();
    assert_eq!(fs, [&b"Fragment_1"[..], b"Fragment_0"]);
    assert!(e.fragments.iter().all(|f| f.unknown == 1 && f.script == b"TIF_X_01000801"));
    assert_eq!(v.scripts.len(), 1);
    assert_eq!(
        bind(&mut v, Slot::InfoBegin, "TIF_X_01000801", "Fragment_2").unwrap().as_deref(),
        Some("Fragment_1")
    );
    assert!(matches!(bind(&mut v, Slot::InfoBegin, "TIF_Y", "F"), Err(BindError::OtherFile { .. })));
    assert!(matches!(bind(&mut v, Slot::Stage { stage: 1, log_entry: 0 }, "TIF_X_01000801", "F"), Err(BindError::WrongKind { .. })));
    // The VMAD codec accepts the result.
    let enc = v.encode();
    assert_eq!(Vmad::decode(&enc, Sig(*b"INFO")).unwrap(), v);

    let mut src = Source::new(Kind::Info, "TIF_X_01000801");
    src.add_fragment(Kind::Info, &[], None);
    src.add_fragment(Kind::Info, &[], None);
    let fr = v.fragments.as_ref().unwrap();
    // Fragment_2 is bound but missing in the PSC; Fragment_1 in the PSC is extra.
    let p = check(fr, &src);
    assert!(p.contains(&Problem::Missing("Fragment_2".into())));
    assert!(p.contains(&Problem::Unused("Fragment_1".into())));
    assert_eq!(unbind(&mut v, Slot::InfoBegin).as_deref(), Some("Fragment_2"));
    assert_eq!(unbind(&mut v, Slot::PackageChange), None);
    let fr = v.fragments.as_ref().unwrap();
    assert_eq!(check(fr, &src), [Problem::Unused("Fragment_1".into())]);
}

#[test]
fn bind_quest_perk_scene() {
    let mut v = Vmad::default();
    bind(&mut v, Slot::Stage { stage: 20, log_entry: 0 }, "QF_Q", "Fragment_0").unwrap();
    bind(&mut v, Slot::Stage { stage: 10, log_entry: 0 }, "QF_Q", "Fragment_1").unwrap();
    let Some(crate::vmad::Fragments::Quest(q)) = &v.fragments else { panic!() };
    assert_eq!(q.fragments.iter().map(|f| f.stage).collect::<Vec<_>>(), [20, 10]);
    assert_eq!(unbind(&mut v, Slot::Stage { stage: 20, log_entry: 0 }).as_deref(), Some("Fragment_0"));

    let mut v = Vmad::default();
    bind(&mut v, Slot::PerkEntry { index: 5 }, "PRKF_P", "Fragment_5").unwrap();
    bind(&mut v, Slot::PerkEntry { index: 1 }, "PRKF_P", "Fragment_1").unwrap();
    let Some(crate::vmad::Fragments::Perk(p)) = &v.fragments else { panic!() };
    assert_eq!(p.fragments.iter().map(|f| f.index).collect::<Vec<_>>(), [1, 5]);

    let mut v = Vmad::default();
    bind(&mut v, Slot::Phase { phase: 2, on_completion: true }, "SF_S", "Fragment_0").unwrap();
    bind(&mut v, Slot::SceneEnd, "SF_S", "Fragment_1").unwrap();
    let Some(crate::vmad::Fragments::Scene(s)) = &v.fragments else { panic!() };
    assert_eq!((s.events.flags, s.phases[0].flags, s.phases[0].phase), (2, 2, 2));
}

/// The CK order is a hash table by number; samples from Skyrim.esm.
#[test]
fn ck_order_like_skyrim() {
    assert_eq!(ck_order(&[0, 10, 200]), [0, 200, 10]); // 0010FF8F
    assert_eq!(ck_order(&[1, 20, 200]), [20, 200, 1]); // 0010FE25
    assert_eq!(ck_order(&[0, 1, 2]), [0, 2, 1]); // journal entries of one stage
    assert_eq!(ck_order(&(0..10).collect::<Vec<_>>()), [0, 5, 1, 4, 7, 9, 2, 6, 3, 8]); // the table grows from 8 to 16
}

#[test]
fn bind_like_ck() {
    let stages = |v: &Vmad| match &v.fragments {
        Some(crate::vmad::Fragments::Quest(q)) => q.fragments.iter().map(|f| (f.stage, f.log_entry)).collect::<Vec<_>>(),
        _ => panic!(),
    };
    let mut v = Vmad::default();
    for (n, (stage, log_entry)) in [(200, 0), (10, 0), (0, 0), (10, 1), (10, 2)].into_iter().enumerate() {
        bind(&mut v, Slot::Stage { stage, log_entry }, "QF_Q", &format!("Fragment_{n}")).unwrap();
    }
    assert_eq!(stages(&v), [(0, 0), (200, 0), (10, 0), (10, 2), (10, 1)]);

    // The plugin's own order is kept: a new stage goes after its closest predecessor in CK order (0, 200, 10).
    let mut v = Vmad {
        fragments: Some(crate::vmad::Fragments::Quest(crate::vmad::QuestFragments {
            version: 2,
            file: b"QF_Q".to_vec(),
            fragments: [10, 0]
                .map(|stage| crate::vmad::QuestFragment { stage, unknown: 1, script: b"QF_Q".to_vec(), ..Default::default() })
                .to_vec(),
            aliases: None,
        })),
        ..Vmad::default()
    };
    bind(&mut v, Slot::Stage { stage: 200, log_entry: 0 }, "QF_Q", "C").unwrap();
    assert_eq!(stages(&v), [(10, 0), (0, 0), (200, 0)]);

    let mut v = Vmad::default();
    bind(&mut v, Slot::Phase { phase: 3, on_completion: true }, "SF_S", "A").unwrap();
    bind(&mut v, Slot::Phase { phase: 11, on_completion: true }, "SF_S", "B").unwrap();
    bind(&mut v, Slot::Phase { phase: 3, on_completion: false }, "SF_S", "C").unwrap();
    let Some(crate::vmad::Fragments::Scene(s)) = &v.fragments else { panic!() };
    let got: Vec<_> = s.phases.iter().map(|p| (p.phase, p.flags)).collect();
    let want: Vec<_> = ck_order(&[3, 11]).into_iter().flat_map(|p| if p == 3 { vec![(3, 1), (3, 2)] } else { vec![(11, 2)] }).collect();
    assert_eq!(got, want);

    // A timer has a number of its own kind and stands before the phases.
    bind(&mut v, Slot::Timer { action: 3 }, "SF_S", "T").unwrap();
    let list = |v: &Vmad| match &v.fragments {
        Some(crate::vmad::Fragments::Scene(s)) => s.phases.iter().map(|p| (p.phase, p.flags)).collect::<Vec<_>>(),
        _ => panic!(),
    };
    assert_eq!(list(&v), [vec![(3, 0)], want.clone()].concat());
    assert_eq!(unbind(&mut v, Slot::Timer { action: 3 }).as_deref(), Some("T"));
    assert_eq!(list(&v), want);
}
