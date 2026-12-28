//! An AI package: inputs (`PKCU`, `ANAM` + value pairs, `UNAM` numbers) and the link to its template.
//!
//! A package and its template share input numbers; `PKCU` stores the template version they are laid out by. When the
//! template changes, inputs are carried over by number ([`Package::sync`]).

use openck_esp::{Field, FormId};

use crate::{Error, Result, field, u32_at};

/// Location (`PLDT`): kind, value, radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub kind: i32,
    pub value: u32,
    pub radius: i32,
}

/// Target (`PTDA`): kind, value, count or distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: i32,
    pub value: u32,
    pub count: i32,
}

/// An input value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
    /// `ObjectList`: search radius.
    ObjectList(f32),
    Location(Location),
    /// `SingleRef` and `TargetSelector`.
    Target(Target),
    /// Bytes as is (Topic and rare kinds).
    Raw,
}

/// An input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// Number (UNAM); `None` means no number.
    pub id: Option<u8>,
    /// Kind, as in ANAM: `Bool`, `Int`, `Float`, `Location`, `SingleRef`…
    pub kind: String,
    /// Subrecords after ANAM.
    pub data: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub head: Vec<Field>,
    pub template: FormId,
    pub version: u32,
    pub inputs: Vec<Input>,
    /// From XNAM to the end: the procedure tree (in a template), events.
    pub tail: Vec<Field>,
    /// The whole `PKCU`: the input count in the file is not always right.
    declared: u32,
    changed: bool,
}

impl Input {
    pub fn value(&self) -> Value {
        let d = self.data.first().map_or(&[][..], |f| &f.data[..]);
        let i = |at| u32_at(d, at).map(|x| x as i32);
        match (&self.kind[..], d.len()) {
            ("Bool", 1) => Value::Bool(d[0] != 0),
            ("Int", 4) => Value::Int(i(0).unwrap()),
            ("Float", 4) => Value::Float(f32::from_bits(u32_at(d, 0).unwrap())),
            ("ObjectList", 4) => Value::ObjectList(f32::from_bits(u32_at(d, 0).unwrap())),
            ("Location", 12) => Value::Location(Location {
                kind: i(0).unwrap(),
                value: u32_at(d, 4).unwrap(),
                radius: i(8).unwrap(),
            }),
            ("SingleRef" | "TargetSelector", 12) => Value::Target(Target {
                kind: i(0).unwrap(),
                value: u32_at(d, 4).unwrap(),
                count: i(8).unwrap(),
            }),
            _ => Value::Raw,
        }
    }

    fn set(&mut self, v: &Value) -> Result<()> {
        let three = |a: i32, b: u32, c: i32| [a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes()].concat();
        let (kinds, f): (&[&str], Field) = match v {
            Value::Bool(b) => (&["Bool"], field(b"CNAM", [u8::from(*b)])),
            Value::Int(x) => (&["Int"], field(b"CNAM", x.to_le_bytes())),
            Value::Float(x) => (&["Float"], field(b"CNAM", x.to_le_bytes())),
            Value::ObjectList(x) => (&["ObjectList"], field(b"CNAM", x.to_le_bytes())),
            Value::Location(l) => (&["Location"], field(b"PLDT", three(l.kind, l.value, l.radius))),
            Value::Target(t) => (&["SingleRef", "TargetSelector"], field(b"PTDA", three(t.kind, t.value, t.count))),
            Value::Raw => return Err(Error::Kind(self.kind.clone())),
        };
        if !kinds.contains(&&self.kind[..]) {
            return Err(Error::Kind(self.kind.clone()));
        }
        match self.data.first_mut().filter(|x| x.sig == f.sig) {
            Some(x) => *x = f,
            None => self.data.insert(0, f),
        }
        Ok(())
    }
}

impl Package {
    pub fn read(fields: &[Field]) -> Result<Package> {
        let pkcu = field(b"PKCU", []).sig;
        let at = fields.iter().position(|f| f.sig == pkcu).ok_or(Error::Order(pkcu))?;
        let d = &fields[at].data;
        if d.len() != 12 {
            return Err(Error::Size(pkcu, d.len()));
        }
        let mut inputs: Vec<Input> = Vec::new();
        let mut i = at + 1;
        let mut numbers = 0;
        while let Some(f) = fields.get(i).filter(|f| f.sig.0 != *b"XNAM") {
            match &f.sig.0 {
                b"UNAM" if f.data.len() == 1 => {
                    let n = inputs.get_mut(numbers).ok_or(Error::Order(f.sig))?;
                    n.id = Some(f.data[0]);
                    numbers += 1;
                }
                b"ANAM" if numbers == 0 => inputs.push(Input {
                    id: None,
                    kind: String::from_utf8_lossy(&f.data).trim_end_matches('\0').to_string(),
                    data: Vec::new(),
                }),
                _ if numbers == 0 => inputs.last_mut().ok_or(Error::Order(f.sig))?.data.push(f.clone()),
                _ => return Err(Error::Order(f.sig)),
            }
            i += 1;
        }
        Ok(Package {
            head: fields[..at].to_vec(),
            template: FormId(u32_at(d, 4).unwrap()),
            version: u32_at(d, 8).unwrap(),
            inputs,
            tail: fields[i..].to_vec(),
            declared: u32_at(d, 0).unwrap(),
            changed: false,
        })
    }

    pub fn encode(&self) -> Vec<Field> {
        let mut out = self.head.clone();
        let n = if self.changed { self.inputs.len() as u32 } else { self.declared };
        out.push(field(b"PKCU", [n.to_le_bytes(), self.template.0.to_le_bytes(), self.version.to_le_bytes()].concat()));
        for x in &self.inputs {
            out.push(field(b"ANAM", [x.kind.as_bytes(), &[0]].concat()));
            out.extend(x.data.iter().cloned());
        }
        out.extend(self.inputs.iter().filter_map(|x| x.id).map(|n| field(b"UNAM", [n])));
        out.extend(self.tail.iter().cloned());
        out
    }

    /// The package is a template itself: it defines the inputs.
    pub fn is_template(&self) -> bool {
        self.template.0 == 0
    }

    /// Whether the input count in `PKCU` matches the inputs themselves.
    pub fn count_ok(&self) -> bool {
        self.declared as usize == self.inputs.len()
    }

    pub(crate) fn push_input(&mut self, i: Input) {
        self.inputs.push(i);
        self.changed = true;
    }

    pub(crate) fn drop_input(&mut self, id: u8) {
        self.inputs.retain(|i| i.id != Some(id));
        self.changed = true;
    }

    pub fn input(&self, id: u8) -> Option<&Input> {
        self.inputs.iter().find(|i| i.id == Some(id))
    }

    /// Set a value; the input kind cannot be changed, the template defines it.
    pub fn set_value(&mut self, id: u8, v: &Value) -> Result<()> {
        self.inputs.iter_mut().find(|i| i.id == Some(id)).ok_or(Error::NoInput(id))?.set(v)
    }

    /// Template input names (after the procedure tree: `UNAM` number, `BNAM` name, `PNAM` whether it is public).
    pub fn names(&self) -> Vec<(u8, String)> {
        let mut out: Vec<(u8, String)> = Vec::new();
        let mut last = None;
        for f in &self.tail {
            match &f.sig.0 {
                b"UNAM" if f.data.len() == 1 => last = Some(f.data[0]),
                b"BNAM" => {
                    if let Some(n) = last.take() {
                        out.push((n, String::from_utf8_lossy(&f.data).trim_end_matches('\0').to_string()));
                    }
                }
                b"PNAM" | b"CNAM" => {}
                _ => last = None,
            }
        }
        out
    }

    /// Whether packages made from this template have to be synced after its change from `was` (from the CK code): the
    /// Interrupt Override, the set of inputs, their kinds or publicity, or a value that is not public is another. Names,
    /// the order, the procedure tree and public values do not count.
    pub fn outdates(&self, was: &Package) -> bool {
        let interrupt = |p: &Package| p.head.iter().find(|f| f.sig.0 == *b"PKDT").and_then(|f| f.data.get(5).copied()).unwrap_or(0);
        let same = |x: &Input| {
            let open = x.id.is_some_and(|id| self.is_public(id));
            was.inputs.iter().find(|w| w.id == x.id).is_some_and(|w| {
                w.kind == x.kind && open == x.id.is_some_and(|id| was.is_public(id)) && (open || w.data == x.data)
            })
        };
        interrupt(self) != interrupt(was) || self.inputs.len() != was.inputs.len() || !self.inputs.iter().all(same)
    }

    /// Whether a sync with the template is needed: the CK does it on load only if the package version is below the
    /// template's.
    pub fn needs_sync(&self, template: &Package) -> bool {
        self.version < template.version
    }

    /// Whether a template input is public: `PNAM` (u32) after the `BNAM` name. No entry means not public (so the CK
    /// assumes).
    pub fn is_public(&self, id: u8) -> bool {
        let mut last = None;
        for f in &self.tail {
            match &f.sig.0 {
                b"UNAM" if f.data.len() == 1 => last = Some(f.data[0]),
                b"BNAM" => {}
                b"PNAM" if last == Some(id) => return u32_at(&f.data, 0) == Some(1),
                _ => last = None,
            }
        }
        false
    }

    /// Lay out the inputs by the template as the CK does (from the CK code, 2026-12-04; the CK does this on load if the
    /// package version is below the template's):
    /// - numbers and kinds come from the template: inputs not in the template are gone; inputs of another kind and new
    ///   ones
    ///   are taken from the template and go to the end;
    /// - the package's value is kept only for public template inputs ([`Package::is_public`]), the others get the
    ///   template's value;
    /// - Interrupt Override (byte 5 of `PKDT`) comes from the template.
    ///
    /// The order of existing inputs does not change: CK packages often have their own. Returns the numbers of inputs
    /// whose
    /// values were lost.
    pub fn sync(&mut self, template: &Package) -> Vec<u8> {
        let old = std::mem::take(&mut self.inputs);
        let twin = |o: &Input| template.inputs.iter().find(|t| o.id == t.id && o.kind == t.kind);
        let mut gone = Vec::new();
        for o in &old {
            match twin(o) {
                Some(t) if o.id.is_some_and(|id| template.is_public(id)) || t.data == o.data => self.inputs.push(o.clone()),
                Some(t) => {
                    gone.extend(o.id);
                    self.inputs.push(t.clone());
                }
                None => gone.extend(o.id),
            }
        }
        for t in &template.inputs {
            if !self.inputs.iter().any(|i| i.id == t.id) {
                self.inputs.push(t.clone());
            }
        }
        let pkdt = |p: &Package| p.head.iter().position(|f| f.sig.0 == *b"PKDT" && f.data.len() > 5);
        if let (Some(i), Some(j)) = (pkdt(self), pkdt(template)) {
            let b = template.head[j].data[5];
            if self.head[i].data[5] != b {
                let mut d = self.head[i].data.to_vec();
                d[5] = b;
                self.head[i].data = d.into();
            }
        }
        self.version = template.version;
        self.changed = self.declared as usize != self.inputs.len();
        gone
    }

    /// A new package from a template: the inputs are the template's, the template form number is `id` in the new
    /// package's
    /// plugin numbering. References in values use the template plugin's numbering: if the plugins differ, they must be
    /// translated.
    /// XNAM also comes from the template (CK sample 2026-12-05: template change, 09 → 07; the rest matched byte for
    /// byte).
    pub fn from_template(head: Vec<Field>, id: FormId, template: &Package, mut tail: Vec<Field>) -> Package {
        let xnam = |f: &&Field| f.sig.0 == *b"XNAM";
        if let (Some(x), Some(t)) = (tail.iter_mut().find(|f| f.sig.0 == *b"XNAM"), template.tail.iter().find(xnam)) {
            *x = t.clone();
        }
        Package {
            head,
            template: id,
            version: template.version,
            inputs: template.inputs.clone(),
            tail,
            declared: template.inputs.len() as u32,
            changed: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(inputs: &[(u8, &str, Field)], v: u32) -> Package {
        Package {
            head: vec![field(b"EDID", *b"P\0")],
            template: FormId(0x18CC1),
            version: v,
            inputs: inputs
                .iter()
                .map(|(i, k, f)| Input { id: Some(*i), kind: k.to_string(), data: vec![f.clone()] })
                .collect(),
            tail: vec![field(b"XNAM", [7])],
            declared: inputs.len() as u32,
            changed: false,
        }
    }

    /// What makes the packages of a template out of date, and what does not.
    #[test]
    fn a_template_outdates_its_packages() {
        let b = |x: u8| field(b"CNAM", [x]);
        let mut was = pack(&[(0, "Bool", b(0)), (3, "Bool", b(0))], 4);
        was.head.push(field(b"PKDT", [0; 12]));
        // Input 0 is public, input 3 is not.
        for (id, name, open) in [(0u8, "A", 1u32), (3, "B", 0)] {
            let name = [name.as_bytes(), &[0]].concat();
            was.tail.extend([field(b"UNAM", [id]), field(b"BNAM", name), field(b"PNAM", open.to_le_bytes())]);
        }
        let changed = |f: &dyn Fn(&mut Package)| {
            let mut p = was.clone();
            f(&mut p);
            p.outdates(&was)
        };
        assert!(!changed(&|_| {}));
        assert!(!changed(&|p| p.inputs[0].data[0] = b(1)));
        assert!(!changed(&|p| p.inputs.swap(0, 1)));
        assert!(!changed(&|p| p.tail[2] = field(b"BNAM", *b"C\0")));
        assert!(changed(&|p| p.inputs[1].data[0] = b(1)));
        assert!(changed(&|p| p.inputs[0].kind = "Int".into()));
        assert!(changed(&|p| p.tail[3] = field(b"PNAM", [0; 4])));
        assert!(changed(&|p| p.drop_input(0)));
        assert!(changed(&|p| p.push_input(Input { id: Some(5), kind: "Bool".into(), data: vec![b(0)] })));
        assert!(changed(&|p| p.head[1] = field(b"PKDT", [0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0])));
    }

    #[test]
    fn values_and_sync() {
        let b = |x: u8| field(b"CNAM", [x]);
        let f = |x: f32| field(b"CNAM", x.to_le_bytes());
        let mut p = pack(&[(0, "Bool", b(1)), (3, "Float", f(2.0)), (9, "Bool", b(1))], 1);
        assert_eq!(Package::read(&p.encode()).unwrap(), p);
        p.set_value(3, &Value::Float(5.0)).unwrap();
        assert_eq!(p.input(3).unwrap().value(), Value::Float(5.0));
        assert_eq!(p.set_value(3, &Value::Bool(true)), Err(Error::Kind("Float".into())));
        assert_eq!(p.set_value(4, &Value::Bool(true)), Err(Error::NoInput(4)));
        // Template: a different order, number 9 changed kind, number 5 is new; 0 is public, 3 is not; its own Interrupt
        // Override.
        let mut t = pack(&[(3, "Float", f(0.0)), (0, "Bool", b(0)), (9, "Int", f(0.0)), (5, "Bool", b(0))], 2);
        t.tail.extend([
            field(b"UNAM", [0]),
            field(b"BNAM", *b"A\0"),
            field(b"PNAM", 1u32.to_le_bytes()),
            field(b"UNAM", [3]),
            field(b"BNAM", *b"B\0"),
            field(b"PNAM", 0u32.to_le_bytes()),
        ]);
        p.head.push(field(b"PKDT", [0, 0, 0, 0, 0x12, 0, 2, 0, 0xFF, 0xFF, 0, 0]));
        t.head.push(field(b"PKDT", [0, 0, 0, 0, 0x12, 3, 2, 0, 0xFF, 0xFF, 0, 0]));
        assert!(t.is_public(0) && !t.is_public(3) && !t.is_public(5));
        assert_eq!(p.sync(&t), [3, 9]);
        let got: Vec<_> = p.inputs.iter().map(|i| (i.id.unwrap(), i.value())).collect();
        assert_eq!(got[..2], [(0, Value::Bool(true)), (3, Value::Float(0.0))]);
        assert_eq!(got[3], (5, Value::Bool(false)));
        assert_eq!(p.head[1].data[5], 3);
        let back = Package::read(&p.encode()).unwrap();
        assert!(back.count_ok() && back.version == 2);
    }
}
