//! Packages in the window of a form (docs/ck/form-windows.md#пакет): the inputs and the procedure tree as
//! [`openck_logic`] has them, the template and the sync with it.

use openck_esp::{Field, FormId, Record, RecordHeader, Sig};
use openck_lang::{pick, tr};
use openck_logic::package::Package;
use openck_model::{Options, decode_with};
use openck_plugins::GlobalId;

use crate::{Error, Form, Result, Session, other};

fn note<T>(r: openck_logic::Result<T>) -> Result<T> {
    r.map_err(|e| Error::Other(e.to_string()))
}

/// The type of a package in `PKDT`.
const PACKAGE: u8 = 18;
const TEMPLATE: u8 = 19;

fn set_kind(head: &mut [Field], kind: u8) {
    if let Some(f) = head.iter_mut().find(|f| f.sig.0 == *b"PKDT" && f.data.len() > 4) {
        let mut b = f.data.to_vec();
        b[4] = kind;
        f.data = b.into();
    }
}

impl Form {
    /// The package in the form; its FormIDs are global.
    pub fn package(&self) -> Result<Package> {
        note(Package::read(&self.value.fields()?))
    }

    pub fn set_package(&mut self, p: &Package) -> Result<()> {
        let mut head = RecordHeader::new(self.sig, FormId(0));
        head.form_version = self.value.ctx.form_version;
        let rec = Record::new(head, p.encode());
        self.value = decode_with(&rec, self.value.def, &Options { localized: self.value.ctx.localized, lookup: None })?;
        Ok(())
    }
}

impl Session {
    /// The template of a package; `None` if it is a template itself.
    pub fn template(&self, p: &Package) -> Result<Option<Package>> {
        match p.template.0 {
            0 => Ok(None),
            t => self.open_form(GlobalId(t))?.package().map(Some),
        }
    }

    /// The packages that are templates.
    pub fn package_templates(&mut self) -> Vec<GlobalId> {
        let all = self.forms_of(Sig(*b"PACK"));
        let is = |g: &GlobalId| {
            let Some(f) = self.set.winner(*g).and_then(|(_, r)| r.fields().ok()) else { return false };
            f.iter().find(|x| x.sig.0 == *b"PKCU").and_then(|x| crate::folders::u32_at(&x.data, 4)) == Some(0)
        };
        all.into_iter().filter(is).collect()
    }

    /// Give the package another template: the inputs are taken from it. With `None` the package becomes a template with
    /// the procedures of the old one and its own values.
    pub fn set_template(&self, form: &mut Form, to: Option<GlobalId>) -> Result<()> {
        let mut p = form.package()?;
        let next = match to {
            Some(g) if g == form.form => return other(pick("a package cannot be its own template",
                "пакет не может быть своим шаблоном")),
            Some(g) => {
                let t = self.open_form(g)?.package()?;
                if !t.is_template() {
                    return other(tr!("{} is not a template", "{} — не шаблон", self.describe(g)));
                }
                // The tree and the names go with the old role.
                let mut own = note(p.tree())?;
                own.branches.clear();
                own.defs.clear();
                set_kind(&mut p.head, PACKAGE);
                Package::from_template(p.head, FormId(g.0), &t, own.encode())
            }
            None => {
                let Some(t) = self.template(&p)? else { return Ok(()) };
                let (mut tree, own) = (note(t.tree())?, note(p.tree())?);
                tree.rest = own.rest;
                p.set_tree(&tree);
                p.template = FormId(0);
                set_kind(&mut p.head, TEMPLATE);
                p
            }
        };
        form.set_package(&next)
    }

    /// Lay the inputs out by the template again, as the CK does on load; numbers of the inputs whose values were lost.
    pub fn sync_template(&self, form: &mut Form) -> Result<Vec<u8>> {
        let mut p = form.package()?;
        let Some(t) = self.template(&p)? else { return Ok(Vec::new()) };
        let lost = p.sync(&t);
        form.set_package(&p)?;
        Ok(lost)
    }

}

/// The edited template with its version one up, if the packages made from it are out of date now: the CK counts it so
/// on OK. `None` if the version stays.
pub(crate) fn next_version(form: &Form) -> Result<Option<Form>> {
    let was = Package::read(&form.original.fields()?);
    let (Ok(mut p), Ok(was)) = (form.package(), was) else { return Ok(None) };
    let kind = form.bytes(b"PKDT").and_then(|b| b.get(4).copied());
    if !p.is_template() || kind != Some(TEMPLATE) || !p.outdates(&was) {
        return Ok(None);
    }
    p.version = p.version.max(was.version + 1);
    let mut next = form.clone();
    next.set_package(&p)?;
    Ok(Some(next))
}

#[cfg(test)]
mod tests {
    use openck_logic::procedures::{Body, Branch, PROCEDURES};

    use super::*;
    use crate::{Active, OpenOptions};

    #[test]
    fn templates_and_procedures() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let mut s = Session::open(&OpenOptions {
            game: data.parent().unwrap().to_path_buf(),
            plugins: vec!["Update.esm".into()],
            active: Active::New("OpenCK-package-test.esp".into()),
        })
        .unwrap();
        let (mut templates, mut users) = (Vec::new(), Vec::new());
        for g in s.forms_of(Sig(*b"PACK")).into_iter().step_by(3) {
            let f = s.open_form(g).unwrap();
            let p = f.package().unwrap();
            let mut same = f.clone();
            same.set_package(&p).unwrap();
            assert_eq!(same.value.items, f.value.items, "{}", s.describe(g));
            // Some templates have the type of a package, but not the other way round.
            assert!(p.is_template() || f.bytes(b"PKDT").unwrap()[4] == PACKAGE, "{}", s.describe(g));
            if p.is_template() { &mut templates } else { &mut users }.push(g);
        }
        let all = s.package_templates();
        assert!(templates.iter().all(|g| all.contains(g)) && !users.iter().any(|g| all.contains(g)));
        assert!(templates.len() > 40 && users.len() > 1000);

        // Every procedure goes into a template, with inputs of its own and then with the same ones again.
        let g = templates[0];
        for (name, _) in PROCEDURES {
            let mut f = s.open_form(g).unwrap();
            let mut p = f.package().unwrap();
            let mut t = p.tree().unwrap();
            let old = (p.version, p.inputs.len(), t.branches.len());
            let root = (0..t.branches.len()).find(|&i| matches!(t.branches[i].body, Body::Composite { .. })).unwrap();
            let own = p.bind(&mut t, name, false).unwrap();
            let again = p.bind(&mut t, name, true).unwrap();
            let count = p.inputs.len();
            assert_eq!(p.bind(&mut t, name, true).unwrap(), again, "{name}");
            assert_eq!((own.len(), p.inputs.len()), (again.len(), count), "{name}");
            t.add(Some(root), Branch::procedure(name, own.clone())).unwrap();
            p.set_tree(&t);
            // The version goes up only with the inputs, not with the tree.
            let grown = p.inputs.len() > old.1;
            f.set_package(&p).unwrap();
            assert!(s.apply(&f).unwrap());
            let mut f = s.open_form(g).unwrap();
            assert!(f.value.items.iter().all(|i| matches!(i, openck_model::Item::Sub { .. })), "{name}");
            let mut q = f.package().unwrap();
            assert_eq!((q.version, q.count_ok()), (old.0 + u32::from(grown), true));
            let mut t = q.tree().unwrap();
            assert_eq!(t.branches.len(), old.2 + 1);
            // An input that goes leaves the procedure open.
            for id in own.into_iter().filter(|x| *x != 255) {
                q.remove_input(&mut t, id);
            }
            assert_eq!(q.inputs.len(), old.1);
            q.set_tree(&t);
            f.set_package(&q).unwrap();
            // Eat has only what may stay open.
            assert_eq!(s.apply(&f).unwrap(), grown);
            assert_eq!(s.open_form(g).unwrap().package().unwrap().version, old.0 + 2 * u32::from(grown));
            s.undo().unwrap();
            if grown {
                s.undo().unwrap();
            }
        }

        // Another template, and a package that becomes a template.
        let mut f = s.open_form(users[0]).unwrap();
        s.set_template(&mut f, Some(templates[1])).unwrap();
        let (p, t) = (f.package().unwrap(), s.open_form(templates[1]).unwrap().package().unwrap());
        assert_eq!((p.inputs.clone(), p.template.0), (t.inputs.clone(), templates[1].0));
        assert!(s.set_template(&mut f, Some(users[1])).is_err());
        assert!(s.sync_template(&mut f).unwrap().is_empty());
        s.set_template(&mut f, None).unwrap();
        assert_eq!(f.package().unwrap().tree().unwrap().branches, t.tree().unwrap().branches);
        s.set_template(&mut f, Some(templates[1])).unwrap();
        assert_eq!(f.package().unwrap(), p);
        assert!(s.apply(&f).unwrap());
    }
}
