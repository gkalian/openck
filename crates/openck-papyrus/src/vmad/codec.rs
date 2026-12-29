//! VMAD bytes ↔ structure. Field order follows the xEdit schema (`wbVMAD`, `wbScriptFragments*`).

use openck_esp::Sig;
use openck_lang::pick;

use crate::vmad::*;

struct R<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> R<'a> {
    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8]> {
        if self.d.len() - self.pos < n {
            return Err(Error::Eof { at: self.pos, what });
        }
        let s = &self.d[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn arr<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N]> {
        Ok(self.take(N, what)?.try_into().unwrap())
    }
    fn u8(&mut self, what: &'static str) -> Result<u8> {
        Ok(self.take(1, what)?[0])
    }
    fn u16(&mut self, what: &'static str) -> Result<u16> {
        self.arr(what).map(u16::from_le_bytes)
    }
    fn i16(&mut self, what: &'static str) -> Result<i16> {
        self.arr(what).map(i16::from_le_bytes)
    }
    fn u32(&mut self, what: &'static str) -> Result<u32> {
        self.arr(what).map(u32::from_le_bytes)
    }
    fn wstr(&mut self, what: &'static str) -> Result<WStr> {
        let n = self.u16(what)? as usize;
        Ok(self.take(n, what)?.to_vec())
    }
    fn at_end(&self) -> bool {
        self.pos == self.d.len()
    }
    /// An array with a u16 or u32 counter.
    fn list<T>(
        &mut self,
        wide: bool,
        what: &'static str,
        f: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let n = if wide {
            self.u32(what)? as usize
        } else {
            self.u16(what)? as usize
        };
        self.counted(n, f)
    }
    fn counted<T>(
        &mut self,
        n: usize,
        mut f: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        // A counter from the file does not dictate memory size: an element takes at least a byte.
        let mut v = Vec::with_capacity(n.min(self.d.len() - self.pos));
        for _ in 0..n {
            v.push(f(self)?);
        }
        Ok(v)
    }
}

fn object(r: &mut R, v1: bool) -> Result<Object> {
    let what = pick("object", "объект");
    Ok(if v1 {
        let form = r.u32(what)?;
        let alias = r.i16(what)?;
        let unused = r.u16(what)?;
        Object {
            form,
            alias,
            unused,
        }
    } else {
        let unused = r.u16(what)?;
        let alias = r.i16(what)?;
        let form = r.u32(what)?;
        Object {
            form,
            alias,
            unused,
        }
    })
}

fn value(r: &mut R, ty: u8, v1: bool) -> Result<Value> {
    let what = pick("the value of a property", "значение свойства");
    let f32_ = |r: &mut R| r.arr(what).map(f32::from_le_bytes);
    let i32_ = |r: &mut R| r.arr(what).map(i32::from_le_bytes);
    Ok(match ty {
        1 => Value::Object(object(r, v1)?),
        2 => Value::String(r.wstr(what)?),
        3 => Value::Int(i32_(r)?),
        4 => Value::Float(f32_(r)?),
        5 => Value::Bool(r.u8(what)?),
        11 => Value::Objects(r.list(true, what, |r| object(r, v1))?),
        12 => Value::Strings(r.list(true, what, |r| r.wstr(what))?),
        13 => Value::Ints(r.list(true, what, i32_)?),
        14 => Value::Floats(r.list(true, what, f32_)?),
        15 => Value::Bools(r.list(true, what, |r| r.u8(what))?),
        // wbScriptPropertyDecider: other types are the empty variant.
        t => Value::None(t),
    })
}

fn script(r: &mut R, v1: bool) -> Result<Script> {
    let name = r.wstr(pick("the name of a script", "имя скрипта"))?;
    let flags = r.u8(pick("the flags of a script", "флаги скрипта"))?;
    let properties = r.list(false, pick("properties", "свойства"), |r| {
        let name = r.wstr(pick("the name of a property", "имя свойства"))?;
        let ty = r.u8(pick("the type of a property", "тип свойства"))?;
        let flags = r.u8(pick("the flags of a property", "флаги свойства"))?;
        Ok(Property {
            name,
            flags,
            value: value(r, ty, v1)?,
        })
    })?;
    Ok(Script {
        name,
        flags,
        properties,
    })
}

fn fragment(r: &mut R) -> Result<Fragment> {
    Ok(Fragment {
        unknown: r.u8(pick("a fragment", "фрагмент"))?,
        script: r.wstr(pick("the script of a fragment", "скрипт фрагмента"))?,
        function: r.wstr(pick("the function of a fragment", "функция фрагмента"))?,
    })
}

/// Event fragments: one per set bit among the first `bits`.
fn events(r: &mut R, bits: u32) -> Result<EventFragments> {
    let version = r.u8(pick("the version of the fragments", "версия фрагментов"))? as i8;
    let flags = r.u8(pick("the flags of the fragments", "флаги фрагментов"))?;
    let file = r.wstr(pick("the file of the fragments", "файл фрагментов"))?;
    let n = (flags as u32 & ((1 << bits) - 1)).count_ones() as usize;
    Ok(EventFragments {
        version,
        flags,
        file,
        fragments: r.counted(n, fragment)?,
    })
}

/// How many event flag bits give fragments for the record (`wbScriptFragments*Counter`).
pub(crate) fn event_bits(f: &Fragments) -> u32 {
    match f {
        Fragments::Pack(_) => 3,
        _ => 2,
    }
}

fn fragments(r: &mut R, record: Sig, v1: bool) -> Result<Option<Fragments>> {
    Ok(Some(match &record.0 {
        b"INFO" => Fragments::Info(events(r, 2)?),
        b"PACK" => Fragments::Pack(events(r, 3)?),
        b"SCEN" => Fragments::Scene(SceneFragments {
            events: events(r, 2)?,
            phases: r.list(false, pick("phase fragments", "фрагменты фаз"), |r| {
                Ok(PhaseFragment {
                    flags: r.u8(pick("a phase fragment", "фрагмент фазы"))?,
                    phase: r.u32(pick("a phase fragment", "фрагмент фазы"))?,
                    unknown: r.u8(pick("a phase fragment", "фрагмент фазы"))?,
                    script: r.wstr(pick("the script of a fragment", "скрипт фрагмента"))?,
                    function: r.wstr(pick("the function of a fragment", "функция фрагмента"))?,
                })
            })?,
        }),
        b"PERK" => Fragments::Perk(PerkFragments {
            version: r.u8(pick("the version of the fragments", "версия фрагментов"))? as i8,
            file: r.wstr(pick("the file of the fragments", "файл фрагментов"))?,
            fragments: r.list(false, pick("fragments", "фрагменты"), |r| {
                Ok(PerkFragment {
                    index: r.u32(pick("a perk fragment", "фрагмент перка"))?,
                    unknown: r.u8(pick("a perk fragment", "фрагмент перка"))?,
                    script: r.wstr(pick("the script of a fragment", "скрипт фрагмента"))?,
                    function: r.wstr(pick("the function of a fragment", "функция фрагмента"))?,
                })
            })?,
        }),
        b"QUST" => {
            let version = r.u8(pick("the version of the fragments", "версия фрагментов"))? as i8;
            let n = r.u16(pick("the number of fragments", "число фрагментов"))? as usize;
            let file = r.wstr(pick("the file of the fragments", "файл фрагментов"))?;
            let fragments = r.counted(n, |r| {
                Ok(QuestFragment {
                    stage: r.u32(pick("a quest fragment", "фрагмент квеста"))?,
                    log_entry: r.u32(pick("a quest fragment", "фрагмент квеста"))?,
                    unknown: r.u8(pick("a quest fragment", "фрагмент квеста"))?,
                    script: r.wstr(pick("the script of a fragment", "скрипт фрагмента"))?,
                    function: r.wstr(pick("the function of a fragment", "функция фрагмента"))?,
                })
            })?;
            let aliases = if r.at_end() {
                None
            } else {
                Some(r.list(false, pick("aliases", "алиасы"), |r| {
                    Ok(AliasScripts {
                        object: object(r, v1)?,
                        version: r.i16(pick("the version of an alias", "версия алиаса"))?,
                        object_format: r.i16(pick("the object format of an alias", "формат объектов алиаса"))?,
                        scripts: r.list(false, pick("the scripts of an alias", "скрипты алиаса"), |r| script(r, v1))?,
                    })
                })?)
            };
            Fragments::Quest(QuestFragments {
                version,
                file,
                fragments,
                aliases,
            })
        }
        _ => return Ok(None),
    }))
}

pub(crate) fn decode(data: &[u8], record: Sig) -> Result<Vmad> {
    let mut r = R { d: data, pos: 0 };
    let version = r.i16(pick("the version", "версию"))?;
    let object_format = r.i16(pick("the object format", "формат объектов"))?;
    // wbScriptObjFormatDecider: 1 is the old order, everything else the new one.
    let v1 = object_format == 1;
    let scripts = r.list(false, pick("scripts", "скрипты"), |r| script(r, v1))?;
    let fragments = if r.at_end() {
        None
    } else {
        fragments(&mut r, record, v1)?
    };
    Ok(Vmad {
        version,
        object_format,
        scripts,
        fragments,
        tail: data[r.pos..].to_vec(),
    })
}

struct W {
    out: Vec<u8>,
    v1: bool,
}

impl W {
    fn b(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
    }
    fn u16(&mut self, n: usize) {
        self.b(&(n as u16).to_le_bytes());
    }
    fn u32(&mut self, n: usize) {
        self.b(&(n as u32).to_le_bytes());
    }
    fn wstr(&mut self, s: &[u8]) {
        self.u16(s.len());
        self.b(s);
    }
    fn object(&mut self, o: &Object) {
        if self.v1 {
            self.b(&o.form.to_le_bytes());
            self.b(&o.alias.to_le_bytes());
            self.b(&o.unused.to_le_bytes());
        } else {
            self.b(&o.unused.to_le_bytes());
            self.b(&o.alias.to_le_bytes());
            self.b(&o.form.to_le_bytes());
        }
    }
    fn value(&mut self, v: &Value) {
        match v {
            Value::None(_) => {}
            Value::Object(o) => self.object(o),
            Value::String(s) => self.wstr(s),
            Value::Int(x) => self.b(&x.to_le_bytes()),
            Value::Float(x) => self.b(&x.to_le_bytes()),
            Value::Bool(x) => self.b(&[*x]),
            Value::Objects(v) => {
                self.u32(v.len());
                v.iter().for_each(|o| self.object(o));
            }
            Value::Strings(v) => {
                self.u32(v.len());
                v.iter().for_each(|s| self.wstr(s));
            }
            Value::Ints(v) => {
                self.u32(v.len());
                v.iter().for_each(|x| self.b(&x.to_le_bytes()));
            }
            Value::Floats(v) => {
                self.u32(v.len());
                v.iter().for_each(|x| self.b(&x.to_le_bytes()));
            }
            Value::Bools(v) => {
                self.u32(v.len());
                self.b(v);
            }
        }
    }
    fn scripts(&mut self, scripts: &[Script]) {
        self.u16(scripts.len());
        for s in scripts {
            self.wstr(&s.name);
            self.b(&[s.flags]);
            self.u16(s.properties.len());
            for p in &s.properties {
                self.wstr(&p.name);
                self.b(&[p.value.type_code(), p.flags]);
                self.value(&p.value);
            }
        }
    }
    fn fragment(&mut self, unknown: u8, script: &[u8], function: &[u8]) {
        self.b(&[unknown]);
        self.wstr(script);
        self.wstr(function);
    }
    fn events(&mut self, e: &EventFragments) {
        self.b(&[e.version as u8, e.flags]);
        self.wstr(&e.file);
        for f in &e.fragments {
            self.fragment(f.unknown, &f.script, &f.function);
        }
    }
}

pub(crate) fn encode(v: &Vmad) -> Vec<u8> {
    let mut w = W {
        out: Vec::new(),
        v1: v.object_format == 1,
    };
    w.b(&v.version.to_le_bytes());
    w.b(&v.object_format.to_le_bytes());
    w.scripts(&v.scripts);
    match &v.fragments {
        None => {}
        Some(Fragments::Info(e) | Fragments::Pack(e)) => w.events(e),
        Some(Fragments::Scene(s)) => {
            w.events(&s.events);
            w.u16(s.phases.len());
            for f in &s.phases {
                w.b(&[f.flags]);
                w.b(&f.phase.to_le_bytes());
                w.fragment(f.unknown, &f.script, &f.function);
            }
        }
        Some(Fragments::Perk(p)) => {
            w.b(&[p.version as u8]);
            w.wstr(&p.file);
            w.u16(p.fragments.len());
            for f in &p.fragments {
                w.b(&f.index.to_le_bytes());
                w.fragment(f.unknown, &f.script, &f.function);
            }
        }
        Some(Fragments::Quest(q)) => {
            w.b(&[q.version as u8]);
            w.u16(q.fragments.len());
            w.wstr(&q.file);
            for f in &q.fragments {
                w.b(&f.stage.to_le_bytes());
                w.b(&f.log_entry.to_le_bytes());
                w.fragment(f.unknown, &f.script, &f.function);
            }
            if let Some(aliases) = &q.aliases {
                w.u16(aliases.len());
                for a in aliases {
                    w.object(&a.object);
                    w.b(&a.version.to_le_bytes());
                    w.b(&a.object_format.to_le_bytes());
                    w.scripts(&a.scripts);
                }
            }
        }
    }
    w.b(&v.tail);
    w.out
}
