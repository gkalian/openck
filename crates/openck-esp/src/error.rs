use crate::Sig;

/// A plugin parsing or writing error. `offset` is the offset from the start of the file (or record body).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("неожиданный конец данных на смещении {offset:#x}: нужно {need} байт, есть {have}")]
    UnexpectedEof {
        offset: usize,
        need: usize,
        have: usize,
    },
    #[error("файл не начинается с записи TES4 (найдено {found})")]
    NotAPlugin { found: Sig },
    #[error(
        "группа на смещении {offset:#x} заявляет размер {size}, а это выходит за границы родителя"
    )]
    BadGroupSize { offset: usize, size: u32 },
    #[error("группа на смещении {offset:#x} вложена глубже допустимого")]
    TooDeep { offset: usize },
    #[error("запись {sig} {form_id:08X}: не удалось распаковать тело: {source}")]
    Decompress {
        sig: Sig,
        form_id: u32,
        #[source]
        source: std::io::Error,
    },
    #[error("запись {sig} {form_id:08X}: распаковано {got} байт, заявлено {expected}")]
    DecompressedSize {
        sig: Sig,
        form_id: u32,
        expected: u32,
        got: usize,
    },
    #[error("подзапись на смещении {offset:#x} тела записи: {message}")]
    BadField {
        offset: usize,
        message: &'static str,
    },
    #[error("FormID {form_id:08X} уже есть в целевой группе")]
    DuplicateForm { form_id: u32 },
    #[error("нет родительской записи {sig} {form_id:08X}")]
    ParentNotFound { sig: Sig, form_id: u32 },
    #[error("запись {sig} {form_id:08X} сюда не кладётся: {message}")]
    WrongPlace {
        sig: Sig,
        form_id: u32,
        message: &'static str,
    },
    #[error("ввод-вывод: {0}")]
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
