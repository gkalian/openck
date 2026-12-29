//! PEX bytes ↔ structure. All numbers are big-endian.

use crate::pex::*;
use openck_lang::pick;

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
        self.arr(what).map(u16::from_be_bytes)
    }
    fn u32(&mut self, what: &'static str) -> Result<u32> {
        self.arr(what).map(u32::from_be_bytes)
    }
    fn u64(&mut self, what: &'static str) -> Result<u64> {
        self.arr(what).map(u64::from_be_bytes)
    }
    fn str(&mut self, what: &'static str) -> Result<Str> {
        let n = self.u16(what)? as usize;
        Ok(self.take(n, what)?.to_vec())
    }
    /// A u16 counter + elements. Capacity is at most the remaining data: a counter from the file does not dictate
    /// memory.
    fn list<T>(
        &mut self,
        what: &'static str,
        mut f: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let n = self.u16(what)? as usize;
        let mut v = Vec::with_capacity(n.min(self.d.len() - self.pos));
        for _ in 0..n {
            v.push(f(self)?);
        }
        Ok(v)
    }
    fn pair(&mut self, what: &'static str) -> Result<(StrId, StrId)> {
        Ok((self.u16(what)?, self.u16(what)?))
    }

    fn data(&mut self) -> Result<Data> {
        let what = pick("value", "значение");
        let at = self.pos;
        Ok(match self.u8(what)? {
            0 => Data::None,
            1 => Data::Ident(self.u16(what)?),
            2 => Data::Str(self.u16(what)?),
            3 => Data::Int(self.arr(what).map(i32::from_be_bytes)?),
            4 => Data::Float(self.arr(what).map(f32::from_be_bytes)?),
            5 => Data::Bool(self.u8(what)?),
            ty => return Err(Error::DataType { at, ty }),
        })
    }

    fn function(&mut self) -> Result<Function> {
        let what = pick("function", "функция");
        let ret = self.u16(what)?;
        let doc = self.u16(what)?;
        let user_flags = self.u32(what)?;
        let flags = self.u8(what)?;
        let params = self.list(pick("parameters", "параметры"), |r| r.pair(pick("parameter", "параметр")))?;
        let locals = self.list(pick("locals", "локальные"), |r| r.pair(pick("local", "локальная")))?;
        let code = self.list(pick("instructions", "инструкции"), |r| {
            let at = r.pos;
            let op = r.u8(pick("instruction", "инструкция"))?;
            let Some(&(_, fixed, var)) = OPCODES.get(op as usize) else {
                return Err(Error::Opcode { at, op });
            };
            let mut args = Vec::with_capacity(fixed as usize + 1);
            for _ in 0..fixed {
                args.push(r.data()?);
            }
            if var {
                let at = r.pos;
                let Data::Int(n) = r.data()? else {
                    return Err(Error::VarArgs { at });
                };
                args.push(Data::Int(n));
                for _ in 0..n.max(0) {
                    args.push(r.data()?);
                }
            }
            Ok(Instruction { op, args })
        })?;
        Ok(Function {
            ret,
            doc,
            user_flags,
            flags,
            params,
            locals,
            code,
        })
    }

    fn object(&mut self) -> Result<Object> {
        let what = pick("object", "объект");
        let name = self.u16(what)?;
        let size = self.u32(what)?;
        let parent = self.u16(what)?;
        let doc = self.u16(what)?;
        let user_flags = self.u32(what)?;
        let auto_state = self.u16(what)?;
        let variables = self.list(pick("variables", "переменные"), |r| {
            Ok(Variable {
                name: r.u16(pick("variable", "переменная"))?,
                ty: r.u16(pick("variable", "переменная"))?,
                user_flags: r.u32(pick("variable", "переменная"))?,
                value: r.data()?,
            })
        })?;
        let properties = self.list(pick("properties", "свойства"), |r| {
            let what = pick("property", "свойство");
            let name = r.u16(what)?;
            let ty = r.u16(what)?;
            let doc = r.u16(what)?;
            let user_flags = r.u32(what)?;
            let flags = r.u8(what)?;
            let auto = flags & property_flag::AUTO != 0;
            let auto_var = if auto { Some(r.u16(what)?) } else { None };
            let read = if !auto && flags & property_flag::READ != 0 {
                Some(r.function()?)
            } else {
                None
            };
            let write = if !auto && flags & property_flag::WRITE != 0 {
                Some(r.function()?)
            } else {
                None
            };
            Ok(Property {
                name,
                ty,
                doc,
                user_flags,
                flags,
                auto_var,
                read,
                write,
            })
        })?;
        let states = self.list(pick("states", "состояния"), |r| {
            Ok(State {
                name: r.u16(pick("state", "состояние"))?,
                functions: r.list(pick("functions", "функции"), |r| Ok((r.u16(pick("function", "функция"))?, r.function()?)))?,
            })
        })?;
        Ok(Object {
            name,
            size,
            parent,
            doc,
            user_flags,
            auto_state,
            variables,
            properties,
            states,
        })
    }
}

pub(crate) fn decode(data: &[u8]) -> Result<Pex> {
    let mut r = R { d: data, pos: 0 };
    let magic = r.u32(pick("the signature", "сигнатуру"))?;
    if magic != MAGIC {
        return Err(Error::Magic(magic));
    }
    let major = r.u8(pick("the version", "версию"))?;
    let minor = r.u8(pick("the version", "версию"))?;
    let game = r.u16(pick("the game", "игру"))?;
    let compiled = r.u64(pick("the compilation time", "время компиляции"))?;
    let source = r.str(pick("the name of the source", "имя исходника"))?;
    let user = r.str(pick("the user", "пользователя"))?;
    let machine = r.str(pick("the computer", "компьютер"))?;
    let strings = r.list(pick("the string table", "таблицу строк"), |r| r.str(pick("a string", "строку")))?;
    let has_debug = r.u8(pick("the debug information", "отладку"))?;
    let debug = if has_debug != 0 {
        Some(DebugInfo {
            modified: r.u64(pick("the debug information", "отладку"))?,
            functions: r.list(pick("the debug information of functions", "отладку функций"), |r| {
                let what = pick("the debug information of a function", "отладку функции");
                Ok(DebugFunction {
                    object: r.u16(what)?,
                    state: r.u16(what)?,
                    function: r.u16(what)?,
                    kind: r.u8(what)?,
                    lines: r.list(what, |r| r.u16(what))?,
                })
            })?,
        })
    } else {
        None
    };
    let user_flags = r.list(pick("user flags", "пользовательские флаги"), |r| {
        Ok(UserFlag {
            name: r.u16(pick("flag", "флаг"))?,
            bit: r.u8(pick("flag", "флаг"))?,
        })
    })?;
    let objects = r.list(pick("objects", "объекты"), |r| r.object())?;
    if r.pos != data.len() {
        return Err(Error::Eof {
            at: r.pos,
            what: pick("the end of the file (extra bytes)", "конец файла (лишние байты)"),
        });
    }
    Ok(Pex {
        major,
        minor,
        game,
        compiled,
        source,
        user,
        machine,
        strings,
        has_debug,
        debug,
        user_flags,
        objects,
    })
}

#[derive(Default)]
struct W(Vec<u8>);

impl W {
    fn b(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
    fn u8(&mut self, x: u8) {
        self.0.push(x);
    }
    fn u16(&mut self, x: u16) {
        self.b(&x.to_be_bytes());
    }
    fn len(&mut self, n: usize) {
        self.u16(n as u16);
    }
    fn u32(&mut self, x: u32) {
        self.b(&x.to_be_bytes());
    }
    fn str(&mut self, s: &[u8]) {
        self.len(s.len());
        self.b(s);
    }
    fn pairs(&mut self, v: &[(StrId, StrId)]) {
        self.len(v.len());
        for (a, b) in v {
            self.u16(*a);
            self.u16(*b);
        }
    }
    fn data(&mut self, d: &Data) {
        match *d {
            Data::None => self.u8(0),
            Data::Ident(s) => {
                self.u8(1);
                self.u16(s)
            }
            Data::Str(s) => {
                self.u8(2);
                self.u16(s)
            }
            Data::Int(x) => {
                self.u8(3);
                self.b(&x.to_be_bytes())
            }
            Data::Float(x) => {
                self.u8(4);
                self.b(&x.to_be_bytes())
            }
            Data::Bool(x) => {
                self.u8(5);
                self.u8(x)
            }
        }
    }
    fn function(&mut self, f: &Function) {
        self.u16(f.ret);
        self.u16(f.doc);
        self.u32(f.user_flags);
        self.u8(f.flags);
        self.pairs(&f.params);
        self.pairs(&f.locals);
        self.len(f.code.len());
        for i in &f.code {
            self.u8(i.op);
            i.args.iter().for_each(|a| self.data(a));
        }
    }
    fn object(&mut self, o: &Object) {
        self.u16(o.name);
        let at = self.0.len();
        self.u32(0);
        self.u16(o.parent);
        self.u16(o.doc);
        self.u32(o.user_flags);
        self.u16(o.auto_state);
        self.len(o.variables.len());
        for v in &o.variables {
            self.u16(v.name);
            self.u16(v.ty);
            self.u32(v.user_flags);
            self.data(&v.value);
        }
        self.len(o.properties.len());
        for p in &o.properties {
            self.u16(p.name);
            self.u16(p.ty);
            self.u16(p.doc);
            self.u32(p.user_flags);
            self.u8(p.flags);
            if let Some(v) = p.auto_var {
                self.u16(v);
            }
            if let Some(f) = &p.read {
                self.function(f);
            }
            if let Some(f) = &p.write {
                self.function(f);
            }
        }
        self.len(o.states.len());
        for s in &o.states {
            self.u16(s.name);
            self.len(s.functions.len());
            for (n, f) in &s.functions {
                self.u16(*n);
                self.function(f);
            }
        }
        let size = (self.0.len() - at) as u32;
        self.0[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
}

pub(crate) fn encode(p: &Pex) -> Vec<u8> {
    let mut w = W::default();
    w.u32(MAGIC);
    w.u8(p.major);
    w.u8(p.minor);
    w.u16(p.game);
    w.b(&p.compiled.to_be_bytes());
    w.str(&p.source);
    w.str(&p.user);
    w.str(&p.machine);
    w.len(p.strings.len());
    p.strings.iter().for_each(|s| w.str(s));
    w.u8(p.has_debug);
    if let Some(d) = &p.debug {
        w.b(&d.modified.to_be_bytes());
        w.len(d.functions.len());
        for f in &d.functions {
            w.u16(f.object);
            w.u16(f.state);
            w.u16(f.function);
            w.u8(f.kind);
            w.len(f.lines.len());
            f.lines.iter().for_each(|l| w.u16(*l));
        }
    }
    w.len(p.user_flags.len());
    for f in &p.user_flags {
        w.u16(f.name);
        w.u8(f.bit);
    }
    w.len(p.objects.len());
    p.objects.iter().for_each(|o| w.object(o));
    w.0
}
