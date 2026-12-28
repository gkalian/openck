//! Random valid scripts: all kinds of expressions and statements.
pub struct Gen {
    r: u64,
    vars: Vec<Vec<(String, u8)>>,
    n: usize,
}

const TYPES: [&str; 7] = ["Int", "Float", "Bool", "String", "Form", "Actor", "Int[]"];

impl Gen {
    fn below(&mut self, n: usize) -> usize {
        self.r ^= self.r << 13;
        self.r ^= self.r >> 7;
        self.r ^= self.r << 17;
        ((self.r >> 5) % n.max(1) as u64) as usize
    }

    fn var(&mut self, t: u8) -> Option<String> {
        let v: Vec<String> = self.vars.iter().flatten().filter(|v| v.1 == t).map(|v| v.0.clone()).collect();
        (!v.is_empty()).then(|| v[self.below(v.len())].clone())
    }

    /// An expression of a type: 0 int, 1 float, 2 bool, 3 string, 4 Form, 5 Actor, 6 int[].
    fn expr(&mut self, t: u8, d: usize) -> String {
        let pick = self.below(if d == 0 { 3 } else { 12 });
        if pick < 2
            && let Some(v) = self.var(t)
        {
            return v;
        }
        let d = d.saturating_sub(1);
        match (t, pick) {
            (0, 0..=3) => format!("{}", self.below(300)),
            (0, 4) => format!("({} + {})", self.expr(0, d), self.expr(0, d)),
            (0, 5) => format!("{} * {}", self.expr(0, 0), self.expr(0, d)),
            (0, 6) => format!("F{}({}, {})", self.below(3), self.expr(0, d), self.expr(1, d)),
            (0, 7) => format!("({} as Int)", self.expr(1, d)),
            (0, 8) => format!("{}[{}]", self.expr(6, 0), self.expr(0, d)),
            (0, 9) => format!("{}.Length", self.expr(6, 0)),
            (0, 10) => format!("({}).GetFormID()", self.expr(4, d)),
            (0, _) => format!("({} % 7 - {})", self.expr(0, d), self.expr(0, d)),
            (1, 0..=3) => format!("{}.5", self.below(90)),
            (1, 4) => format!("({} + {})", self.expr(1, d), self.expr(0, d)),
            (1, 5) => format!("({} / {})", self.expr(0, d), self.expr(1, d)),
            (1, 6) => "Utility.RandomFloat(1.0, 2)".into(),
            (1, 7) => format!("-({})", self.expr(1, d)),
            (1, 8) => "Level.Value".into(),
            (1, 9) => format!("({} as Actor).GetAV(\"Health\")", self.expr(4, 0)),
            (1, _) => format!("({} - {})", self.expr(1, d), self.expr(1, d)),
            (2, 0..=2) => ["true", "false"][self.below(2)].into(),
            (2, 3) => format!("({} && {})", self.expr(2, d), self.expr(2, d)),
            (2, 4) => format!("({} || {})", self.expr(2, d), self.expr(4, d)),
            (2, 5) => format!("({} < {})", self.expr(0, d), self.expr(1, d)),
            (2, 6) => format!("({} >= {})", self.expr(1, d), self.expr(1, d)),
            (2, 7) => format!("!({})", self.expr(2, d)),
            (2, 8) => format!("({} == {})", self.expr(4, d), self.expr(5, d)),
            (2, 9) => format!("({} != None)", self.expr(5, d)),
            (2, 10) => format!("({} != {})", self.expr(0, d), self.expr(0, d)),
            (2, _) => format!("({} == {})", self.expr(3, d), self.expr(3, d)),
            (3, 0..=4) => format!("\"s{}\"", self.below(9)),
            (3, 5..=7) => {
                let k = self.below(6) as u8;
                format!("({} + {})", self.expr(3, d), self.expr(k, d))
            }
            (3, 8) => "GetState()".into(),
            (3, _) => format!("({} as String)", self.expr(1, d)),
            (4, 0..=3) => "Thing".into(),
            (4, 4..=6) => self.expr(5, d),
            (4, 7) => format!("forms[{}]", self.expr(0, d)),
            (4, 8) => format!("Pick({}, abc = {})", self.expr(4, d), self.expr(2, d)),
            (4, _) => "Other.Thing".into(),
            (5, 0..=4) => "Game.GetPlayer()".into(),
            (5, 5) => format!("({} as Actor)", self.expr(4, d)),
            (5, 6) => "GetPlayer()".into(),
            (5, _) => "Who".into(),
            _ => "nums".into(),
        }
    }

    fn stmt(&mut self, d: usize, o: &mut String, tab: usize) {
        let t = "  ".repeat(tab);
        match self.below(if d == 0 { 9 } else { 13 }) {
            0 | 1 => {
                let k = self.below(6) as u8;
                let e = self.expr(k, 3);
                // A name sometimes repeats a name from a neighbouring block.
                let name = format!("v{}", if self.below(3) == 0 { self.below(6) } else { self.n });
                self.n += 1;
                if self.vars.iter().flatten().any(|v| v.0 == name) {
                    return;
                }
                *o += &format!("{t}{} {name} = {e}\n", TYPES[k as usize]);
                self.vars.last_mut().unwrap().push((name, k));
            }
            2 => {
                let k = self.below(6) as u8;
                if let Some(v) = self.var(k) {
                    *o += &format!("{t}{v} = {}\n", self.expr(k, 3));
                }
            }
            3 => {
                let k = self.below(2) as u8;
                if let Some(v) = self.var(k) {
                    *o += &format!("{t}{v} {} {}\n", ["+=", "-=", "*="][self.below(3)], self.expr(0, 2));
                }
            }
            4 => *o += &format!("{t}nums[{}] = {}\n", self.expr(0, 2), self.expr(0, 3)),
            5 => *o += &format!("{t}forms[{}] = {}\n", self.expr(0, 1), self.expr(4, 2)),
            6 => {
                let p = ["Count", "Other.Count", "self.Count", "Full", "Other.Full", "Level.Value"][self.below(6)];
                *o += &format!("{t}{p} {} {}\n", ["=", "+=", "-="][self.below(3)], self.expr(0, 2));
            }
            7 => *o += &format!("{t}F{}({}, {})\n", self.below(3), self.expr(0, 3), self.expr(0, 2)),
            8 => *o += &format!("{t}({}).AddItem({}, {})\n", self.expr(5, 2), self.expr(4, 2), self.expr(0, 2)),
            9 | 10 => {
                *o += &format!("{t}if {}\n", self.expr(2, 3));
                self.block(d - 1, o, tab + 1);
                for _ in 0..self.below(3) {
                    *o += &format!("{t}elseif {}\n", self.expr(2, 2));
                    self.block(d - 1, o, tab + 1);
                }
                if self.below(2) == 0 {
                    *o += &format!("{t}else\n");
                    self.block(d - 1, o, tab + 1);
                }
                *o += &format!("{t}endif\n");
            }
            11 => {
                *o += &format!("{t}while {}\n", self.expr(2, 3));
                self.block(d - 1, o, tab + 1);
                *o += &format!("{t}endwhile\n");
            }
            _ => *o += &format!("{t}if {}\n{t}  return {}\n{t}endif\n", self.expr(2, 2), self.expr(0, 3)),
        }
    }

    fn block(&mut self, d: usize, o: &mut String, tab: usize) {
        self.vars.push(Vec::new());
        for _ in 0..1 + self.below(4) {
            self.stmt(d, o, tab);
        }
        self.vars.pop();
    }
}

/// A script with this name.
pub fn script(name: &str, seed: u64) -> String {
    let mut g = Gen { r: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, vars: vec![], n: 0 };
    let mut s = format!(
        "Scriptname {name} extends Quest\n{{doc of\ntwo lines}}\nImport Game\nInt[] nums\nForm[] forms\nFloat f = 1.5 Conditional\nForm Property Thing Auto\n{{doc}}\nActor Property Who Auto Hidden\nGlobalVariable Property Level Auto\nInt Property Count = 3 Auto Conditional\nInt Property RO = -7 AutoReadOnly\n{name} Property Other Auto\nFloat Property Full\n  Float Function Get()\n    return f\n  EndFunction\n  Function Set(Float v)\n    f = v * 2\n  EndFunction\nEndProperty\nForm Function Pick(Form a, Int b = -4, Bool abc = true, String s = \"q\\\"\")\n  return a\nEndFunction\n"
    );
    for k in 0..3 {
        s += &format!("Int Function F{k}(Int a, Float b)\n");
        g.vars = vec![vec![("a".into(), 0), ("b".into(), 1)]];
        g.vars.push(vec![]);
        for _ in 0..6 + g.below(8) {
            g.stmt(3, &mut s, 1);
        }
        s += &format!("  return {}\nEndFunction\n", g.expr(0, 3));
    }
    s += "Auto State Busy\nEvent OnBeginState()\n  nums = new Int[5]\n  forms = new Form[128]\n  GoToState(\"Free\")\nEndEvent\nInt Function F1(Int a, Float b)\n";
    g.vars = vec![vec![("a".into(), 0), ("b".into(), 1)], vec![]];
    for _ in 0..5 {
        g.stmt(2, &mut s, 1);
    }
    s + "  return nums.Find(a) + nums.RFind(2, 1) + parent.GetStage() + forms.Find(Who)\nEndFunction\nEndState\nFunction Glob(Form x, Int n = 2) global\n  Glob(x)\n  Debug.Trace(x + \" \" + n)\nEndFunction\n"
}
