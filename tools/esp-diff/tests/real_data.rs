//! esp-diff on real plugins (OPENCK_SKYRIM_DIR): a file against itself gives no differences; against a copy with
//! known edits, exactly those edits.

use esp_diff::{Line, Options, Val, diff};
use openck_esp::{Body, Plugin, Sig};

#[test]
fn self_diff_is_empty() {
    for name in ["Dwarfsphere.esp", "ccQDRSSE001-SurvivalMode.esl"] {
        let Some(p) = openck_testdata::data_file(name) else {
            return;
        };
        let a = Plugin::open(&p).unwrap();
        let r = diff(&a, &a.clone(), &Options::default());
        assert!(r.identical && r.is_same(), "{name}");
        let n: usize = r.stats.values().map(|s| s.same).sum();
        assert_eq!(n, a.records().len(), "{name}");
    }
}

#[test]
fn finds_exactly_the_edits() {
    let Some(p) = openck_testdata::data_file("Dwarfsphere.esp") else {
        return;
    };
    let a = Plugin::open(&p).unwrap();
    let mut b = a.clone();
    let (mut n, mut lowered, mut renamed, mut repacked) = (0usize, 0usize, None, 0usize);
    let mut renamed_lowered = false;
    b.for_each_record_mut(|r| {
        n += 1;
        // Recompression without content changes (the CK has the same bytes) is not a difference.
        if r.is_compressed() && matches!(r.body(), Body::Raw(_)) {
            let f = r.fields().unwrap();
            r.set_fields(f);
            repacked += 1;
        }
        if n % 10 == 0 {
            r.header.form_version -= 1;
            lowered += 1;
        }
        if n % 10 == 5 && renamed.is_none() {
            let mut f = r.fields().unwrap();
            if let Some(e) = f.iter_mut().find(|f| f.sig == Sig(*b"EDID")) {
                let mut d = e.data.to_vec();
                d.insert(0, b'X');
                e.data = d.into();
                r.set_fields(f);
                renamed = Some(r.form_id());
                renamed_lowered = n % 10 == 0;
            }
        }
    });
    let r = diff(&a, &b, &Options::default());
    let fv: usize = r
        .patterns
        .iter()
        .filter(|(k, _)| k.contains("form version 44 → 43"))
        .map(|(_, n)| n)
        .sum();
    assert_eq!(fv, lowered);
    let edits: Vec<_> = r
        .records
        .iter()
        .flat_map(|d| d.lines.iter())
        .filter(|l| !matches!(l, Line::Header(_)))
        .collect();
    assert!(
        matches!(&edits[..], [Line::Changed { key, a: Val::Text(x), b: Val::Text(y), .. }]
            if key == "Editor ID" && y == &format!("\"X{}", &x[1..])),
        "{edits:?}"
    );
    assert!(renamed.is_some());
    eprintln!(
        "Dwarfsphere: записей {n}, пересжато {repacked}, form version понижен у {lowered}, отличий {}",
        r.records.len()
    );
    // Our zlib-9 gives the same bytes as in the file, so recompressed records do not differ.
    assert!(
        !r.patterns.keys().any(|k| k.contains("сжатие")),
        "{:?}",
        r.patterns
    );
    assert_eq!(r.records.len(), lowered + 1 - usize::from(renamed_lowered));
}
