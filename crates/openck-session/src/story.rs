//! Editing the Story Manager tree (docs/ck/story-manager.md): new nodes, their order and parents.

use openck_dialogue::quest::story::StoryManager;
use openck_edit::forms::{Names, Place, create};
use openck_esp::Sig;
use openck_lang::{pick, tr};
use openck_model::defs::{IntFormat, MemberDef, ValueDef};
use openck_plugins::GlobalId;

use crate::batch::set;
use crate::{Error, Result, Session, other};

/// Events of the game: the code in `ENAM` and the name.
pub fn story_events() -> Vec<([u8; 4], &'static str)> {
    let Some(def) = openck_model::defs::record(*b"SMEN") else { return Vec::new() };
    let names = def.members.iter().find_map(|m| match m {
        MemberDef::Sub(s) if s.sig == *b"ENAM" => match &s.value {
            ValueDef::Int(i) => match i.format {
                IntFormat::Enum(e) => Some(e.names),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    });
    names.unwrap_or(&[]).iter().map(|&(k, n)| ((k as u32).to_le_bytes(), n)).collect()
}

fn raw(g: Option<GlobalId>) -> [u8; 4] {
    g.map_or(0, |g| g.0).to_le_bytes()
}

impl Session {
    pub fn story(&self) -> Result<StoryManager> {
        StoryManager::build(&self.set).map_err(|e| Error::Other(e.to_string()))
    }

    /// Bring the children of `parent` into the order `want`. Only nodes with another neighbour before them are written;
    /// where several plugins hang on one node that may not be enough, then all of them are.
    fn story_order(&mut self, parent: GlobalId, was: &[GlobalId], want: &[GlobalId]) -> Result<()> {
        let before = |l: &[GlobalId], g: GlobalId| l.iter().position(|x| *x == g).map(|i| i.checked_sub(1).map(|i| l[i]));
        for all in [false, true] {
            for (i, &g) in want.iter().enumerate() {
                let prev = i.checked_sub(1).map(|i| want[i]);
                if !all && before(was, g) == Some(prev) {
                    continue;
                }
                let mut f = self.open_form(g)?;
                if f.link(b"PNAM") == Some(parent) && f.link(b"SNAM") == prev {
                    continue;
                }
                set(&mut f, b"PNAM", Some(&raw(Some(parent))))?;
                set(&mut f, b"SNAM", Some(&raw(prev)))?;
                self.apply_items(&f)?;
            }
            if self.story()?.nodes.get(&parent).is_some_and(|n| n.children == want) {
                return Ok(());
            }
        }
        other(pick("the order of the nodes did not match", "порядок узлов не сошёлся"))
    }

    fn story_children(&self, parent: GlobalId) -> Result<Vec<GlobalId>> {
        match self.story()?.nodes.get(&parent) {
            Some(n) if n.sig.0 != *b"SMQN" => Ok(n.children.clone()),
            Some(_) => other(pick("a quest node has no nested nodes", "у узла квестов не бывает вложенных узлов")),
            None => other(tr!("no node {parent}", "узла {parent} нет")),
        }
    }

    /// A new node of type `sig` as the last child of `parent`; an event node takes the event.
    pub fn story_add(&mut self, parent: GlobalId, sig: &[u8; 4], edid: &str, event: Option<[u8; 4]>) -> Result<GlobalId> {
        openck_edit::forms::check_edid(edid)?;
        let was = self.story_children(parent)?;
        self.placing(&tr!("New Node {edid}", "Новый узел {edid}"), |s| {
            let p = s.active;
            let names = Names::build(&s.set, p);
            let id = create(&names, &mut s.set.plugins[p].plugin, &mut s.history, Sig(*sig), edid, Place::Top);
            s.set.reindex(p)?;
            let g = s.set.to_global(p, id?);
            let mut f = s.open_form(g)?;
            set(&mut f, b"PNAM", Some(&raw(Some(parent))))?;
            set(&mut f, b"SNAM", Some(&raw(was.last().copied())))?;
            for zero in [b"CITC", b"DNAM", b"XNAM"] {
                set(&mut f, zero, Some(&[0; 4]))?;
            }
            match sig {
                b"SMQN" => set(&mut f, b"QNAM", Some(&[0; 4]))?,
                b"SMEN" => set(&mut f, b"ENAM", Some(&event.unwrap_or_default()))?,
                _ => {}
            }
            s.apply_items(&f)?;
            Ok(g)
        })
    }

    /// Put a node among the children of `parent` at place `at`, counted without the node itself.
    pub fn story_move(&mut self, node: GlobalId, parent: GlobalId, at: usize) -> Result<()> {
        let sm = self.story()?;
        let mut up = Some(parent);
        for _ in 0..=sm.nodes.len() {
            if up == Some(node) {
                return other(pick("a node cannot lie inside itself", "узел не может лежать сам в себе"));
            }
            up = up.and_then(|g| sm.nodes.get(&g)?.parent);
        }
        let was = self.story_children(parent)?;
        let mut want: Vec<GlobalId> = was.iter().copied().filter(|g| *g != node).collect();
        want.insert(at.min(want.len()), node);
        let Some(old) = sm.nodes.get(&node).map(|n| n.parent) else { return other(tr!("no node {node}",
            "узла {node} нет")) };
        self.placing(pick("Move Node", "Перенос узла"), |s| {
            s.story_order(parent, &was, &want)?;
            if let Some(o) = old.filter(|o| *o != parent) {
                // The one after it hangs on the node before now.
                let was = &sm.nodes[&o].children;
                let want: Vec<GlobalId> = was.iter().copied().filter(|g| *g != node).collect();
                s.story_order(o, was, &want)?;
            }
            Ok(())
        })
    }

    /// Delete a node of the active plugin, with what lies in it if all of that is its own too.
    pub fn story_delete(&mut self, node: GlobalId) -> Result<()> {
        let sm = self.story()?;
        let mut all = vec![node];
        let mut k = 0;
        while let Some(n) = all.get(k).and_then(|g| sm.nodes.get(g)) {
            all.extend(n.children.iter().copied().filter(|g| !all.contains(g)).collect::<Vec<_>>());
            k += 1;
        }
        if let Some(g) = all.iter().find(|g| self.set.chain(**g) != [self.active]) {
            return other(tr!("{} is in a master: its nodes cannot be deleted",
                "{} лежит в мастере: его узлы не удаляются", self.describe(*g)));
        }
        let parent = sm.nodes.get(&node).and_then(|n| n.parent);
        self.placing(pick("Delete Node", "Удаление узла"), |s| {
            if let Some(o) = parent.and_then(|o| Some((o, sm.nodes.get(&o)?))) {
                let want: Vec<GlobalId> = o.1.children.iter().copied().filter(|g| *g != node).collect();
                // While the node is still there: the others only step over it.
                for (i, g) in want.iter().enumerate() {
                    if sm.nodes[g].previous == Some(node) {
                        let mut f = s.open_form(*g)?;
                        set(&mut f, b"SNAM", Some(&raw(i.checked_sub(1).map(|i| want[i]))))?;
                        s.apply_items(&f)?;
                    }
                }
            }
            for g in all.iter().rev() {
                s.delete(*g)?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Active, OpenOptions};

    #[test]
    fn story_tree() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-story-test.esp".into()),
        })
        .unwrap();
        assert!(story_events().iter().any(|e| e.0 == *b"KILL"));
        let was = s.story().unwrap();
        assert_eq!(was.roots.len(), 1);
        let order = |s: &Session| -> Vec<(GlobalId, Vec<GlobalId>)> {
            s.story().unwrap().nodes.iter().map(|(g, n)| (*g, n.children.clone())).collect()
        };
        let first = order(&s);
        // An event with several nodes, and another one.
        let mut events: Vec<_> = was.nodes.iter().filter(|(_, n)| n.event.is_some() && n.children.len() > 3).map(|(g, _)| *g).collect();
        let (b, a) = (events.pop().unwrap(), events.pop().unwrap());
        let kids = was.nodes[&a].children.clone();

        let branch = s.story_add(a, b"SMBN", "TestBranch", None).unwrap();
        let quests = s.story_add(branch, b"SMQN", "TestQuests", None).unwrap();
        assert!(s.story_add(quests, b"SMQN", "TestUnder", None).is_err());
        let sm = s.story().unwrap();
        assert_eq!(sm.nodes[&a].children, [&kids[..], &[branch]].concat());
        assert_eq!(sm.nodes[&branch].children, [quests]);
        assert_eq!(sm.problems, was.problems);

        s.story_move(branch, a, 0).unwrap();
        assert_eq!(s.story().unwrap().nodes[&a].children, [&[branch], &kids[..]].concat());
        // Only the new nodes and the one that was first are in the plugin.
        let own = |s: &Session| s.story().unwrap().nodes.values().filter(|n| n.plugin == s.active).count();
        assert_eq!(own(&s), 3);
        s.story_move(kids[1], b, 1).unwrap();
        let sm = s.story().unwrap();
        assert_eq!(sm.nodes[&b].children[1], kids[1]);
        assert!(!sm.nodes[&a].children.contains(&kids[1]));
        assert!(s.story_move(a, branch, 0).is_err());
        assert!(s.story_delete(kids[1]).is_err());
        s.story_delete(branch).unwrap();
        let sm = s.story().unwrap();
        assert!(!sm.nodes.contains_key(&branch) && !sm.nodes.contains_key(&quests));
        assert_eq!(sm.nodes[&a].children, [&kids[..1], &kids[2..]].concat());
        for _ in 0..5 {
            s.undo().unwrap();
        }
        assert_eq!(order(&s), first);
    }
}
