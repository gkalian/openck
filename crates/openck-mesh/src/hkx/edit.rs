//! Container editing: fields, strings, arrays, new objects, the behavior graph, animations. Numbers change in place;
//! what
//! does not fit is appended to the end of the data section and the pointer is moved. Other bytes are not touched.

use crate::hkx::fields::{self, Field, Kind, Value};
use crate::hkx::{Error, Hkx, Result};
use openck_lang::pick;

/// A place in the file: section and offset.
pub type Place = (usize, usize);

/// Data and object sections are never larger.
const MANY: usize = 1 << 28;

impl Hkx {
    pub fn class_of(&self, p: Place) -> Option<String> {
        self.objects().into_iter().find(|o| (o.section, o.at) == p).map(|o| o.class)
    }

    /// An object field by name.
    pub fn field(&self, p: Place, name: &str) -> Result<Value> {
        let f = self.known(p, name)?;
        fields::get(&self.view(p.0, p.1), &f)
    }

    fn known(&self, p: Place, name: &str) -> Result<Field> {
        let class = self.class_of(p).ok_or(Error::Field(pick("no such object", "нет такого объекта")))?;
        fields::of(&class).and_then(|f| f.into_iter().find(|f| f.name == name)).ok_or(Error::Field(pick("no such field",
            "нет такого поля")))
    }

    /// Change an object field. Pointers must lead to existing objects.
    pub fn set_field(&mut self, p: Place, name: &str, v: &Value) -> Result<()> {
        let f = self.known(p, name)?;
        self.put(p, &f, v)
    }

    /// Change a field of a row of a struct array.
    pub fn set_row(&mut self, p: Place, array: &str, i: usize, name: &str, v: &Value) -> Result<()> {
        let (at, f) = self.row_field(p, array, i, name)?;
        self.put(at, &f, v)
    }

    pub fn row(&self, p: Place, array: &str, i: usize, name: &str) -> Result<Value> {
        let (at, f) = self.row_field(p, array, i, name)?;
        fields::get(&self.view(at.0, at.1), &f)
    }

    fn row_field(&self, p: Place, array: &str, i: usize, name: &str) -> Result<(Place, Field)> {
        let a = self.known(p, array)?;
        let class = self.class_of(p).unwrap_or_default();
        let (size, list) = fields::row(&class, array).ok_or(Error::Field(pick("not an array of strings",
            "не массив строк")))?;
        let (v, n) = self.view(p.0, p.1).array(a.at, size)?;
        if i >= n {
            return Err(Error::Field(pick("no such string", "нет такой строки")));
        }
        let f = list.into_iter().find(|f| f.name == name).ok_or(Error::Field(pick("no such field", "нет такого поля")))?;
        Ok(((v.section, v.at + size * i), f))
    }

    fn put(&mut self, p: Place, f: &Field, v: &Value) -> Result<()> {
        // The field must fit in the data.
        self.view(p.0, p.1).bytes(f.at, f.kind.size().0)?;
        let at = (p.0, p.1 + f.at);
        let int = |lo: i64, hi: i64| match v {
            Value::Int(x) if (lo..=hi).contains(x) => Ok(*x),
            Value::Int(_) => Err(Error::Field(pick("the number does not fit", "число не помещается"))),
            _ => Err(Error::Field(pick("a value of another kind", "значение другого вида"))),
        };
        match (f.kind, v) {
            (Kind::Bool, Value::Bool(b)) => self.write(at, &[u8::from(*b)]),
            (Kind::I8, _) => self.write(at, &(int(-128, 127)? as i8).to_le_bytes()),
            (Kind::I16, _) => self.write(at, &(int(-32_768, 32_767)? as i16).to_le_bytes()),
            (Kind::U16, _) => self.write(at, &(int(0, 65_535)? as u16).to_le_bytes()),
            (Kind::I32, _) => self.write(at, &(int(i64::from(i32::MIN), i64::from(i32::MAX))? as i32).to_le_bytes()),
            (Kind::U32, _) => self.write(at, &(int(0, i64::from(u32::MAX))? as u32).to_le_bytes()),
            (Kind::F32, Value::Float(x)) if x.is_finite() => self.write(at, &x.to_le_bytes()),
            (Kind::Vec4, Value::Vec4(x)) if x.iter().all(|x| x.is_finite()) => self.write(at, &x.map(f32::to_le_bytes).concat()),
            (Kind::Text, Value::Text(s)) => return self.set_text(at, s),
            (Kind::Ref, Value::Ref(to)) => {
                self.check(*to)?;
                self.point(at, *to);
            }
            (Kind::Floats, Value::Floats(x)) if x.iter().all(|x| x.is_finite()) => return self.set_bytes(at, &x.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>(), x.len()),
            (Kind::Vecs, Value::Vecs(x)) if x.iter().flatten().all(|x| x.is_finite()) => return self.set_bytes(at, &x.iter().flatten().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>(), x.len()),
            (Kind::Shorts, Value::Ints(x)) => {
                let b = x.iter().map(|x| i16::try_from(*x).map(i16::to_le_bytes)).collect::<std::result::Result<Vec<_>, _>>();
                return self.set_bytes(at, &b.map_err(|_| Error::Field(pick("the number does not fit",
                    "число не помещается")))?.concat(), x.len());
            }
            (Kind::Ints, Value::Ints(x)) => {
                let b = x.iter().map(|x| i32::try_from(*x).map(i32::to_le_bytes)).collect::<std::result::Result<Vec<_>, _>>();
                return self.set_bytes(at, &b.map_err(|_| Error::Field(pick("the number does not fit",
                    "число не помещается")))?.concat(), x.len());
            }
            (Kind::Refs, Value::Refs(x)) => {
                x.iter().try_for_each(|x| self.check(*x))?;
                self.set_bytes(at, &vec![0; 8 * x.len()], x.len())?;
                if let Some(to) = self.view(at.0, at.1).ptr(0).map(|v| (v.section, v.at)) {
                    x.iter().enumerate().for_each(|(i, x)| self.point((to.0, to.1 + 8 * i), *x));
                }
            }
            _ => return Err(Error::Field(pick("a value of another kind", "значение другого вида"))),
        }
        Ok(())
    }

    fn check(&self, to: Option<Place>) -> Result<()> {
        match to {
            Some(p) if self.class_of(p).is_none() => Err(Error::Field(pick("the pointer does not lead to an object",
                "указатель не на объект"))),
            _ => Ok(()),
        }
    }

    fn write(&mut self, at: Place, b: &[u8]) {
        if let Some(to) = self.sections.get_mut(at.0).and_then(|s| s.data.get_mut(at.1..at.1 + b.len())) {
            to.copy_from_slice(b);
        }
    }

    /// A field pointer; the tables stay sorted by position.
    fn point(&mut self, at: Place, to: Option<Place>) {
        // In a broken file a pointer may even lead to a section that does not exist.
        let object = to.is_some_and(|t| self.sections.get(t.0).is_some_and(|s| s.classes.iter().any(|c| c[0] as usize == t.1)));
        let Some(s) = self.sections.get_mut(at.0) else { return };
        let from = at.1 as u32;
        s.local.retain(|l| l[0] != from);
        s.global.retain(|g| g[0] != from);
        let Some(t) = to else { return };
        // Objects are referenced through the object table, strings and arrays through the internal one.
        if object || t.0 != at.0 {
            let k = s.global.partition_point(|g| g[0] < from);
            s.global.insert(k, [from, t.0 as u32, t.1 as u32]);
        } else {
            let k = s.local.partition_point(|l| l[0] < from);
            s.local.insert(k, [from, t.1 as u32]);
        }
    }

    /// Append to the end of the section.
    fn append(&mut self, section: usize, b: &[u8]) -> Result<Place> {
        let d = &mut self.sections.get_mut(section).ok_or(Error::Field(pick("no section", "нет раздела")))?.data;
        let at = d.len().next_multiple_of(16);
        if at + b.len() > MANY {
            return Err(Error::Field(pick("the file is too large", "файл слишком велик")));
        }
        d.resize(at, 0);
        d.extend(b);
        let end = d.len().next_multiple_of(16);
        d.resize(end, 0);
        Ok((section, at))
    }

    fn set_text(&mut self, at: Place, s: &str) -> Result<()> {
        if s.contains('\0') {
            return Err(Error::Field(pick("a zero inside a string", "нуль в строке")));
        }
        if self.view(at.0, at.1).ptr(0).is_some() && self.view(at.0, at.1).text(0)? == s {
            return Ok(());
        }
        let to = self.append(at.0, &[s.as_bytes(), &[0]].concat())?;
        self.point(at, Some(to));
        Ok(())
    }

    /// Replace the contents of an `hkArray` (without pointers inside).
    fn set_bytes(&mut self, at: Place, b: &[u8], n: usize) -> Result<()> {
        let old = self.view(at.0, at.1).array(0, 0)?;
        let to = match old {
            // The same length: in place.
            (v, k) if k == n && n > 0 && v.bytes(0, b.len()).is_ok() => {
                let p = (v.section, v.at);
                self.unlink(p, b.len());
                self.write(p, b);
                return Ok(());
            }
            _ if n == 0 => None,
            _ => Some(self.append(at.0, b)?),
        };
        self.point(at, to);
        self.count(at, n);
        Ok(())
    }

    /// Element count and capacity with the "memory not owned" bit.
    fn count(&mut self, at: Place, n: usize) {
        self.write((at.0, at.1 + 8), &(n as u32).to_le_bytes());
        self.write((at.0, at.1 + 12), &(n as u32 | 0x8000_0000).to_le_bytes());
    }

    fn unlink(&mut self, p: Place, n: usize) {
        let inside = |x: u32| (p.1..p.1 + n).contains(&(x as usize));
        let s = &mut self.sections[p.0];
        s.local.retain(|l| !inside(l[0]));
        s.global.retain(|g| !inside(g[0]));
    }

    /// Insert an empty row into a row array; returns its index.
    pub fn push_row(&mut self, p: Place, array: &str) -> Result<usize> {
        let f = self.known(p, array)?;
        let class = self.class_of(p).unwrap_or_default();
        let (size, _) = fields::row(&class, array).ok_or(Error::Field(pick("not an array of strings", "не массив строк")))?;
        self.grow((p.0, p.1 + f.at), size)
    }

    /// Grow an `hkArray` by one element: the contents and their pointers move to the end of the section.
    fn grow(&mut self, at: Place, size: usize) -> Result<usize> {
        let (v, n) = self.view(at.0, at.1).array(0, size)?;
        let (old, mut b) = if n > 0 { ((v.section, v.at), v.bytes(0, n * size)?.to_vec()) } else { (at, Vec::new()) };
        b.resize((n + 1) * size, 0);
        let to = self.append(at.0, &b)?;
        if n > 0 {
            let inside = |x: u32| (old.1..old.1 + n * size).contains(&(x as usize));
            let s = &mut self.sections[at.0];
            let shift = |x: u32| (x as usize - old.1 + to.1) as u32;
            s.local.iter_mut().filter(|l| inside(l[0])).for_each(|l| l[0] = shift(l[0]));
            s.global.iter_mut().filter(|g| inside(g[0])).for_each(|g| g[0] = shift(g[0]));
            s.local.sort_unstable();
            s.global.sort_unstable();
        }
        self.point(at, Some(to));
        self.count(at, n + 1);
        Ok(n)
    }

    /// A copy of an object: the same fields and pointers; its top-level strings and arrays stay shared until they are
    /// changed. Arrays that change in place are copied right away.
    pub fn duplicate(&mut self, p: Place) -> Result<Place> {
        let class = self.class_of(p).ok_or(Error::Field(pick("no such object", "нет такого объекта")))?;
        let list = fields::of(&class).ok_or(Error::Field(pick("the class is not described", "класс не описан")))?;
        let size = self.header_len(p);
        let b = self.view(p.0, p.1).bytes(0, size)?.to_vec();
        let to = self.append(p.0, &b)?;
        let s = &self.sections[p.0];
        let inside = |x: u32| (p.1..p.1 + size).contains(&(x as usize));
        let (local, global): (Vec<_>, Vec<_>) = (s.local.iter().filter(|l| inside(l[0])).copied().collect(), s.global.iter().filter(|g| inside(g[0])).copied().collect());
        let class_row = *s.classes.iter().find(|c| c[0] as usize == p.1).ok_or(Error::Field(pick("no such object",
            "нет такого объекта")))?;
        self.sections[p.0].classes.push([to.1 as u32, class_row[1], class_row[2]]);
        for l in local {
            self.point((p.0, l[0] as usize - p.1 + to.1), Some((p.0, l[1] as usize)));
        }
        for g in global {
            self.point((p.0, g[0] as usize - p.1 + to.1), Some((g[1] as usize, g[2] as usize)));
        }
        for f in list {
            let size = match f.kind {
                Kind::Floats | Kind::Ints => 4,
                Kind::Shorts => 2,
                Kind::Vecs => 16,
                Kind::Refs => 8,
                Kind::Rows => match fields::row(&class, f.name) {
                    Some(r) => r.0,
                    None => continue,
                },
                _ => continue,
            };
            self.own(to, &f, size)?;
        }
        Ok(to)
    }

    /// An own instance of the array.
    fn own(&mut self, p: Place, f: &Field, size: usize) -> Result<()> {
        let at = (p.0, p.1 + f.at);
        let (v, n) = self.view(at.0, at.1).array(0, size)?;
        if n == 0 {
            return Ok(());
        }
        let old = (v.section, v.at);
        let b = v.bytes(0, n * size)?.to_vec();
        let to = self.append(at.0, &b)?;
        let s = &self.sections[at.0];
        let inside = |x: u32| (old.1..old.1 + n * size).contains(&(x as usize));
        let (local, global): (Vec<_>, Vec<_>) = (s.local.iter().filter(|l| inside(l[0])).copied().collect(), s.global.iter().filter(|g| inside(g[0])).copied().collect());
        self.point(at, Some(to));
        for l in local {
            self.point((at.0, l[0] as usize - old.1 + to.1), Some((at.0, l[1] as usize)));
        }
        for g in global {
            self.point((at.0, g[0] as usize - old.1 + to.1), Some((g[1] as usize, g[2] as usize)));
        }
        Ok(())
    }

    /// Length of the object head: up to its own data or to the next object.
    fn header_len(&self, p: Place) -> usize {
        let s = &self.sections[p.0];
        let end = s.classes.iter().map(|c| c[0] as usize).filter(|a| *a > p.1).min().unwrap_or(s.data.len());
        let own = s.local.iter().filter(|l| (p.1..end).contains(&(l[0] as usize))).map(|l| l[1] as usize).filter(|t| *t > p.1 && *t < end).min();
        own.unwrap_or(end) - p.1
    }

    /// The only object of a class.
    fn single(&self, class: &str) -> Result<Place> {
        self.objects().into_iter().find(|o| o.class == class).map(|o| (o.section, o.at)).ok_or(Error::Field(pick("the file has no behavior graph",
            "в файле нет графа поведения")))
    }

    /// Event number; a new one goes to the end of the list.
    pub fn add_event(&mut self, name: &str) -> Result<usize> {
        let (text, data) = (self.single("hkbBehaviorGraphStringData")?, self.single("hkbBehaviorGraphData")?);
        let names = self.view(text.0, text.1).texts(16)?;
        if let Some(i) = names.iter().position(|n| n == name) {
            return Ok(i);
        }
        // Event info (flags): a parallel array.
        let (_, infos) = self.view(data.0, data.1).array(64, 4)?;
        if infos != names.len() {
            return Err(Error::Field(pick("the numbers of event names and event infos differ",
                "имён и сведений о событиях не поровну")));
        }
        let i = self.grow((text.0, text.1 + 16), 8)?;
        let (v, _) = self.view(text.0, text.1 + 16).array(0, 8)?;
        let at = (v.section, v.at + 8 * i);
        self.set_text(at, name)?;
        self.grow((data.0, data.1 + 64), 4)?;
        Ok(i)
    }

    /// A new state machine state modeled on its state `like`: a free number, no transitions or events.
    pub fn add_state(&mut self, machine: Place, like: usize, name: &str, generator: Place) -> Result<(Place, i32)> {
        let Value::Refs(mut states) = self.field(machine, "states")? else { return Err(Error::Field(pick("not a state machine",
            "не автомат"))) };
        let sample = states.get(like).copied().flatten().ok_or(Error::Field(pick("no such state", "нет такого состояния")))?;
        self.check(Some(generator))?;
        let mut id = 0;
        for s in states.iter().flatten() {
            if let Value::Int(x) = self.field(*s, "stateId")? {
                id = id.max(x as i32 + 1);
            }
        }
        let new = self.duplicate(sample)?;
        self.set_field(new, "name", &Value::Text(name.into()))?;
        self.set_field(new, "stateId", &Value::Int(i64::from(id)))?;
        self.set_field(new, "generator", &Value::Ref(Some(generator)))?;
        for f in ["transitions", "enterNotifyEvents", "exitNotifyEvents", "variableBindingSet"] {
            self.set_field(new, f, &Value::Ref(None))?;
        }
        states.push(Some(new));
        self.set_field(machine, "states", &Value::Refs(states))?;
        Ok((new, id))
    }

    /// A new state transition on an event. Blending, flags and priority as in a template transition (the transitions
    /// object and the row number).
    pub fn add_transition(&mut self, state: Place, like: (Place, usize), event: usize, to: i32) -> Result<()> {
        let list = match self.field(state, "transitions")? {
            Value::Ref(Some(p)) => p,
            _ => {
                let p = self.duplicate(like.0)?;
                // The state had no transitions of its own: the empty list stays.
                let f = self.known(p, "transitions")?;
                self.point((p.0, p.1 + f.at), None);
                self.count((p.0, p.1 + f.at), 0);
                self.set_field(state, "transitions", &Value::Ref(Some(p)))?;
                p
            }
        };
        let (_, rows) = fields::row("hkbStateMachineTransitionInfoArray", "transitions").ok_or(Error::Field(pick("the class is not described",
            "класс не описан")))?;
        let values: Vec<(&str, Value)> = rows.iter().map(|f| Ok((f.name, self.row(like.0, "transitions", like.1, f.name)?))).collect::<Result<_>>()?;
        let i = self.push_row(list, "transitions")?;
        for (n, v) in values {
            self.set_row(list, "transitions", i, n, &v)?;
        }
        self.set_row(list, "transitions", i, "eventId", &Value::Int(event as i64))?;
        self.set_row(list, "transitions", i, "toStateId", &Value::Int(i64::from(to)))?;
        Ok(())
    }

    /// Replace animation tracks with frames (`frames[frame][track]`): compression with first-degree Havok splines.
    /// Float tracks
    /// (`float_tracks`) stay if the frame count is unchanged, otherwise it is an error.
    pub fn set_animation(&mut self, p: Place, frames: &[Vec<crate::hkx::anim::Transform>], frame_duration: f32) -> Result<()> {
        if self.class_of(p).as_deref() != Some("hkaSplineCompressedAnimation") {
            return Err(Error::Animation(pick("not a spline-compressed animation", "не сжатая сплайнами анимация")));
        }
        let old = crate::hkx::anim::Animation::read(self.view(p.0, p.1))?;
        let floats: Vec<Vec<f32>> = match old.float_tracks {
            0 => vec![Vec::new(); frames.len()],
            _ if frames.len() == old.frames => (0..old.frames).map(|i| old.sample_floats(i as f32 * old.frame_duration)).collect(),
            _ => return Err(Error::Animation(pick("the number of frames cannot change with float tracks",
                "число кадров с числами-дорожками не меняется"))),
        };
        if frames.is_empty() || frames.len() > 1 << 20 || frames.iter().any(|f| f.len() != old.tracks) || !(frame_duration.is_finite() && frame_duration > 0.0) {
            return Err(Error::Animation(pick("frames or tracks", "кадры или дорожки")));
        }
        let e = crate::hkx::spline::encode(frames, &floats)?;
        let last = (frames.len() - 1) as f32;
        let put = |h: &mut Hkx, off: usize, v: f32| h.write((p.0, p.1 + off), &v.to_le_bytes());
        put(self, 20, last * frame_duration);
        put(self, 72, (crate::hkx::spline::STEP as f32) * frame_duration);
        put(self, 76, 1.0 / (crate::hkx::spline::STEP as f32 * frame_duration));
        put(self, 80, frame_duration);
        for (off, n) in [(56, frames.len()), (60, e.blocks.len()), (64, crate::hkx::spline::STEP + 1), (68, e.mask)] {
            self.write((p.0, p.1 + off), &(n as u32).to_le_bytes());
        }
        let ints = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let at = |off: usize| (p.0, p.1 + off);
        self.set_bytes(at(88), &ints(&e.blocks), e.blocks.len())?;
        self.set_bytes(at(104), &ints(&e.floats), e.floats.len())?;
        self.set_bytes(at(120), &[], 0)?;
        self.set_bytes(at(136), &[], 0)?;
        self.set_bytes(at(152), &e.data, e.data.len())
    }
}
