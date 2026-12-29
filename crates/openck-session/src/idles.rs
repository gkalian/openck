//! The tree of idle animations: every one names its parent and the one before it (`ANAM`).

use std::collections::HashMap;

use openck_edit::forms::{Names, Place, create, unique_edid};
use openck_esp::Sig;
use openck_lang::{pick, tr};
use openck_plugins::GlobalId;

use crate::batch::set;
use crate::folders::{find, u32_at};
use crate::{Result, Session, other};

#[derive(Clone, Debug, Default)]
pub struct IdleNode {
    pub edid: String,
    /// An idle, or the action the tree of a behavior grows from.
    pub parent: Option<GlobalId>,
    pub previous: Option<GlobalId>,
    /// The behavior file (`DNAM`).
    pub file: String,
    /// The active plugin has it.
    pub active: bool,
    pub deleted: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Idles {
    pub nodes: HashMap<GlobalId, IdleNode>,
    /// In their order, by the parent and, for those of an action or of nothing, by the file.
    pub children: HashMap<(Option<GlobalId>, String), Vec<GlobalId>>,
}

impl Idles {
    fn key(&self, g: GlobalId) -> Option<(Option<GlobalId>, String)> {
        let n = self.nodes.get(&g)?;
        let inner = n.parent.is_some_and(|p| self.nodes.contains_key(&p));
        Some((n.parent, if inner { String::new() } else { n.file.to_lowercase() }))
    }

    /// The idle with its neighbours.
    pub fn siblings(&self, g: GlobalId) -> &[GlobalId] {
        self.key(g).and_then(|k| self.children.get(&k)).map_or(&[], Vec::as_slice)
    }

    /// The behavior file: what lies in other idles may have none of its own.
    pub fn file(&self, g: GlobalId) -> &str {
        let mut at = g;
        for _ in 0..self.nodes.len() {
            match self.nodes.get(&at).and_then(|n| n.parent).filter(|p| self.nodes.contains_key(p)) {
                Some(p) => at = p,
                None => break,
            }
        }
        self.nodes.get(&at).map_or("", |n| &n.file)
    }

    /// The behavior projects the idles name, in the order of the alphabet.
    pub fn files(&self) -> Vec<String> {
        let mut out: Vec<String> = self.nodes.values().map(|n| n.file.clone()).filter(|f| !f.is_empty()).collect();
        out.sort_by_key(|f| (f.to_lowercase(), f.clone()));
        out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        out
    }

    pub fn under(&self, g: GlobalId) -> &[GlobalId] {
        self.children.get(&(Some(g), String::new())).map_or(&[], Vec::as_slice)
    }
}

/// Follow the links to the one before; what hangs on nothing known goes last, by number.
fn chain(nodes: &HashMap<GlobalId, IdleNode>, mut left: Vec<GlobalId>) -> Vec<GlobalId> {
    left.sort();
    let mut out: Vec<GlobalId> = Vec::with_capacity(left.len());
    let mut after: HashMap<Option<GlobalId>, Vec<GlobalId>> = HashMap::new();
    for g in &left {
        after.entry(nodes[g].previous).or_default().push(*g);
    }
    let mut next = after.remove(&None).unwrap_or_default();
    while !next.is_empty() {
        out.extend(&next);
        next = next.iter().filter_map(|g| after.remove(&Some(*g))).flatten().collect();
    }
    let known: std::collections::HashSet<GlobalId> = out.iter().copied().collect();
    out.extend(left.into_iter().filter(|g| !known.contains(g)));
    out
}

/// Where an idle is put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IdlePlace {
    /// Among the neighbours of this idle.
    Before(GlobalId),
    After(GlobalId),
    First(GlobalId),
    Last(GlobalId),
    /// The root of an action, which has none yet.
    Root(GlobalId),
    /// Of no action: these have no order and nothing under them.
    Loose,
}

impl Session {
    pub fn idles(&mut self) -> Idles {
        self.tree_of(*b"IDLE")
    }

    /// The paths of the camera: they hang on each other the same way.
    pub fn camera_paths(&mut self) -> Idles {
        self.tree_of(*b"CPTH")
    }

    fn tree_of(&mut self, sig: [u8; 4]) -> Idles {
        let mut out = Idles::default();
        for g in self.forms_of(Sig(sig)) {
            let Some((p, f)) = self.shown_fields(g) else { continue };
            let link = |at| find(&f, b"ANAM").and_then(|x| u32_at(&x.data, at)).filter(|x| *x != 0).map(|x| self.set.to_global(p, openck_esp::FormId(x)));
            let file = find(&f, b"DNAM").map(|x| self.encoding.decode(x.data.strip_suffix(&[0]).unwrap_or(&x.data))).unwrap_or_default();
            let deleted = self.set.record(p, g).is_some_and(|r| r.header.flags.has(openck_esp::RecordFlags::DELETED));
            let active = self.state_of(g) != crate::RowState::Untouched;
            out.nodes.insert(g, IdleNode { edid: self.editor_id(g), parent: link(0), previous: link(4), file, active, deleted });
        }
        let mut groups: HashMap<_, Vec<GlobalId>> = HashMap::new();
        for g in out.nodes.keys() {
            groups.entry(out.key(*g).unwrap()).or_default().push(*g);
        }
        out.children = groups.into_iter().map(|(k, v)| (k, chain(&out.nodes, v))).collect();
        out
    }

    /// The default objects as the game puts them together: a file names only its own, the rest are of the files before it.
    pub fn default_objects(&self, g: GlobalId) -> Vec<([u8; 4], u32)> {
        let mut out: Vec<([u8; 4], u32)> = Vec::new();
        for p in self.set.chain(g).into_iter().filter(|p| *p != self.active) {
            let Some(f) = self.set.record(p, g).and_then(|r| r.fields().ok()) else { continue };
            for c in find(&f, b"DNAM").map_or(&[][..], |x| x.data.as_chunks::<8>().0) {
                let (name, id) = (c[..4].try_into().unwrap(), u32_at(c, 4).unwrap_or(0));
                if name == [0; 4] {
                    continue;
                }
                let id = if id == 0 { 0 } else { self.set.to_global(p, openck_esp::FormId(id)).0 };
                match out.iter_mut().find(|x| x.0 == name) {
                    Some(x) => x.1 = id,
                    None => out.push((name, id)),
                }
            }
        }
        out
    }

    /// Swap an idle or a path of the camera with its neighbour: Move Up and Move Down.
    pub fn idle_shift(&mut self, g: GlobalId, up: bool) -> Result<()> {
        let camera = self.sig_of(g) == Some(Sig(*b"CPTH"));
        let all = if camera { self.camera_paths() } else { self.idles() };
        let was = all.siblings(g);
        let at = was.iter().position(|x| *x == g);
        let to = at.and_then(|i| if up { i.checked_sub(1) } else { Some(i + 1).filter(|t| *t < was.len()) });
        let (Some(at), Some(to)) = (at, to) else { return other(pick("there is nowhere to move", "двигать некуда")) };
        let mut want = was.to_vec();
        want.swap(at, to);
        let parent = all.nodes[&g].parent;
        self.placing(if camera { pick("Order of Camera Paths",
            "Порядок путей камеры") } else { pick("Order of Animations",
            "Порядок анимаций") }, |s| s.idle_order(&all, parent, &want))
    }

    /// Hang the idles on their parent one after another; `all` is how they were.
    fn idle_order(&mut self, all: &Idles, parent: Option<GlobalId>, want: &[GlobalId]) -> Result<()> {
        for (i, x) in want.iter().enumerate() {
            let prev = i.checked_sub(1).map(|i| want[i]);
            if all.nodes.get(x).is_some_and(|n| (n.parent, n.previous) == (parent, prev)) {
                continue;
            }
            let mut f = self.open_form(*x)?;
            let b = [parent, prev].map(|g| g.map_or(0, |g| g.0).to_le_bytes()).concat();
            set(&mut f, b"ANAM", Some(&b))?;
            self.apply_items(&f)?;
        }
        Ok(())
    }

    /// The parent at a place and its idles with `g` among them; the rules are those of the CK's tree.
    fn idle_seat(&self, all: &Idles, g: GlobalId, file: &str, at: IdlePlace) -> Result<(Option<GlobalId>, Vec<GlobalId>)> {
        let without = |l: &[GlobalId]| -> Vec<GlobalId> { l.iter().copied().filter(|x| *x != g).collect() };
        let (parent, mut list, i) = match at {
            IdlePlace::Before(x) | IdlePlace::After(x) => {
                let parent = all.nodes.get(&x).and_then(|n| n.parent).filter(|p| all.nodes.contains_key(p));
                let Some(parent) = parent else { return other(pick("an action has one root animation",
                    "у действия одна корневая анимация")) };
                let list = without(all.siblings(x));
                let i = list.iter().position(|y| *y == x).map_or(list.len(), |i| i + usize::from(matches!(at, IdlePlace::After(_))));
                (parent, list, i)
            }
            IdlePlace::First(p) | IdlePlace::Last(p) => {
                if all.nodes.get(&p).is_none_or(|n| n.parent.is_none()) {
                    return other(pick("there can be nothing under an animation without an action",
                        "под анимацией без действия ничего не бывает"));
                }
                let list = without(all.under(p));
                let i = if matches!(at, IdlePlace::First(_)) { 0 } else { list.len() };
                (p, list, i)
            }
            IdlePlace::Root(a) => {
                let taken = all.children.get(&(Some(a), file.to_lowercase())).is_some_and(|l| l.iter().any(|x| *x != g));
                if taken {
                    return other(pick("the action already has a root animation", "у действия уже есть корневая анимация"));
                }
                return Ok((Some(a), vec![g]));
            }
            IdlePlace::Loose => return Ok((None, vec![g])),
        };
        list.insert(i, g);
        Ok((Some(parent), list))
    }

    /// A new idle of a behavior file.
    pub fn idle_add(&mut self, edid: &str, file: &str, at: IdlePlace) -> Result<GlobalId> {
        let all = self.idles();
        self.placing(&tr!("New Animation {edid}", "Новая анимация {edid}"), |s| {
            let g = s.talk_form(b"IDLE", edid)?;
            s.idle_file(g, file)?;
            let mut f = s.open_form(g)?;
            set(&mut f, b"DATA", Some(&[0; 6]))?;
            s.apply_items(&f)?;
            let (parent, want) = s.idle_seat(&all, g, file, at)?;
            s.idle_order(&all, parent, &want)?;
            Ok(g)
        })
    }

    /// Duplicate: a copy right before the idle, without what is under it. The top one of an action has no copy.
    pub fn idle_duplicate(&mut self, g: GlobalId) -> Result<GlobalId> {
        let all = self.idles();
        self.placing(pick("Duplicate Animation", "Дубль анимации"), |s| {
            let names = Names::build(&s.set, s.active);
            let new = s.idle_twin(&names, g)?;
            let (parent, want) = s.idle_seat(&all, new, all.file(g), IdlePlace::Before(g))?;
            s.idle_order(&all, parent, &want)?;
            Ok(new)
        })
    }

    /// Paste: a copy of an idle with all under it, the last one under `to`.
    pub fn idle_paste(&mut self, from: GlobalId, to: GlobalId) -> Result<GlobalId> {
        let all = self.idles();
        self.placing(pick("Copy Animations", "Копия анимаций"), |s| {
            let names = Names::build(&s.set, s.active);
            let mut pairs = vec![(from, s.idle_twin(&names, from)?)];
            let mut k = 0;
            while let Some(&(old, new)) = pairs.get(k) {
                let mut kids = Vec::new();
                for x in all.under(old) {
                    if pairs.iter().any(|p| p.0 == *x) {
                        return other(pick("the parents of the animations form a ring",
                            "родители анимаций замкнуты в кольцо"));
                    }
                    kids.push((*x, s.idle_twin(&names, *x)?));
                }
                s.idle_order(&all, Some(new), &kids.iter().map(|k| k.1).collect::<Vec<_>>())?;
                pairs.extend(kids);
                k += 1;
            }
            let top = pairs[0].1;
            let (parent, want) = s.idle_seat(&all, top, all.file(to), IdlePlace::Last(to))?;
            s.idle_order(&all, parent, &want)?;
            // A branch of another file is now of this one.
            if !all.file(from).eq_ignore_ascii_case(all.file(to)) {
                for (_, new) in &pairs {
                    s.idle_file(*new, all.file(to))?;
                }
            }
            Ok(top)
        })
    }

    /// The same idle under another name, not in the tree yet.
    fn idle_twin(&mut self, names: &Names, g: GlobalId) -> Result<GlobalId> {
        let p = self.active;
        let edid = self.editor_id(g);
        let edid = if edid.is_empty() { edid } else { unique_edid(names, &self.set.plugins[p].plugin, &edid) };
        let id = create(names, &mut self.set.plugins[p].plugin, &mut self.history, Sig(*b"IDLE"), &edid, Place::Top)?;
        self.set.reindex(p)?;
        let new = self.set.to_global(p, id);
        self.copy_into(g, new, &[])?;
        Ok(new)
    }

    /// Put an idle with all under it at another place of the same behavior file.
    pub fn idle_move(&mut self, g: GlobalId, at: IdlePlace) -> Result<()> {
        let all = self.idles();
        let Some(node) = all.nodes.get(&g) else { return other(tr!("no animation {g}", "анимации {g} нет")) };
        let file = all.file(g);
        if at == IdlePlace::Loose && !all.under(g).is_empty() {
            return other(pick("an animation that has others under it cannot be left without an action",
                "анимацию, под которой есть другие, нельзя оставить без действия"));
        }
        let near = match at {
            IdlePlace::Before(x) | IdlePlace::After(x) | IdlePlace::First(x) | IdlePlace::Last(x) => Some(x),
            _ => None,
        };
        let mut up = near;
        for _ in 0..=all.nodes.len() {
            if up == Some(g) {
                return other(pick("an animation cannot lie inside itself", "анимация не может лежать внутри себя"));
            }
            up = up.and_then(|x| all.nodes.get(&x)?.parent);
        }
        if near.is_some_and(|x| !all.file(x).eq_ignore_ascii_case(file)) {
            return other(pick("an animation cannot be moved to another behavior file",
                "анимацию нельзя перенести в другой файл поведения"));
        }
        let (parent, want) = self.idle_seat(&all, g, file, at)?;
        let left: Vec<GlobalId> = all.siblings(g).iter().copied().filter(|x| *x != g).collect();
        self.placing(pick("Move Animation", "Перенос анимации"), |s| {
            if parent != node.parent && node.parent.is_some() {
                s.idle_order(&all, node.parent, &left)?;
            }
            s.idle_order(&all, parent, &want)?;
            if near.is_none() && node.file.is_empty() && !file.is_empty() {
                s.idle_file(g, file)?;
            }
            Ok(())
        })
    }

    fn idle_file(&mut self, g: GlobalId, file: &str) -> Result<()> {
        let Ok(mut name) = self.encoding.encode(file) else { return other(tr!("the file name cannot be written: {file}",
            "имя файла не записать: {file}")) };
        name.push(0);
        let mut f = self.open_form(g)?;
        set(&mut f, b"DNAM", Some(&name))?;
        self.apply_items(&f)
    }

    /// An idle and all under it, by the one that comes later in the tree first.
    pub fn idle_branch(&mut self, g: GlobalId) -> Vec<GlobalId> {
        let all = self.idles();
        let mut out = vec![g];
        let mut k = 0;
        while let Some(x) = out.get(k).copied() {
            out.extend(all.under(x).iter().copied().filter(|y| !out.contains(y)).collect::<Vec<_>>());
            k += 1;
        }
        out.reverse();
        out
    }

    /// Delete an idle with all under it: only what is of the active plugin itself.
    pub fn idle_delete(&mut self, g: GlobalId) -> Result<()> {
        let all = self.idles();
        let branch = self.idle_branch(g);
        self.own_only(&branch)?;
        let parent = all.nodes.get(&g).and_then(|n| n.parent);
        let left: Vec<GlobalId> = all.siblings(g).iter().copied().filter(|x| *x != g).collect();
        self.placing(pick("Delete Animation", "Удаление анимации"), |s| {
            if parent.is_some() {
                s.idle_order(&all, parent, &left)?;
            }
            branch.iter().try_for_each(|x| s.delete(*x).map(drop))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Active, OpenOptions};

    #[test]
    fn idles_come_go_and_move() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-idles-test.esp".into()) }).unwrap();
        let was = s.idles();
        let same = |s: &mut Session| {
            let now = s.idles();
            assert_eq!(now.children.len(), was.children.len());
            assert!(now.children.iter().all(|(k, v)| was.children[k] == *v));
        };
        // Two parents of one file, the smallest of their numbers for the same run every time.
        let mut parents: Vec<GlobalId> = was.nodes.keys().copied().filter(|g| was.under(*g).len() > 3).collect();
        parents.sort();
        let a = parents[0];
        let b = *parents[1..].iter().find(|g| was.file(**g) == was.file(a) && !s.idle_branch(**g).contains(&a) && !s.idle_branch(a).contains(g)).unwrap();
        let file = was.file(a).to_string();
        let (x, y) = (was.under(a).to_vec(), was.under(b).to_vec());

        let first = s.idle_add("TestFirst", &file, IdlePlace::First(a)).unwrap();
        let next = s.idle_duplicate(x[1]).unwrap();
        assert!(s.editor_id(next).starts_with(&s.editor_id(x[1])[..3]) && s.editor_id(next) != s.editor_id(x[1]));
        assert_eq!(s.idles().under(a), [&[first, x[0], next], &x[1..]].concat());
        // The copy differs only in its name and place.
        let bytes = |s: &Session, g, k| s.open_form(g).unwrap().bytes(k);
        assert_eq!([b"DATA", b"DNAM", b"ENAM"].map(|k| bytes(&s, next, k)), [b"DATA", b"DNAM", b"ENAM"].map(|k| bytes(&s, x[1], k)));

        s.idle_move(x[2], IdlePlace::Before(y[1])).unwrap();
        s.idle_move(first, IdlePlace::Last(b)).unwrap();
        let now = s.idles();
        assert_eq!(now.under(a), [&[x[0], next, x[1]], &x[3..]].concat());
        assert_eq!(now.under(b), [&[y[0], x[2]], &y[1..], &[first]].concat());
        assert_eq!(now.nodes[&x[3]].previous, Some(x[1]));

        // What the CK does not let be.
        assert!(s.idle_move(a, IdlePlace::Last(a)).is_err());
        assert!(s.idle_move(a, IdlePlace::After(x[0])).is_err());
        assert!(s.idle_move(a, IdlePlace::Loose).is_err());
        let other_file = was.nodes.keys().copied().filter(|g| was.nodes[g].parent.is_some() && was.file(*g) != file).min().unwrap();
        assert!(s.idle_move(first, IdlePlace::Last(other_file)).is_err());
        assert!(s.idle_duplicate(was.children.iter().find(|(k, _)| !k.1.is_empty() && k.0.is_some()).unwrap().1[0]).is_err());
        let root = was.children.iter().filter(|(k, _)| k.1.eq_ignore_ascii_case(&file) && k.0.is_some()).map(|(k, v)| (k.0.unwrap(), v[0])).min().unwrap();
        assert!(s.idle_move(first, IdlePlace::Root(root.0)).is_err());
        assert!(s.idle_move(first, IdlePlace::After(root.1)).is_err());
        assert!(s.idle_delete(x[0]).is_err());

        s.idle_move(first, IdlePlace::Loose).unwrap();
        assert_eq!(s.idles().nodes[&first].parent, None);
        assert_eq!(s.idles().under(b).last(), y.last());
        s.idle_move(next, IdlePlace::Last(b)).unwrap();
        let deep = s.idle_add("TestDeep", &file, IdlePlace::First(next)).unwrap();
        assert_eq!(s.idle_branch(next), [deep, next]);
        let twin = s.idle_paste(next, first).err();
        assert!(twin.is_some(), "nothing lies under a loose idle");
        let twin = s.idle_paste(next, y[0]).unwrap();
        let all = s.idles();
        assert_eq!((all.under(y[0]).last(), all.under(twin).len()), (Some(&twin), 1));
        assert_ne!(all.under(twin)[0], deep);
        s.idle_delete(next).unwrap();
        assert!(!s.idles().nodes.contains_key(&deep));
        while s.undo().unwrap().is_some() {}
        same(&mut s);
    }
}
