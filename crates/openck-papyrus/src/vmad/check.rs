//! VMAD checks: that the scripts exist in Data, forms in properties exist, fragments agree with the flags.

use std::collections::HashSet;

use openck_conditions::Names;
use openck_esp::Sig;
use openck_lang::{pick, tr};

use crate::vmad::*;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Problem {
    /// No `Scripts\<name>.pex` (neither loose nor in archives). Removed scripts are not checked.
    #[error("{}", tr!("no script {_0}.pex", "нет скрипта {_0}.pex"))]
    MissingScript(String),
    /// No compiled fragment script.
    #[error("{}", tr!("no fragment script {_0}.pex", "нет скрипта фрагментов {_0}.pex"))]
    MissingFragmentScript(String),
    /// The form from the property is neither in the plugin nor in the masters.
    #[error("{}", tr!("{script}.{property}: no form {id:08X}", "{script}.{property}: нет формы {id:08X}"))]
    MissingForm {
        script: String,
        property: String,
        id: u32,
    },
    /// The object has an alias set, but the form is not a quest.
    #[error("{}", tr!("{script}.{property}: an alias of form {id:08X} of type {sig}, QUST is expected",
        "{script}.{property}: алиас у формы {id:08X} типа {sig}, ждём QUST"))]
    AliasNotQuest {
        script: String,
        property: String,
        id: u32,
        sig: Sig,
    },
    /// The number of set event flags differs from the number of fragments: this happens only after an edit.
    /// It can be written, but such bytes cannot be read back.
    #[error("{}", tr!("{flags} event flags, {fragments} fragments", "флагов событий {flags}, фрагментов {fragments}"))]
    FragmentCount { flags: usize, fragments: usize },
    /// The script is attached twice (names case-insensitive).
    #[error("{}", tr!("script {_0} is attached twice", "скрипт {_0} подключён дважды"))]
    DuplicateScript(String),
    #[error("{}", tr!("{script}.{property}: the property is there twice", "{script}.{property}: свойство дважды"))]
    DuplicateProperty { script: String, property: String },
    /// The property is neither in the script nor in its parents ([`crate::vmad::check_properties`]).
    #[error("{}", tr!("{script}.{property}: the script has no such property",
        "{script}.{property}: в скрипте нет такого свойства"))]
    UnknownProperty { script: String, property: String },
    /// The value type is not the one declared in the script.
    #[error("{}", tr!("{script}.{property}: {declared} in the script, {stored} in the record",
        "{script}.{property}: в скрипте {declared}, в записи {stored}"))]
    PropertyType {
        script: String,
        property: String,
        declared: String,
        stored: String,
    },
    /// An alias in a property of a non-alias type, or a form in a property of an alias type.
    #[error("{}", tr!("{script}.{property}: the type is {declared}, but the record has {}",
        "{script}.{property}: тип {declared}, а в записи {}", if *alias { pick("an alias", "алиас") } else { pick("a form", "форма") }))]
    AliasType {
        script: String,
        property: String,
        declared: String,
        alias: bool,
    },
    /// A form of a type other than the declared one (by the record's native Papyrus type).
    #[error("{}", tr!("{script}.{property}: the type is {declared}, but form {id:08X} is {sig}",
        "{script}.{property}: тип {declared}, а форма {id:08X} — {sig}"))]
    FormType {
        script: String,
        property: String,
        declared: String,
        id: u32,
        sig: Sig,
    },
    /// Bytes remain after what was parsed.
    #[error("{}", tr!("{_0} extra bytes at the end", "{_0} лишних байт в конце"))]
    Tail(usize),
}

const QUST: Sig = Sig(*b"QUST");

/// Check VMAD. `script_exists` tells whether a compiled script with this name exists (usually
/// `|n| fs.exists(&pex_path(n))`). Forms are checked only if `names` knows the record types.
pub fn check(v: &Vmad, names: &dyn Names, script_exists: &dyn Fn(&str) -> bool) -> Vec<Problem> {
    let mut out = Vec::new();
    let scripts = |list: &[Script], out: &mut Vec<Problem>| {
        let mut seen = HashSet::new();
        for s in list {
            let name = show(&s.name);
            if !seen.insert(name.to_ascii_lowercase()) {
                out.push(Problem::DuplicateScript(name.clone()));
            }
            if !s.is_removed() && !script_exists(&name) {
                out.push(Problem::MissingScript(name.clone()));
            }
            let mut props = HashSet::new();
            for p in &s.properties {
                let property = show(&p.name);
                if !props.insert(property.to_ascii_lowercase()) {
                    out.push(Problem::DuplicateProperty {
                        script: name.clone(),
                        property: property.clone(),
                    });
                }
                if !names.knows_types() {
                    continue;
                }
                for o in p.value.objects() {
                    if o.form == 0 {
                        continue;
                    }
                    match names.sig(o.form) {
                        None => out.push(Problem::MissingForm {
                            script: name.clone(),
                            property: property.clone(),
                            id: o.form,
                        }),
                        Some(sig) if o.is_alias() && sig != QUST => {
                            out.push(Problem::AliasNotQuest {
                                script: name.clone(),
                                property: property.clone(),
                                id: o.form,
                                sig,
                            })
                        }
                        Some(_) => {}
                    }
                }
            }
        }
    };
    scripts(&v.scripts, &mut out);
    if let Some(f) = &v.fragments {
        let events = match f {
            Fragments::Info(e) | Fragments::Pack(e) => Some(e),
            Fragments::Scene(s) => Some(&s.events),
            _ => None,
        };
        if let Some(e) = events {
            let bits = codec::event_bits(f);
            let flags = (e.flags as u32 & ((1 << bits) - 1)).count_ones() as usize;
            if flags != e.fragments.len() {
                out.push(Problem::FragmentCount {
                    flags,
                    fragments: e.fragments.len(),
                });
            }
        }
        let file = show(f.file());
        let has_functions = !f.functions().is_empty();
        if !file.is_empty() && has_functions && !script_exists(&file) {
            out.push(Problem::MissingFragmentScript(file.clone()));
        }
        let mut other = HashSet::new();
        for (s, _) in f.functions() {
            let s = show(s);
            if !s.is_empty()
                && !s.eq_ignore_ascii_case(&file)
                && other.insert(s.clone())
                && !script_exists(&s)
            {
                out.push(Problem::MissingFragmentScript(s));
            }
        }
        if let Fragments::Quest(q) = f {
            for a in q.aliases.iter().flatten() {
                scripts(&a.scripts, &mut out);
            }
        }
    }
    if !v.tail.is_empty() {
        out.push(Problem::Tail(v.tail.len()));
    }
    out
}
