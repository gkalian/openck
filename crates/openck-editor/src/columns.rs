//! Columns that many tables of the CK have (docs/ck/list-columns.md): the number of the row, the type and the FormID of
//! the form in the first column of the list. The hidden columns of the CK (4 points wide) are left out.

use openck_esp::Sig;
use openck_model::Value;
use openck_plugins::GlobalId;
use openck_session::{Form, Session};

use crate::i18n::tl;
use crate::layout::{self, Show};
use crate::list_box::Col;

pub const fn left(title: &'static str, share: f32) -> Col {
    Col { title, share, center: false }
}

pub const fn mid(title: &'static str, share: f32) -> Col {
    Col { title, share, center: true }
}

pub const INDEX: Show = Show::With(index);
pub const TYPE: Show = Show::With(kind);
/// The same in four letters.
pub const LETTERS: Show = Show::With(letters);

fn index(_: &Session, _: &Form, _: &[u16], i: usize) -> String {
    i.to_string()
}

/// The column Type of a table of footsteps is their tag, of music tracks their kind; of animations it is the event.
pub fn own_type(s: &Session, g: GlobalId) -> String {
    let Ok(form) = s.open_form(g) else { return String::new() };
    let sig = match &form.sig.0 {
        b"MUST" => b"CNAM",
        b"IDLE" => b"ENAM",
        _ => b"ANAM",
    };
    let Some(path) = form.path(sig).filter(|p| form.value.get_path(p).is_some()) else { return String::new() };
    if sig != b"CNAM" {
        return s.form_text(&form, &path);
    }
    match form.value.get_path(&path).and_then(|v| if let Value::Int(x) = v { Some(*x) } else { None }) {
        Some(0x23F6_78C3) => tl("Palette"),
        Some(0x6ED7_E048) => tl("Single Track"),
        Some(0xA1A9_C4D5) => tl("Silent Track"),
        _ => "",
    }
    .to_string()
}

/// The name of a type in the Object Window, or its four letters.
pub fn type_name(sig: Sig) -> String {
    crate::categories::place(sig).map_or_else(|| sig.to_string(), |p| tl(p.1).to_string())
}

fn letters(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let g = layout::number(form, at, i, (0, "", "")).filter(|x| *x != 0);
    g.and_then(|x| s.sig_of(GlobalId(x as u32))).map_or(String::new(), |t| t.to_string())
}

fn kind(s: &Session, form: &Form, at: &[u16], i: usize) -> String {
    let g = layout::number(form, at, i, (0, "", "")).filter(|x| *x != 0);
    g.and_then(|x| s.sig_of(GlobalId(x as u32))).map_or(String::new(), type_name)
}
