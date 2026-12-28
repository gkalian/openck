//! Operations on plugin forms, docs/formats/forms.md. Everything goes through `openck-history`: an operation is one
//! step,
//! an error rolls it back entirely.
//!
//! The set `set` is what is visible around (masters, form numbers); a separate `plugin` is edited: the working copy of
//! `set.plugins[p]`, as in `openck-world` and `openck-land`.

mod ck_new;
mod create;
mod delete;
mod edid;
mod masters;
mod overrides;
pub mod replace;
pub mod upgrade;

pub use create::{Place, create, default_record, duplicate, duplicate_topic};
pub use delete::{Deleted, delete};
pub use edid::{Names, check_edid, set_edid, next_edid, require_free, unique_edid};
pub use masters::{add_master, remove_unused_masters, set_form_id};
pub use overrides::{NewString, override_form, parent};

use openck_esp::{Field, FormId, Plugin, Record, Sig};
use openck_history::History;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    History(#[from] openck_history::Error),
    #[error(transparent)]
    Model(#[from] openck_model::Error),
    #[error(transparent)]
    World(#[from] openck_world::Error),
    #[error(transparent)]
    Esl(#[from] openck_ops::esl::Error),
    #[error("тип {0} не создаётся")]
    Type(Sig),
    #[error("тип {0} так не размещается")]
    BadPlace(Sig),
    #[error("свободных номеров форм в плагине нет")]
    NoIds,
    #[error("формы {0} в плагине нет")]
    NotFound(FormId),
    #[error("форма {0} не из этого плагина")]
    NotOwn(FormId),
    #[error("номер {0} занят или вне диапазона плагина")]
    BadFormId(FormId),
    #[error("editor ID «{0}»: {1}")]
    Edid(String, &'static str),
    #[error("файл «{0}» мастером сделать нельзя: {1}")]
    Master(String, &'static str),
    #[error("{sig} {id}: подзапись {sub} не разобрана по схеме — операция испортила бы её")]
    Raw { sig: Sig, id: FormId, sub: Sig },
    #[error("{0} {1}: {2}")]
    Upgrade(Sig, FormId, String),
    #[error("регулярное выражение не поддержано: {0}")]
    Query(String),
}

pub type Result<T> = std::result::Result<T, Error>;

const EDID: Sig = Sig(*b"EDID");

/// Run `f` as one history step. An error returns the plugin as it was. If a step is already open outside, `f` joins
/// it, and rolling back is up to whoever opened it.
fn step<T>(
    plugin: &mut Plugin,
    h: &mut History,
    label: &str,
    f: impl FnOnce(&mut Plugin, &mut History) -> Result<T>,
) -> Result<T> {
    let nested = h.is_open();
    h.begin(label);
    match f(plugin, h) {
        Ok(x) => {
            if !nested {
                h.commit();
            }
            Ok(x)
        }
        Err(e) => {
            if !nested {
                h.rollback(plugin);
            }
            Err(e)
        }
    }
}

fn find_field<'a>(f: &'a [Field], sig: &[u8; 4]) -> Option<&'a Field> {
    f.iter().find(|x| x.sig.0 == *sig)
}

fn edid_of(r: &Record) -> String {
    let f = r.fields().unwrap_or_default();
    let d = find_field(&f, b"EDID").map(|f| f.data.clone()).unwrap_or_default();
    String::from_utf8_lossy(d.split(|c| *c == 0).next().unwrap_or(&[])).into_owned()
}

#[cfg(test)]
mod tests;
