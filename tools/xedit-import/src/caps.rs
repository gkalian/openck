//! Game capabilities (`TwbGameDef.ComputeCapabilities` in wbInterface) for gmSSE without user
//! settings: the function body runs by the pattern `if <condition> then Include(Result, gcX);`, where the
//! condition is `aGameMode in [...]`, `not (...)`, `or`, `and` and `aInputs` fields (all false).

use crate::parse::{Expr, Stmt};
use crate::units::World;

fn cond(e: &Expr, mode: &str) -> Result<bool, String> {
    Ok(match e {
        Expr::Bin("in", a, b, _) => match (a.as_ref(), b.as_ref()) {
            (Expr::Ident(n, _), Expr::Set(items, _)) if n.eq_ignore_ascii_case("aGameMode") => {
                items
                    .iter()
                    .any(|x| matches!(x, Expr::Ident(m, _) if m.eq_ignore_ascii_case(mode)))
            }
            _ => return Err(format!("условие in: {e:?}")),
        },
        Expr::Bin("or", a, b, _) => cond(a, mode)? || cond(b, mode)?,
        Expr::Bin("and", a, b, _) => cond(a, mode)? && cond(b, mode)?,
        Expr::Un("not", a, _) => !cond(a, mode)?,
        // User settings (aInputs.LightSupport and the like) are not set.
        Expr::Member(o, _, _) if matches!(o.as_ref(), Expr::Ident(n, _) if n.eq_ignore_ascii_case("aInputs")) => {
            false
        }
        other => return Err(format!("условие не поддержано: {other:?}")),
    })
}

fn walk(s: &Stmt, mode: &str, out: &mut Vec<String>) -> Result<(), String> {
    match s {
        Stmt::Block(v) => {
            for x in v {
                walk(x, mode, out)?;
            }
        }
        Stmt::Empty | Stmt::Assign(..) => {}
        Stmt::If(c, then, None, _) => {
            if cond(c, mode)? {
                match then.as_ref() {
                    Stmt::Call(Expr::Call(f, args, _), _) if matches!(f.as_ref(), Expr::Ident(n, _) if n.eq_ignore_ascii_case("Include")) => {
                        match args.as_slice() {
                            [_, Expr::Ident(c, _)] => out.push(c.to_ascii_lowercase()),
                            _ => return Err("Include: ожидалось Include(Result, gcX)".into()),
                        }
                    }
                    other => return Err(format!("then не поддержан: {other:?}")),
                }
            }
        }
        other => return Err(format!("оператор не поддержан: {other:?}")),
    }
    Ok(())
}

/// Capability names (lowercase) for game mode `mode` (for example, `gmSSE`).
pub fn compute(w: &World, mode: &str) -> Result<Vec<String>, String> {
    let f = w
        .find_method("TwbGameDef", "ComputeCapabilities")
        .ok_or("нет TwbGameDef.ComputeCapabilities")?;
    let body = w
        .parse_body(f)
        .map_err(|e| format!("ComputeCapabilities: {e:?}"))?;
    let mut out = Vec::new();
    walk(&body, mode, &mut out).map_err(|e| format!("ComputeCapabilities: {e}"))?;
    Ok(out)
}
