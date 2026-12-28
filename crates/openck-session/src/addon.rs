//! Addon nodes: whose index is taken, and whether a model is a master particle system (docs/ck/form-windows.md).

use openck_esp::Sig;
use openck_mesh::nif::Nif;
use openck_plugins::GlobalId;

use crate::Session;
use crate::folders::{find, u32_at};

/// What the CK asks about when the window of an addon node is closed with OK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddonIndex {
    Free,
    /// By the list of the game.
    Reserved,
    /// By another addon node.
    Used(GlobalId),
}

/// The indexes in the text of `SkyrimReservedAddOnIndexes.txt`: a number or a range in a line, `#` begins a comment.
/// Without anything in it they are 0–90 and 100.
pub fn reserved_indexes(text: &str) -> Vec<i32> {
    let mut out = Vec::new();
    for l in text.lines() {
        let l = l.split('#').next().unwrap_or("").trim();
        let number = |t: &str| t.trim().parse::<i32>().ok();
        match l.split_once('-') {
            Some((a, b)) => out.extend(number(a).zip(number(b)).filter(|(a, b)| a < b && b - a < 1 << 16).into_iter().flat_map(|(a, b)| a..=b)),
            None => out.extend(number(l)),
        }
    }
    if out.is_empty() {
        out.extend((0..=90).chain([100]));
    }
    out
}

impl Session {
    /// Whether another addon node may take the index. `form` is the one that is asked for.
    pub fn addon_index(&mut self, form: GlobalId, index: i32) -> AddonIndex {
        const FILE: &str = "SkyrimReservedAddOnIndexes.txt";
        let text = [self.game.join(FILE), self.game.join("Data").join(FILE)].iter().find_map(|p| std::fs::read_to_string(p).ok());
        if reserved_indexes(&text.unwrap_or_default()).contains(&index) {
            return AddonIndex::Reserved;
        }
        if index == -1 {
            return AddonIndex::Free;
        }
        let all = self.forms_of(Sig(*b"ADDN"));
        let of = |g: GlobalId| u32_at(&find(&self.shown_fields(g)?.1, b"DATA")?.data, 0);
        all.into_iter().find(|g| *g != form && of(*g) == Some(index as u32)).map_or(AddonIndex::Free, AddonIndex::Used)
    }

    /// Whether the root of a model is a master particle system: such an addon node has a cap of particles.
    pub fn is_master_particles(&self, model: &str) -> bool {
        let path = crate::ModelRef::file(model).path;
        let nif = self.fs.read(&path).ok().flatten().and_then(|b| Nif::parse(&b).ok());
        nif.is_some_and(|n| n.roots.first().and_then(|r| n.blocks.get(usize::try_from(*r).ok()?)).is_some_and(|b| b.type_name == "BSMasterParticleSystem"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_of_reserved() {
        assert_eq!(reserved_indexes("# ours\r\n5 # one\r\n 7 - 9\r\n12-3\r\nx\r\n"), [5, 7, 8, 9]);
        let all = reserved_indexes("");
        assert_eq!((all.len(), all[90], all[91]), (92, 90, 100));
    }

    /// In the game the flag of a cap is on just where the model is a master particle system.
    #[test]
    fn caps_of_the_game() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&crate::OpenOptions { game, plugins: vec!["Skyrim.esm".into()], active: crate::Active::New("OpenCK-addon.esp".into()) }).unwrap();
        let (mut same, mut other) = (0, Vec::new());
        for g in s.forms_of(Sig(*b"ADDN")) {
            let f = s.open_form(g).unwrap();
            let flag = f.bytes(b"DNAM").is_some_and(|b| b[2] & 1 != 0);
            let model = f.path(b"MODL").map_or(String::new(), |p| s.form_text(&f, &p));
            if s.is_master_particles(&model) == flag { same += 1 } else { other.push((model, flag)) }
        }
        eprintln!("{same}, иначе {other:?}");
        assert!(same > 20 && other.len() * 10 < same, "{other:?}");
    }
}
