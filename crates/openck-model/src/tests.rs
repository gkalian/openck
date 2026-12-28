use super::*;
use openck_defs::{IntDef, IntFormat, IntType, NameDef, ValueDef};
use openck_esp::{FormId, RecordHeader};

fn rec(sig: &[u8; 4], fields: Vec<Field>) -> Record {
    Record::new(RecordHeader::new(Sig(*sig), FormId(0x800)), fields)
}

const CTX: Context = Context {
    localized: false,
    form_version: 44,
};

#[test]
fn glob_roundtrip_and_edit() {
    let r = rec(
        b"GLOB",
        vec![
            Field::new(Sig(*b"EDID"), &b"Test\0"[..]),
            Field::new(Sig(*b"FNAM"), &b"f"[..]),
            Field::new(Sig(*b"FLTV"), 1.5f32.to_le_bytes().to_vec()),
        ],
    );
    let mut v = decode(&r, false).unwrap().unwrap();
    assert!(v.items.iter().all(|i| matches!(i, Item::Sub { .. })));
    assert_eq!(
        v.get("Editor ID").unwrap(),
        Some(&Value::Str(b"Test".to_vec()))
    );
    assert_eq!(v.get("Type").unwrap(), Some(&Value::Int(b'f' as i64)));
    assert_eq!(v.fields().unwrap(), r.fields().unwrap());

    let mut r2 = r.clone();
    assert!(
        !v.write_to(&mut r2).unwrap(),
        "без правок запись не трогаем"
    );
    v.set("Value", Value::Float(2.0)).unwrap();
    assert!(v.write_to(&mut r2).unwrap());
    assert_eq!(r2.fields().unwrap()[2].data.as_ref(), 2.0f32.to_le_bytes());

    assert!(v.set("Type", Value::Int(300)).is_err(), "u8 вне диапазона");
    assert!(v.set("Value", Value::Int(1)).is_err(), "не тот тип");
    assert!(v.set("Нет такого", Value::Int(1)).is_err());
}

#[test]
fn odd_bytes_stay_raw_and_unknown_stay_in_place() {
    let r = rec(
        b"GLOB",
        vec![
            Field::new(Sig(*b"EDID"), &b"NoTerminator"[..]),
            Field::new(Sig(*b"XXYY"), &b"?"[..]),
            Field::new(Sig(*b"FNAM"), &b"ff"[..]),
        ],
    );
    let mut v = decode(&r, false).unwrap().unwrap();
    assert!(matches!(
        v.items[0],
        Item::Raw {
            reason: RawReason::Mismatch,
            ..
        }
    ));
    assert!(matches!(v.items[1], Item::Unknown(_)));
    assert!(matches!(
        v.items[2],
        Item::Raw {
            reason: RawReason::Trailing,
            ..
        }
    ));
    assert_eq!(v.fields().unwrap(), r.fields().unwrap());

    // A new FLTV goes after FNAM (schema order).
    v.set("Value", Value::Float(0.0)).unwrap();
    let sigs: Vec<_> = v.fields().unwrap().iter().map(|f| f.sig).collect();
    assert_eq!(
        sigs,
        [Sig(*b"EDID"), Sig(*b"XXYY"), Sig(*b"FNAM"), Sig(*b"FLTV")]
    );
    assert!(v.remove("Value").unwrap());
}

#[test]
fn signed_struct_and_optional_tail() {
    let d = ValueDef::Int(IntDef {
        name: "x",
        ty: IntType::S16,
        format: IntFormat::Plain,
        ignored: false,
    });
    let mut b: &[u8] = &[0xFE, 0xFF];
    assert_eq!(decode_value(&d, &mut b, &CTX), Ok(Value::Int(-2)));

    let kywd = openck_defs::record(*b"KYWD").unwrap();
    let cnam = sub_def(kywd, &[1]).unwrap();
    assert_eq!(
        value::decode_exact(&cnam.value, &[1, 2, 3, 4], &callbacks::Rec::bare(CTX)),
        Ok(Value::Struct(vec![
            Value::Int(1),
            Value::Int(2),
            Value::Int(3),
            Value::Int(4)
        ]))
    );
    assert_eq!(
        value::decode_exact(&cnam.value, &[1, 2, 3], &callbacks::Rec::bare(CTX)),
        Err(RawReason::Short)
    );

    static FIELDS: [ValueDef; 2] = [
        ValueDef::Int(IntDef {
            name: "a",
            ty: IntType::U8,
            format: IntFormat::Plain,
            ignored: false,
        }),
        ValueDef::Empty(NameDef { name: "b" }),
    ];
    let s = ValueDef::Struct(openck_defs::StructDef {
        name: "s",
        fields: &FIELDS,
        optional_from: 1,
    });
    assert_eq!(
        value::decode_exact(&s, &[7], &callbacks::Rec::bare(CTX)),
        Ok(Value::Struct(vec![Value::Int(7)])),
        "хвост после optional_from отсутствует"
    );
}

#[test]
fn lstring_depends_on_localized() {
    // KYWD has no FULL; take any schema type with a top-level lstring: MISC.FULL.
    let misc = openck_defs::record(*b"MISC").unwrap();
    let full = misc
        .members
        .iter()
        .position(|m| matches!(m, MemberDef::Sub(s) if &s.sig == b"FULL"))
        .unwrap();
    let sd = sub_def(misc, &[full as u16]).unwrap();
    let loc = Context {
        localized: true,
        ..CTX
    };
    assert_eq!(
        value::decode_exact(&sd.value, &7u32.to_le_bytes(), &callbacks::Rec::bare(loc)),
        Ok(Value::LStringId(7))
    );
    assert_eq!(
        value::decode_exact(&sd.value, b"Sword\0", &callbacks::Rec::bare(CTX)),
        Ok(Value::Str(b"Sword".to_vec()))
    );
}

#[test]
fn keywords_array_paths() {
    // KSIZ + KWDA: a counter and a FormID array (wbKeywords).
    let r = rec(
        b"MISC",
        vec![
            Field::new(Sig(*b"EDID"), &b"Item\0"[..]),
            Field::new(Sig(*b"KSIZ"), 2u32.to_le_bytes().to_vec()),
            Field::new(
                Sig(*b"KWDA"),
                [1u32, 2]
                    .iter()
                    .flat_map(|x| x.to_le_bytes())
                    .collect::<Vec<u8>>(),
            ),
        ],
    );
    let v = decode(&r, false).unwrap().unwrap();
    assert!(
        v.items.iter().all(|i| matches!(i, Item::Sub { .. })),
        "{:?}",
        v.items
    );
    assert_eq!(v.fields().unwrap(), r.fields().unwrap());
}

fn member(v: &RecordValue, name: &str) -> u16 {
    v.def.members.iter().position(|m| m.name() == name).unwrap() as u16
}

fn sigs(v: &RecordValue) -> Vec<String> {
    v.fields().unwrap().iter().map(|f| f.sig.to_string()).collect()
}

fn reparsed(v: &RecordValue) -> RecordValue {
    let mut r = rec(b"CONT", Vec::new());
    r.header.sig = Sig(v.def.sig);
    r.set_fields(v.fields().unwrap());
    decode(&r, false).unwrap().unwrap()
}

#[test]
fn container_items_add_remove_and_counter() {
    let cnto = |id: u32, n: i32| Field::new(Sig(*b"CNTO"), [id.to_le_bytes(), n.to_le_bytes()].concat());
    let r = rec(
        b"CONT",
        vec![
            Field::new(Sig(*b"EDID"), &b"Chest\0"[..]),
            Field::new(Sig(*b"COCT"), 1u32.to_le_bytes().to_vec()),
            cnto(0x801, 3),
            Field::new(Sig(*b"DATA"), vec![0; 5]),
        ],
    );
    let mut v = decode(&r, false).unwrap().unwrap();
    let items = member(&v, "Items");
    let el = Addable::Element(vec![items]);
    assert!(v.addable(&[]).contains(&el));
    // Absent members are offered, present ones are not.
    let full = Addable::Member(vec![member(&v, "Name")]);
    assert!(v.addable(&[]).contains(&full));
    assert!(!v.addable(&[]).contains(&Addable::Member(vec![member(&v, "Editor ID")])));

    assert_eq!(v.add(&el).unwrap(), vec![items, 1]);
    assert_eq!(sigs(&v), ["EDID", "COCT", "CNTO", "CNTO", "DATA"]);
    assert_eq!(v.get("Count").unwrap(), Some(&Value::Int(2)));
    // Extra data of element 1 goes right after its CNTO.
    let coed = v.addable(&[items, 1]);
    assert_eq!(coed.len(), 1, "{coed:?}");
    v.add(&coed[0]).unwrap();
    assert_eq!(sigs(&v), ["EDID", "COCT", "CNTO", "CNTO", "COED", "DATA"]);
    v.add(&full).unwrap();
    assert_eq!(sigs(&v), ["EDID", "FULL", "COCT", "CNTO", "CNTO", "COED", "DATA"]);
    assert_eq!(reparsed(&v).items, v.items, "what is written parses back to the same tree");

    // Removing element 0 moves element 1 up.
    v.remove_member(&[items, 0]).unwrap();
    assert_eq!(sigs(&v), ["EDID", "FULL", "COCT", "CNTO", "COED", "DATA"]);
    assert_eq!(v.get("Count").unwrap(), Some(&Value::Int(1)));
    assert_eq!(v.element_count(&[items]), 1);
    assert_eq!(reparsed(&v).items, v.items);
    // The last element takes the counter with it.
    let cnto_at = v.items.iter().position(|i| i.path() == Some(&vec![items, 0, 0])).unwrap();
    v.remove_item(cnto_at).unwrap();
    assert_eq!(sigs(&v), ["EDID", "FULL", "DATA"], "the element's key subrecord takes the element with it");
    assert_eq!(v.get("Count").unwrap(), None);
}

#[test]
fn leveled_list_counter_is_u8() {
    let r = rec(b"LVLI", vec![Field::new(Sig(*b"EDID"), &b"L\0"[..]), Field::new(Sig(*b"LVLD"), vec![0])]);
    let mut v = decode(&r, false).unwrap().unwrap();
    let el = v.addable(&[]).into_iter().find(|a| matches!(a, Addable::Element(_))).expect("entries");
    for _ in 0..255 {
        v.add(&el).unwrap();
    }
    assert_eq!(v.get("Count").unwrap(), Some(&Value::Int(255)));
    let before = v.items.clone();
    assert!(v.add(&el).is_err(), "LLCT holds at most 255");
    assert_eq!(v.items, before, "a refused add leaves no trace");
    assert_eq!(reparsed(&v).items, v.items);
}

#[test]
fn keyword_array_counter() {
    let r = rec(
        b"MISC",
        vec![
            Field::new(Sig(*b"EDID"), &b"Coin\0"[..]),
            Field::new(Sig(*b"KSIZ"), 1u32.to_le_bytes().to_vec()),
            Field::new(Sig(*b"KWDA"), 0x800u32.to_le_bytes().to_vec()),
            Field::new(Sig(*b"DATA"), vec![0; 8]),
        ],
    );
    let mut v = decode(&r, false).unwrap().unwrap();
    let k = v.items.iter().position(|i| matches!(i, Item::Sub { value: Value::Array(_), .. })).unwrap();
    let Item::Sub { path, value: Value::Array(a) } = &mut v.items[k] else { unreachable!() };
    let ValueDef::Array(d) = &sub_def(v.def, path).unwrap().value else { unreachable!() };
    assert!(value_array_resizable(d, true));
    assert!(!value_array_resizable(d, false), "a sibling counter is followed only for the subrecord's own value");
    a.push(Value::Int(0x801));
    v.sync_value_counter(k).unwrap();
    assert_eq!(sigs(&v), ["EDID", "KSIZ", "KWDA", "DATA"]);
    assert_eq!(v.fields().unwrap()[1].data.as_ref(), 2u32.to_le_bytes());
    let Item::Sub { value: Value::Array(a), .. } = &mut v.items[k] else { unreachable!() };
    a.clear();
    v.sync_value_counter(k).unwrap();
    assert_eq!(sigs(&v), ["EDID", "DATA"], "no empty list and no counter, as the CK writes");
}

#[test]
fn align_matches_moved_elements() {
    let cnto = |id: u32| Field::new(Sig(*b"CNTO"), [id.to_le_bytes(), 1i32.to_le_bytes()].concat());
    let r = rec(
        b"CONT",
        vec![
            Field::new(Sig(*b"EDID"), &b"C\0"[..]),
            Field::new(Sig(*b"COCT"), 3u32.to_le_bytes().to_vec()),
            cnto(1),
            cnto(2),
            cnto(3),
            Field::new(Sig(*b"DATA"), vec![0; 5]),
        ],
    );
    let old = decode(&r, false).unwrap().unwrap();
    let mut new = old.clone();
    new.remove_member(&[member(&new, "Items"), 1]).unwrap();
    // The counter changed, element 2 became element 1 but is the same subrecord.
    assert_eq!(align(old.def, &old.items, &new.items), [Some(0), None, Some(2), Some(4), Some(5)]);
    assert_eq!(align(old.def, &old.items, &old.items), (0..6).map(Some).collect::<Vec<_>>());
}
