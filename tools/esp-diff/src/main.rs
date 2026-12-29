//! `esp-diff [options] <A> <B>`: compare two plugins record by record. Exit code: 0 means no
//! differences, 1 differences, 2 an error. Details are in the crate's README.md.

use std::process::ExitCode;

use esp_diff::{Options, Render, diff};
use openck_esp::{Plugin, Sig};
use openck_lang::{pick, tr};

const USAGE: &str = "\
esp-diff [options] <A.esp> <B.esp>

  --type SIG     only records of this type (several times or with commas: NPC_,WEAP)
  --vc           compare the VC fields of record headers (the CK writes the date there)
  --limit N      records of a type in the details (20 by default; 0 is all)
  --lines N      lines for a record (40 by default; 0 is all)
  --out FILE     write the report to a file (UTF-8) instead of stdout
  --lang en|ru   language of messages (by default that of Windows)
";

const USAGE_RU: &str = "\
esp-diff [параметры] <A.esp> <B.esp>

  --type SIG     только записи этого типа (можно несколько раз или через запятую: NPC_,WEAP)
  --vc           сравнивать поля VC в заголовках записей (CK пишет туда дату)
  --limit N      записей на тип в подробностях (по умолчанию 20; 0 — все)
  --lines N      строк на запись (по умолчанию 40; 0 — все)
  --out ФАЙЛ     записать отчёт в файл (UTF-8), а не в stdout
  --lang en|ru   язык сообщений (по умолчанию — язык Windows)
";

fn usage() -> &'static str {
    pick(USAGE, USAGE_RU)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{}", tr!("error: {e}\n\n{}", "ошибка: {e}\n\n{}", usage()));
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    let mut opts = Options::default();
    let mut render = Render::default();
    let mut out = None;
    let mut files = Vec::new();
    let mut args = openck_lang::from_args(std::env::args().skip(1))?.into_iter();
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or(tr!("{name}: no value", "{name}: нет значения"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{}", usage());
                std::process::exit(0);
            }
            "--vc" => opts.vc = true,
            "--type" => {
                for t in value("--type")?.split(',') {
                    let b = t.as_bytes();
                    if b.len() != 4 {
                        return Err(tr!("--type: '{t}' is not a signature of 4 characters",
                            "--type: «{t}» — не сигнатура из 4 символов"));
                    }
                    opts.types.push(Sig([b[0], b[1], b[2], b[3]]));
                }
            }
            "--limit" => render.per_type = number(&value("--limit")?)?,
            "--lines" => render.per_record = number(&value("--lines")?)?,
            "--out" => out = Some(value("--out")?),
            s if s.starts_with('-') => return Err(tr!("unknown option {s}", "неизвестный параметр {s}")),
            _ => files.push(a),
        }
    }
    let [a, b] = files.as_slice() else {
        return Err(pick("exactly two files are needed", "нужно ровно два файла").into());
    };
    let open = |p: &str| Plugin::open(p).map_err(|e| format!("{p}: {e}"));
    let (pa, pb) = (open(a)?, open(b)?);
    let rep = diff(&pa, &pb, &opts);
    let text = rep.render(a, b, render);
    match out {
        Some(path) => std::fs::write(&path, &text).map_err(|e| format!("{path}: {e}"))?,
        None => print!("{text}"),
    }
    Ok(rep.identical || rep.is_same())
}

fn number(s: &str) -> Result<usize, String> {
    s.parse().map_err(|_| tr!("'{s}' is not a number", "«{s}» — не число"))
}
