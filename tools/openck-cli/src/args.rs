//! The command line.

use std::collections::HashMap;
use std::path::PathBuf;

pub const USAGE: &str = "\
openck <команда> [параметры] <плагин>…

Проверки (без -o ничего не пишут; код выхода 1 — есть замечания, 2 — ошибка):
  release <плагин> [-o отчёт.md]  все проверки перед выпуском разом
  info <плагин>                 заголовок, мастера, записи по типам
  check <плагин>                проверки перед сохранением (--verbose — и сведения)
  quests <плагин>               связи квестов, диалогов, сцен и пакетов
  voice <плагин>                озвучка: чего нет, что лишнее
  assets <плагин>               ресурсы: чего нет; --unused — лишние, --dups — дубли
  uses <плагин> <форма>         кто ссылается на форму (FormID или editor ID)
  find <плагин> <текст>         поиск текста; --all — по всему набору
  psc <скрипт|файл|папка>… [-o папка]   проверить исходники Papyrus; с -o — собрать PEX
                                (PapyrusCompiler не нужен)
  diff <A> <B>                  чем отличаются плагины (число записей по типам)
  clean, esl, upgrade, masters, seq, replace — без -o только показывают

Правки (пишут в -o):
  clean <плагин> -o файл        убрать ITM, исправить UDR
  esl <плагин> -o файл          сделать light (перенумеровать формы)
  upgrade <плагин> -o файл      form version всех записей → 44
  masters <плагин> -o файл      убрать неиспользуемые мастера
  replace <плагин> [-o файл]    --text ЧТО НА [--word] [--case] [--paths]
                                | --form ИЗ НА | --base ИЗ НА
                                | --field ИМЯ =N (или +N, -N, *N)
                                [--type WEAP,ARMO] [--edid часть]
  navgen <плагин> [ячейка…] [-o файл] [--fit | --current] [--ledges]   построить навмеш ячейкам, где его нет
                                (без ячеек — показать такие)
  region <плагин> <REGN> [--seed N] [--avoid roads=256,water,refs] [-o файл]
                                расставить объекты региона (RDOT)
  merge <плагин>… -o файл       слить плагины: рядом — таблицы строк, озвучка, FaceGen и
                                содержимое архивов (--no-assets — без них)
  seq <плагин> -o папка         записать Seq\\<плагин>.seq
  pack <папка мода> <плагин> -o папка        собрать BSA
  tr-export <плагин> -o файл.json|.xml       строки для перевода
  tr-import <плагин> <файл.json|.xml> -o файл    внести перевод
                                (локализованный плагин: -o папка, таблицы строк)
  dialogue <плагин> -o файл     реплики, как File → Export → Dialogue

Общие параметры:
  --game ПАПКА      корень игры (по умолчанию OPENCK_SKYRIM_DIR)
  --plugins ФАЙЛ    plugins.txt: взять весь порядок загрузки, а не только мастера
  --mo2 ПАПКА       папка Mod Organizer 2 (mods, profiles, overwrite): Data как у профиля
  --profile ИМЯ     профиль MO2 (по умолчанию Default)
  --full            весь порядок загрузки, а не только мастера плагина
  --language ЯЗЫК   язык таблиц строк (по умолчанию — из ini)
  --encoding ИМЯ    кодировка строк плагина, если не UTF-8 (windows-1252)
  --force           перезаписать существующий файл (прежний — в openck_backup рядом);
                    исходный плагин не перезаписывается никогда
  --limit N         строк в списках (по умолчанию 50, 0 — все)

Плагин — имя файла в Data или путь к файлу.";

/// Options with values: the name and how many values.
const VALUES: &[(&str, usize)] = &[
    ("-o", 1),
    ("--game", 1),
    ("--plugins", 1),
    ("--mo2", 1),
    ("--profile", 1),
    ("--language", 1),
    ("--limit", 1),
    ("--seed", 1),
    ("--avoid", 1),
    ("--text", 2),
    ("--form", 2),
    ("--base", 2),
    ("--field", 2),
    ("--type", 1),
    ("--edid", 1),
    ("--encoding", 1),
];
const FLAGS: &[&str] = &["--ledges", "--fit", "--current", "--force", "--unused", "--dups", "--all", "--word", "--case", "--paths", "--verbose", "--full", "--no-assets"];

/// A parsed command line.
#[derive(Debug, Default)]
pub struct Args {
    pub rest: Vec<String>,
    flags: HashMap<String, Vec<String>>,
}

impl Args {
    pub fn parse(mut a: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut out = Args::default();
        while let Some(x) = a.next() {
            if let Some((name, n)) = VALUES.iter().find(|v| v.0 == x) {
                let v: Vec<String> = a.by_ref().take(*n).collect();
                if v.len() != *n {
                    return Err(format!("{name}: нужно значений: {n}"));
                }
                out.flags.insert(x, v);
            } else if FLAGS.contains(&&x[..]) {
                out.flags.insert(x, Vec::new());
            } else if x.starts_with("--") {
                return Err(format!("неизвестный параметр {x}"));
            } else {
                out.rest.push(x);
            }
        }
        Ok(out)
    }

    pub fn has(&self, f: &str) -> bool {
        self.flags.contains_key(f)
    }

    pub fn values(&self, f: &str) -> Option<&[String]> {
        self.flags.get(f).map(Vec::as_slice)
    }

    pub fn value(&self, f: &str) -> Option<&str> {
        self.values(f).and_then(|v| v.first()).map(String::as_str)
    }

    pub fn limit(&self) -> Result<usize, String> {
        match self.value("--limit") {
            None => Ok(50),
            Some(s) => match s.parse().map_err(|_| "--limit: не число")? {
                0 => Ok(usize::MAX),
                n => Ok(n),
            },
        }
    }

    pub fn arg(&self, i: usize, what: &str) -> Result<&str, String> {
        self.rest.get(i).map(String::as_str).ok_or(format!("не указано: {what}"))
    }

    pub fn out(&self) -> Result<PathBuf, String> {
        self.value("-o").map(PathBuf::from).ok_or("не указано, куда писать: -o".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &[&str]) -> Result<Args, String> {
        Args::parse(s.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parse() {
        let a = p(&["A.esp", "--text", "-o", "b", "-o", "x.esp", "--word"]).unwrap();
        assert_eq!(a.rest, ["A.esp"]);
        assert_eq!(a.values("--text").unwrap(), ["-o", "b"]);
        assert_eq!(a.out().unwrap(), PathBuf::from("x.esp"));
        assert!(a.has("--word") && !a.has("--case"));
        assert_eq!(a.limit().unwrap(), 50);
        assert_eq!(p(&["--limit", "0"]).unwrap().limit().unwrap(), usize::MAX);
        assert!(p(&["--limit", "x"]).unwrap().limit().is_err());
        assert!(p(&["--nope"]).is_err() && p(&["-o"]).is_err() && p(&["--text", "a"]).is_err());
    }
}
