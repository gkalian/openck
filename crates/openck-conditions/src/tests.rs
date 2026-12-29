use std::collections::HashMap;

use openck_esp::{Field, Sig};

use crate::*;

/// Names for tests: editor ID ↔ FormID and record type.
struct Map(HashMap<u32, (&'static str, &'static [u8; 4])>);

impl Map {
    fn new() -> Map {
        Map(HashMap::from([
            (0x0002_610C, ("MQ101", b"QUST")),
            (0x0000_0007, ("Player", b"NPC_")),
            (0x0001_2EB7, ("IronSword", b"WEAP")),
            (0x0000_0039, ("GameDaysPassed", b"GLOB")),
            (0x0001_A2B3, ("MyRef", b"REFR")),
            (0x0001_A2B4, ("Has Space", b"REFR")),
            (0x0002_8170, ("CrimeFactionWhiterun", b"FACT")),
        ]))
    }
}

impl Names for Map {
    fn name(&self, id: u32) -> Option<String> {
        if id == PLAYER_REF {
            return Some("PlayerRef".into());
        }
        self.0.get(&id).map(|x| x.0.to_string())
    }
    fn find(&self, name: &str) -> Option<u32> {
        if name.eq_ignore_ascii_case("PlayerRef") {
            return Some(PLAYER_REF);
        }
        self.0
            .iter()
            .find(|(_, v)| v.0.eq_ignore_ascii_case(name))
            .map(|(k, _)| *k)
    }
    fn sig(&self, id: u32) -> Option<Sig> {
        if id == PLAYER_REF {
            return Some(Sig::new(b"PLYR"));
        }
        self.0.get(&id).map(|x| Sig::new(x.1))
    }
}

fn ctda(c: &Condition) -> Vec<u8> {
    c.ctda_bytes()
}

/// Parse, show, parse again: the text is stable, the condition is the same.
fn roundtrip(text: &str, names: &dyn Names) -> Condition {
    let c = Condition::parse(text, names).unwrap_or_else(|e| panic!("{text}: {e}"));
    let again = c.to_text(names);
    assert_eq!(again, text, "текст после разбора");
    assert_eq!(Condition::parse(&again, names).unwrap(), c);
    assert_eq!(c, c.canonical(), "разобранное условие — каноническое");
    c
}

#[test]
fn bytes_roundtrip_keeps_unused() {
    let mut b = vec![0u8; 32];
    b[0] = 3 << 5 | flag::OR;
    b[1..4].copy_from_slice(&[0xAA, 0xBB, 0xCC]);
    b[4..8].copy_from_slice(&10f32.to_bits().to_le_bytes());
    b[8..10].copy_from_slice(&58u16.to_le_bytes());
    b[10..12].copy_from_slice(&[0xDD, 0xEE]);
    b[12..16].copy_from_slice(&0x0002_610Cu32.to_le_bytes());
    b[16..20].copy_from_slice(&0x1234_5678u32.to_le_bytes()); // garbage: GetStage has one parameter
    b[24..28].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes()); // garbage: Run On = Subject
    b[28..32].copy_from_slice(&(-1i32).to_le_bytes());
    let c = Condition::decode(&b).unwrap();
    assert_eq!(c.op, Op::Ge);
    assert!(c.is_or());
    assert_eq!(c.comparison(), Comparison::Float(10.0));
    assert_eq!(ctda(&c), b);
    let k = c.canonical();
    assert_eq!(k.unused, [0; 5]);
    assert_eq!((k.params[1], k.reference), (0, 0));

    // Old 28-byte CTDA: no parameter 3.
    let c = Condition::decode(&b[..28]).unwrap();
    assert_eq!(c.param3, None);
    assert_eq!(ctda(&c), &b[..28]);
    assert_eq!(c.canonical().param3, Some(-1));

    assert_eq!(Condition::decode(&b[..24]), Err(Error::Size(24)));
}

#[test]
fn text_forms() {
    let m = Map::new();
    let c = roundtrip("GetStage(MQ101) >= 10 AND", &m);
    assert_eq!((c.function, c.params[0], c.op), (58, 0x0002_610C, Op::Ge));
    assert_eq!(c.comparison(), Comparison::Float(10.0));

    roundtrip("GetStageDone(MQ101, 200) == 1 OR", &m);
    let c = roundtrip("Target.GetActorValue(Health) < 0.5 OR", &m);
    assert_eq!(c.run_on, run_on::TARGET);
    assert!(c.is_or());
    let c = roundtrip(
        "Reference(MyRef).GetDistance(PlayerRef) <= 500 AND [swap]",
        &m,
    );
    assert_eq!(
        (c.run_on, c.reference, c.params[0]),
        (run_on::REFERENCE, 0x0001_A2B3, PLAYER_REF)
    );
    assert!(c.has(flag::SWAP));
    // The value is a global variable.
    let c = roundtrip("GetGlobalValue(GameDaysPassed) > GameDaysPassed AND", &m);
    assert_eq!(c.comparison(), Comparison::Global(0x39));
    // Aliases: the reference parameter is an alias number, the flag is set automatically.
    let c = roundtrip("QuestAlias(3).GetIsID(Player) == 1 AND", &m);
    assert_eq!(c.param3, Some(3));
    let c = roundtrip("GetDistance(Alias(2)) < 100 AND", &m);
    assert!(c.has(flag::ALIASES));
    assert_eq!(c.params[0], 2);
    let c = roundtrip("GetDistance(PackData(1)) < 100 AND", &m);
    assert!(c.has(flag::PACKDATA));
    // A flag without a reference parameter shows up as a tag.
    let c = roundtrip("GetDead() == 0 AND [aliases]", &m);
    assert!(c.has(flag::ALIASES));
    // The string parameter is in CIS2.
    let c = roundtrip("GetVMQuestVariable(MQ101, \"::Done_var\") == 1 AND", &m);
    assert_eq!(c.string(1), Some(&b"::Done_var"[..]));
    assert_eq!(
        c.encode().iter().map(|f| f.sig).collect::<Vec<_>>(),
        [CTDA, CIS2]
    );
    // Old GetQuestVariable: no CIS, the variable number is in the parameter itself.
    let c = roundtrip("GetQuestVariable(MQ101, 8) == 1 AND", &m);
    assert_eq!((c.params[1], &c.strings), (8, &[None, None]));
    // Event data; a name with a space is quoted.
    let c = roundtrip("EventData(\"Actor 1\").GetIsID(Player) == 1 AND", &m);
    assert_eq!(c.run_on, run_on::EVENT_DATA);
    roundtrip("Reference(\"Has Space\").GetDead() == 1 AND", &m);
    // Without names: FormIDs; 0 is None; an unknown function by number.
    roundtrip("GetIsID(0x00012EB7) == 1 AND", &NoNames);
    roundtrip("GetIsID(None) == 1 AND", &NoNames);
    roundtrip("Fn9999(0x00000001, 0x00000002) == 0 AND", &NoNames);
    roundtrip("GetDead() == bits(0x7FC00000) AND [p3=5]", &NoNames);
    roundtrip("GetDead() == 1e-7 AND", &NoNames);
    roundtrip("GetDead() == -0 AND", &NoNames);
    // Case and spaces do not matter; AND by default.
    let c = Condition::parse("  target . getactorvalue ( health )<0.5", &m).unwrap();
    assert_eq!(c.to_text(&m), "Target.GetActorValue(Health) < 0.5 AND");
}

#[test]
fn parse_errors() {
    let m = Map::new();
    let e = |s: &str| Condition::parse(s, &m).unwrap_err().to_string();
    assert_eq!(e("GetStag(MQ101) == 1"), "position 0: no function 'GetStag'");
    assert_eq!(e("GetStage(MQ102) == 1"), "position 9: no form 'MQ102'");
    assert_eq!(
        e("GetStage(MQ101) = 1"),
        "position 16: expected an operator (==, !=, >, >=, <, <=)"
    );
    assert_eq!(
        e("GetStage() == 1"),
        "position 15: GetStage has no parameter 1"
    );
    assert_eq!(
        e("GetDead(1) == 1"),
        "position 8: GetDead has no parameter 1: write _"
    );
    assert_eq!(
        e("Moon.GetDead() == 1").split(" (").next().unwrap(),
        "position 0: no Run On 'Moon'"
    );
    assert_eq!(
        e("GetDead() == 1 AND [p4]"),
        "position 20: no label 'p4' (swap, aliases, packdata, p3=N)"
    );
    assert_eq!(
        e("GetDead() == 1 OR x"),
        "position 18: something extra at the end of the condition"
    );
    assert_eq!(
        e("GetActorValue(Mana) == 1"),
        "position 14: no value 'Mana'"
    );
}

#[test]
fn groups_or_before_and() {
    let m = Map::new();
    let list: Vec<Condition> = [
        "GetDead() == 0 OR",
        "GetStage(MQ101) >= 10 AND",
        "GetIsID(Player) == 1 OR",
        "GetDead() == 1 OR",
    ]
    .iter()
    .map(|s| Condition::parse(s, &m).unwrap())
    .collect();
    // The OR of the last condition joins nothing: (A OR B) AND (C OR D).
    assert_eq!(groups(&list), vec![0..2, 2..4]);
    assert_eq!(
        expression(&list, &m),
        "(GetDead() == 0 OR GetStage(MQ101) >= 10) AND (GetIsID(Player) == 1 OR GetDead() == 1)"
    );
    assert_eq!(groups(&list[1..]), vec![0..1, 1..3]);
    assert_eq!(
        expression(&list[..2], &m),
        "GetDead() == 0 OR GetStage(MQ101) >= 10"
    );
}

const QUST: &[[u8; 4]] = &[*b"QUST"];
const GLOB: &[[u8; 4]] = &[*b"GLOB"];

#[test]
fn checks() {
    let m = Map::new();
    let p = |s: &str| check(&Condition::parse(s, &m).unwrap(), &m);
    assert!(p("GetStage(MQ101) >= 10").is_empty());
    assert!(p("Reference(PlayerRef).GetDead() == 0").is_empty());
    assert_eq!(
        p("GetStage(IronSword) >= 10"),
        [Problem::WrongFormType {
            slot: Slot::Param(0),
            id: 0x0001_2EB7,
            sig: Sig::new(b"WEAP"),
            expected: QUST,
        }]
    );
    assert_eq!(
        p("GetStage(0x0000BEEF) >= 10"),
        [Problem::MissingForm {
            slot: Slot::Param(0),
            id: 0xBEEF
        }]
    );
    assert_eq!(p("Reference(None).GetDead() == 0"), [Problem::NoReference]);
    assert_eq!(
        p("GetDead() == MQ101")[0],
        Problem::WrongFormType {
            slot: Slot::Value,
            id: 0x0002_610C,
            sig: Sig::new(b"QUST"),
            expected: GLOB,
        }
    );
    let mut c = Condition::parse("GetVMQuestVariable(MQ101, \"x\") == 1", &m).unwrap();
    c.strings = [Some(b"y\0".to_vec()), None];
    assert_eq!(
        check(&c, &m),
        [Problem::StrayString(0), Problem::MissingString(1)]
    );
    // Without names, forms are not checked.
    assert!(
        check(
            &Condition::parse("GetStage(0x0000BEEF) >= 10", &NoNames).unwrap(),
            &NoNames
        )
        .is_empty()
    );
}

#[test]
fn lists_in_fields() {
    let m = Map::new();
    let a = Condition::parse("GetVMQuestVariable(MQ101, \"x\") == 1 OR", &m).unwrap();
    let b = Condition::parse("GetDead() == 0", &m).unwrap();
    let mut fields = vec![Field::new(Sig::new(b"EDID"), b"X\0".to_vec())];
    fields.extend(encode_list(&[a.clone(), b.clone()]));
    fields.push(Field::new(Sig::new(b"NEXT"), Vec::new()));
    fields.extend(b.encode());
    let ls = lists(&fields).unwrap();
    assert_eq!(ls.len(), 2);
    assert_eq!(ls[0].fields, 1..4);
    assert_eq!(ls[0].conditions, [a, b.clone()]);
    assert_eq!(ls[1].fields, 5..6);
    assert_eq!(ls[1].conditions, [b]);

    let orphan = [Field::new(CIS1, b"x\0".to_vec())];
    assert_eq!(lists(&orphan), Err(Error::Orphan(CIS1)));
}

/// Names and parameters from the CK table: the old xEdit name is accepted too, the CK name is shown.
#[test]
fn ck_function_table() {
    let n = Map::new();
    roundtrip("CanPayCrimeGold(CrimeFactionWhiterun) == 1 AND", &n);
    roundtrip("HasPerk(0x000BCDEF) == 1 AND", &n);
    let c = Condition::parse("GetLockIsBroken() == 1 AND", &n).unwrap();
    assert_eq!(c.to_text(&n), "GetIsLockBroken() == 1 AND");
}
