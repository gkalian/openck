use super::*;

// Output of a real `-all` run (paths shortened).
const STDOUT: &str = "Starting 3 compile threads for 3 files...\r
Compiling \"OckGood\"...\r
Compiling \"OckSyntax\"...\r
Compiling \"OckTypes\"...\r
No output generated for OckSyntax.psc, compilation failed.\r
No output generated for OckTypes.psc, compilation failed.\r
Starting assembly of OckGood\r
0 error(s), 0 warning(s)\r
Assembly succeeded\r
\r
Compilation succeeded.\r
\r
Batch compile of 3 files finished. 1 succeeded, 2 failed.\r
Failed on OckSyntax.psc\r
Failed on OckTypes.psc\r
";

const STDERR: &str = r"C:\Mods (1)\src\OckSyntax.psc(4,18): no viable alternative at input '\\n'
C:\Mods (1)\src\OckTypes.psc(5,7): type mismatch while assigning to a actor (cast missing or types unrelated)
C:\Mods (1)\src\OckTypes.psc(4,5): type mismatch while assigning to a int (cast missing or types unrelated)
C:\Mods (1)\src\OckTypes.psc(6,12): unknown type nosuchtype
C:\Mods (1)\src\OckTypes.psc(7,13): NoSuchFunction is not a function or does not exist
C:\Mods (1)\src\OckTypes.psc(8,1): variable undefinedVar is undefined
C:\Mods (1)\src\OckParent.psc(0,0): unable to locate script NoSuchParentScript
<unknown>(0,0): Unable to find flags file: Nope.flg
something else
";

#[test]
fn parse_run() {
    let o = parse(&STDOUT.replace("\r\n", "\n"), STDERR);
    assert_eq!(o.compiled, ["OckGood", "OckSyntax", "OckTypes"]);
    assert_eq!(o.succeeded, ["OckGood"]);
    assert_eq!(o.failed, ["OckSyntax.psc", "OckTypes.psc"]);
    assert_eq!(o.totals, Some((3, 1, 2)));
    assert_eq!(o.diagnostics.len(), 8);
    assert_eq!(o.other, ["something else"]);

    let d = &o.diagnostics[0];
    assert_eq!(d.file.as_deref(), Some(r"C:\Mods (1)\src\OckSyntax.psc"));
    assert_eq!((d.line, d.column, d.kind), (4, 18, Kind::Syntax));
    assert_eq!(d.script(), Some("OckSyntax"));

    let t = o.for_script("ocktypes");
    let kinds: Vec<Kind> = t.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::TypeMismatch,
            Kind::TypeMismatch,
            Kind::UnknownType,
            Kind::UnknownMember,
            Kind::UndefinedVariable
        ]
    );
    assert_eq!(t[0].line, 4, "по порядку строк");

    let p = &o.diagnostics[6];
    assert!(p.whole_file());
    assert_eq!(p.kind, Kind::MissingScript);
    let f = &o.diagnostics[7];
    assert_eq!((f.file.as_deref(), f.kind), (None, Kind::Flags));
    assert_eq!(f.message, "Unable to find flags file: Nope.flg");
    assert_eq!(o.errors().count(), 8);
}

#[test]
fn args() {
    let c = Compiler {
        exe: "PapyrusCompiler.exe".into(),
        flags: FLAGS_FILE.into(),
        imports: vec![
            r"C:\Mod\Source".into(),
            r"C:\Game\Data\Source\Scripts".into(),
        ],
        output: r"C:\Game\Data\Scripts".into(),
        optimize: true,
        debug: false,
    };
    assert_eq!(
        c.args(&Target::Folder(r"C:\Mod\Source".into())),
        [
            r"C:\Mod\Source",
            "-all",
            "-f=TESV_Papyrus_Flags.flg",
            r"-i=C:\Mod\Source;C:\Game\Data\Source\Scripts",
            r"-o=C:\Game\Data\Scripts",
            "-op"
        ]
    );
    assert_eq!(c.args(&Target::Name("MyScript".into()))[0], "MyScript");
}

#[test]
fn decode_fallback() {
    assert_eq!(decode("кир\r\nok".as_bytes()), "кир\nok");
    assert_eq!(decode(b"caf\xe9"), "café");
}
