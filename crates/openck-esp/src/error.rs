use crate::Sig;
use openck_lang::tr;

/// A plugin parsing or writing error. `offset` is the offset from the start of the file (or record body).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("unexpected end of data at offset {offset:#x}: {need} bytes needed, {have} left",
        "неожиданный конец данных на смещении {offset:#x}: нужно {need} байт, есть {have}"))]
    UnexpectedEof {
        offset: usize,
        need: usize,
        have: usize,
    },
    #[error("{}", tr!("the file does not start with a TES4 record (found {found})",
        "файл не начинается с записи TES4 (найдено {found})"))]
    NotAPlugin { found: Sig },
    #[error(
        "{}", tr!("the group at offset {offset:#x} declares size {size}, which goes beyond its parent",
            "группа на смещении {offset:#x} заявляет размер {size}, а это выходит за границы родителя")
    )]
    BadGroupSize { offset: usize, size: u32 },
    #[error("{}", tr!("the group at offset {offset:#x} is nested too deep",
        "группа на смещении {offset:#x} вложена глубже допустимого"))]
    TooDeep { offset: usize },
    #[error("{}", tr!("record {sig} {form_id:08X}: cannot unpack the body: {source}",
        "запись {sig} {form_id:08X}: не удалось распаковать тело: {source}"))]
    Decompress {
        sig: Sig,
        form_id: u32,
        #[source]
        source: std::io::Error,
    },
    #[error("{}", tr!("record {sig} {form_id:08X}: {got} bytes unpacked, {expected} declared",
        "запись {sig} {form_id:08X}: распаковано {got} байт, заявлено {expected}"))]
    DecompressedSize {
        sig: Sig,
        form_id: u32,
        expected: u32,
        got: usize,
    },
    #[error("{}", tr!("the subrecord at offset {offset:#x} of the record body: {message}",
        "подзапись на смещении {offset:#x} тела записи: {message}"))]
    BadField {
        offset: usize,
        message: &'static str,
    },
    #[error("{}", tr!("FormID {form_id:08X} is already in the target group", "FormID {form_id:08X} уже есть в целевой группе"))]
    DuplicateForm { form_id: u32 },
    #[error("{}", tr!("no parent record {sig} {form_id:08X}", "нет родительской записи {sig} {form_id:08X}"))]
    ParentNotFound { sig: Sig, form_id: u32 },
    #[error("{}", tr!("record {sig} {form_id:08X} cannot be put here: {message}",
        "запись {sig} {form_id:08X} сюда не кладётся: {message}"))]
    WrongPlace {
        sig: Sig,
        form_id: u32,
        message: &'static str,
    },
    #[error("{}", tr!("input/output: {_0}", "ввод-вывод: {_0}"))]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Check that `data` has `need` bytes starting at `offset`.
pub(crate) fn need(data: &[u8], offset: usize, need: usize) -> Result<()> {
    let have = data.len().saturating_sub(offset);
    if have < need {
        return Err(Error::UnexpectedEof { offset, need, have });
    }
    Ok(())
}
