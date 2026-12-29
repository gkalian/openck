//! Scenes of a quest: new ones, deleting, the topics of their actions.

use openck_lang::{pick, tr};
use openck_model::{Item, Value, sub_def};
use openck_plugins::GlobalId;

use crate::batch::set;
use crate::edit::lstring_mut;
use crate::{Result, Session, other};

/// The subtype of the topics of scenes.
const SCENE: u16 = 14;

impl Session {
    pub fn scene_add(&mut self, quest: GlobalId, edid: &str) -> Result<GlobalId> {
        self.placing(&tr!("New Scene {edid}", "Новая сцена {edid}"), |s| {
            let g = s.talk_form(b"SCEN", edid)?;
            let mut f = s.open_form(g)?;
            for zero in [b"FNAM", b"INAM"] {
                set(&mut f, zero, Some(&[0; 4]))?;
            }
            set(&mut f, b"PNAM", Some(&quest.0.to_le_bytes()))?;
            // Nothing is set for all actors.
            set(&mut f, b"VNAM", Some(&[3, 0, 0, 0].repeat(4)))?;
            s.apply_items(&f)?;
            Ok(g)
        })
    }

    /// Only a scene of the active plugin itself. The topics of its actions stay.
    pub fn scene_delete(&mut self, scene: GlobalId) -> Result<()> {
        self.own_only(&[scene])?;
        self.placing(pick("Delete Scene", "Удаление сцены"), |s| s.delete(scene).map(drop))
    }

    pub(crate) fn own_only(&self, all: &[GlobalId]) -> Result<()> {
        match all.iter().find(|g| self.set.chain(**g) != [self.active]) {
            Some(g) => other(tr!("{} is in a master: only what the active plugin created can be deleted",
                "{} лежит в мастере: удалить можно только созданное в активном плагине", self.describe(*g))),
            None => Ok(()),
        }
    }

    /// The topic of an action of dialogue: a new one, for a copied action with copies of the infos. It has no editor ID,
    /// as all topics of scenes.
    pub fn scene_topic(&mut self, quest: GlobalId, from: Option<GlobalId>) -> Result<GlobalId> {
        self.placing(pick("New Scene Topic", "Новая тема сцены"), |s| {
            let infos = from.map(|t| s.infos_of(t)).unwrap_or_default();
            let t = s.talk_topic(quest, None, "", SCENE, 2)?;
            let mut last = None;
            for i in infos {
                let new = s.info_after(t, last)?;
                s.copy_into(i, new, &[b"PNAM"])?;
                last = Some(new);
            }
            Ok(t)
        })
    }

    /// Give a new form what another one has, except its editor ID and the subrecords `keep`.
    pub(crate) fn copy_into(&mut self, from: GlobalId, to: GlobalId, keep: &[&[u8; 4]]) -> Result<()> {
        let old = self.open_form(from)?;
        let mut new = self.open_form(to)?;
        let kept: Vec<_> = keep.iter().copied().chain([b"EDID"]).map(|k| (k, new.bytes(k))).collect();
        new.value = old.value;
        // The numbers of localized strings are of the plugin the form was in.
        for it in &mut new.value.items {
            if let Item::Sub { path, value } = it
                && let Some(sd) = sub_def(new.value.def, path)
                && let Some(value) = lstring_mut(&sd.value, value)
                && let Value::LStringId(id) = *value
            {
                let text = self.strings.get(old.source).and_then(|x| x.as_ref()?.lookup(old.sig.0, sd.sig, id));
                *value = Value::Str(text.unwrap_or_default().to_vec());
            }
        }
        for (k, b) in kept {
            if b != new.bytes(k) {
                set(&mut new, k, b.as_deref())?;
            }
        }
        self.apply_items(&new)
    }
}

#[cfg(test)]
mod tests {
    use openck_esp::Sig;

    use super::*;
    use crate::{Active, OpenOptions};

    #[test]
    fn scenes_come_and_go() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-scene-test.esp".into()) }).unwrap();
        let old = s.forms_of(Sig(*b"SCEN"))[0];
        let quest = s.open_form(old).unwrap().link(b"PNAM").unwrap();
        let was = s.scenes_of(quest);
        let g = s.scene_add(quest, "TestScene").unwrap();
        assert!(s.scene_add(quest, "TestScene").is_err());
        assert_eq!(s.scenes_of(quest).len(), was.len() + 1);
        assert_eq!(s.open_form(g).unwrap().link(b"PNAM"), Some(quest));
        assert!(s.scene_delete(old).is_err());
        s.scene_delete(g).unwrap();
        assert_eq!(s.scenes_of(quest), was);
        s.undo().unwrap();
        s.undo().unwrap();
        assert_eq!(s.scenes_of(quest), was);

        // A topic of scenes with several infos: the copies say the same in the same order.
        let topics: Vec<GlobalId> = s.forms_of(Sig(*b"DIAL")).into_iter().filter(|t| s.open_form(*t).unwrap().bytes(b"SNAM").is_some_and(|b| b[..] == *b"SCEN")).collect();
        let (from, texts) = s.lines_of(&topics).into_iter().find(|x| (3..6).contains(&x.1.len())).unwrap();
        assert!(texts.iter().all(|t| !t.is_empty()));
        let to = s.scene_topic(quest, Some(from)).unwrap();
        assert_eq!(s.open_form(to).unwrap().bytes(b"EDID"), None);
        let (a, b) = (s.infos_of(from), s.infos_of(to));
        assert_eq!((a.len(), s.lines_of(&[to])[0].1.clone()), (b.len(), texts));
        for (a, b) in a.iter().zip(&b) {
            let (a, b) = (s.talk_info(*a), s.talk_info(*b));
            assert_eq!((a.text, a.conditions), (b.text, b.conditions));
        }
        s.undo().unwrap();
        assert!(s.set.winner(to).is_none());
    }
}
