//! PEX disassembler: `dis file.pex…`
use openck_papyrus::pex::{Data, Function, OPCODES, Pex};

fn data(p: &Pex, d: &Data) -> String {
    match d {
        Data::None => "none".into(),
        Data::Ident(s) => p.text(*s),
        Data::Str(s) => format!("{:?}", p.text(*s)),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => format!("{f:?}f"),
        Data::Bool(b) => format!("b{b}"),
    }
}

fn function(p: &Pex, name: &str, f: &Function, lines: &[u16]) {
    let v = |l: &[(u16, u16)]| l.iter().map(|(n, t)| format!("{} {}", p.text(*t), p.text(*n))).collect::<Vec<_>>().join(", ");
    println!("  {} {name}({}) flags {} uf {} doc {:?}", p.text(f.ret), v(&f.params), f.flags, f.user_flags, p.text(f.doc));
    println!("    locals: {}", v(&f.locals));
    for (i, c) in f.code.iter().enumerate() {
        let a: Vec<String> = c.args.iter().map(|d| data(p, d)).collect();
        println!("    {i:3} [{}] {} {}", lines.get(i).copied().unwrap_or(0), OPCODES[c.op as usize].0, a.join(" | "));
    }
}

fn main() {
    for f in std::env::args().skip(1) {
        let p = Pex::decode(&std::fs::read(&f).unwrap()).unwrap();
        println!("== {f} {}.{} исходник {:?}", p.major, p.minor, String::from_utf8_lossy(&p.source));
        println!(" флаги {:?}", p.user_flags.iter().map(|u| (p.text(u.name), u.bit)).collect::<Vec<_>>());
        for o in &p.objects {
            println!(" {} extends {:?} doc {:?} uf {} auto {:?}", p.text(o.name), p.text(o.parent), p.text(o.doc), o.user_flags, p.text(o.auto_state));
            for v in &o.variables {
                println!("  var {} {} uf {} = {}", p.text(v.ty), p.text(v.name), v.user_flags, data(&p, &v.value));
            }
            let dbg = |st: u16, n: u16, k: u8| p.debug.iter().flat_map(|d| &d.functions).find(|f| f.state == st && f.function == n && f.kind == k).map_or(vec![], |f| f.lines.clone());
            for x in &o.properties {
                println!("  prop {} {} uf {} flags {} auto {:?} doc {:?}", p.text(x.ty), p.text(x.name), x.user_flags, x.flags, x.auto_var.map(|a| p.text(a)), p.text(x.doc));
                let empty = p.strings.iter().position(|s| s.is_empty()).unwrap_or(0) as u16;
                if let Some(f) = &x.read { function(&p, "get", f, &dbg(empty, x.name, 1)); }
                if let Some(f) = &x.write { function(&p, "set", f, &dbg(empty, x.name, 2)); }
            }
            for s in &o.states {
                println!(" state {:?}", p.text(s.name));
                for (n, f) in &s.functions {
                    function(&p, &p.text(*n), f, &dbg(s.name, *n, 0));
                }
            }
        }
    }
}
