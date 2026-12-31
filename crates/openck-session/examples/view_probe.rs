//! Builds a small plugin with a dialogue view and its picture for checking in the CK (docs/ck/user-requests.md): a quest,
//! two branches, three topics with infos, a link between the branches, a moved topic.
//! `cargo run --release -p openck-session --example view_probe -- <game folder>`: the plugin and the picture are saved
//! into the Data of that folder; give a folder of hard links, not the game itself.

use openck_esp::Sig;
use openck_session::*;

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let game = std::env::args().nth(1).ok_or("usage: view_probe <game folder>")?;
    let o = OpenOptions { game: game.into(), plugins: vec!["Skyrim.esm".into()], active: Active::New("OpenCK_View.esp".into()) };
    let mut s = Session::open(&o)?;
    let quest = s.create(Sig(*b"QUST"), "OpenCKQuest")?;
    let view = s.view_add(quest, "OpenCKView")?;
    let first = s.view_new_branch(view, "OpenCKFirst")?;
    let second = s.view_new_branch(view, "OpenCKSecond")?;
    let a = s.view_new_topic(view, "OpenCKHello", Some(first), None, None)?;
    let b = s.view_new_topic(view, "OpenCKMore", Some(first), None, None)?;
    let c = s.view_new_topic(view, "OpenCKBye", Some(second), None, None)?;
    let info = s.view_new_info(view, a, None)?;
    s.view_new_info(view, a, Some(info))?;
    s.view_new_info(view, b, None)?;
    s.view_new_info(view, c, None)?;
    s.view_link(view, info, b, true)?;
    s.view_link(view, info, c, true)?;
    let (nodes, _) = view_nodes(&s, quest, view);
    let last = nodes.iter().position(|n| n.form == Some(c)).ok_or("no topic in the picture")?;
    s.view_place(view, last, [700.0, 400.0])?;
    let saved = s.save(true)?;
    println!("{}: {:?}", saved.path.display(), saved.flows);
    for (g, name) in [(quest, "quest"), (view, "view"), (first, "first"), (second, "second"), (a, "a"), (b, "b"), (c, "c")] {
        println!("{name} {g}");
    }
    let (nodes, links) = view_nodes(&s, quest, view);
    println!("{} nodes, {} links", nodes.len(), links.len());
    Ok(())
}
