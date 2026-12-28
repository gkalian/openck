//! The windows of what the CK edits elsewhere and has no window for: the landscape and the navmeshes of a cell, the map
//! of all navmeshes (docs/ck/form-windows.md#служебные-типы). They say what the record holds; it is edited in the
//! Render Window.

use eframe::egui::{Grid, ScrollArea, Ui};
use openck_plugins::GlobalId;
use openck_session::{CellPart, Form, NavFlag, Session};

use crate::forms::FormView;
use crate::i18n::tl;

const QUADRANTS: [&str; 4] = ["Lower Left", "Lower Right", "Upper Left", "Upper Right"];

fn line(ui: &mut Ui, name: &'static str, value: impl std::fmt::Display) {
    ui.label(tl(name));
    ui.label(value.to_string());
    ui.end_row();
}

fn yes(on: bool) -> &'static str {
    tl(if on { "Yes" } else { "No" })
}

/// The cell with the way to it.
fn cell(ui: &mut Ui, s: &mut Session, view: &mut FormView, part: Option<CellPart>) -> Option<GlobalId> {
    let Some(p) = part else {
        ui.label(tl("The record lies in no cell"));
        return None;
    };
    ui.horizontal(|ui| {
        ui.label(tl("Cell"));
        if ui.link(s.describe(p.cell)).clicked() {
            view.open = Some(p.cell);
        }
        if ui.button(tl("View in Render Window")).clicked() {
            view.refs.look = Some(p.cell);
        }
    });
    ui.separator();
    Some(p.cell)
}

pub fn land(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let part = s.build_world().ok().and_then(|w| w.lands.get(&form.form).copied());
    let Some(of) = cell(ui, s, view, part) else { return };
    if let Some(l) = s.landscape(of) {
        let (lo, hi) = l.heights.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
        Grid::new("land").num_columns(2).show(ui, |ui| {
            line(ui, "Lowest point", lo);
            line(ui, "Highest point", hi);
            line(ui, "Normals", yes(l.normals.is_some()));
            line(ui, "Vertex colors", yes(l.colors.is_some()));
        });
    }
    ui.separator();
    ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
        Grid::new("layers").num_columns(3).striped(true).show(ui, |ui| {
            for t in ["Quadrant", "Landscape Texture", "Points"] {
                ui.strong(tl(t));
            }
            ui.end_row();
            for u in s.land_uses(of) {
                ui.label(tl(QUADRANTS[usize::from(u.quadrant) & 3]));
                if u.texture.0 == 0 {
                    ui.label(tl("DEFAULT"));
                } else if ui.link(s.describe(u.texture)).clicked() {
                    view.open = Some(u.texture);
                }
                ui.label(u.points.to_string());
                ui.end_row();
            }
        });
    });
}

pub fn navmesh(ui: &mut Ui, s: &mut Session, form: &mut Form, view: &mut FormView) {
    let part = s.build_world().ok().and_then(|w| w.navmeshes.get(&form.form).copied());
    let Some(of) = cell(ui, s, view, part) else { return };
    let Some(n) = s.scene_navmeshes(of).into_iter().find(|n| n.form == form.form) else {
        ui.label(tl("The navmesh has no geometry"));
        return;
    };
    let live: Vec<_> = n.triangles.iter().filter(|t| t.live).collect();
    let with = |f: NavFlag| live.iter().filter(|t| t.has(f)).count();
    let edges = |f: fn(&openck_session::NavEdge) -> bool| live.iter().flat_map(|t| &t.edges).filter(|e| f(e)).count();
    Grid::new("navmesh").num_columns(2).show(ui, |ui| {
        line(ui, "Vertices", n.vertices.len());
        line(ui, "Triangles", live.len());
        line(ui, "Door triangles", live.iter().filter(|t| t.door()).count());
        line(ui, "Ways to other navmeshes", edges(|e| matches!(e, openck_session::NavEdge::Portal)));
        line(ui, "Ledges", edges(|e| matches!(e, openck_session::NavEdge::Ledge { .. })));
        line(ui, "Preferred", with(NavFlag::Preferred));
        line(ui, "Water", with(NavFlag::Water));
        line(ui, "No Large Creatures", with(NavFlag::NoLarge));
        line(ui, "AutoGen", yes(s.is_auto(form.form)));
    });
}

pub fn navmesh_map(ui: &mut Ui, s: &mut Session, form: &mut Form, _: &mut FormView) {
    let Some(m) = s.navmesh_map(form.form) else { return };
    Grid::new("navi").num_columns(2).show(ui, |ui| {
        line(ui, "Navmeshes", m.navmeshes);
        line(ui, "Islands", m.islands);
        line(ui, "Links to other navmeshes", m.links);
        line(ui, "Doors", m.doors);
        line(ui, "Precomputed paths", yes(m.paths));
    });
    ui.separator();
    ui.label(tl("The map is made again from the navmeshes when the plugin is saved"));
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use openck_esp::{Entry, Field, FormId, Group, GroupHeader, GroupType, Plugin, Record, RecordFlags, RecordHeader, Sig};
    use openck_session::{Active, OpenOptions};
    use openck_world::land::format::POINTS;
    use openck_world::navmesh::nvnm::{EdgeLink, Parent, Triangle};
    use openck_world::navmesh::{Geometry, NavmeshInfo};

    use super::*;

    fn rec(sig: &[u8; 4], id: u32, fields: Vec<(&[u8; 4], Vec<u8>)>) -> Record {
        let f = fields.into_iter().map(|(s, d)| Field::new(Sig(*s), d)).collect();
        Record::new(RecordHeader::new(Sig(*sig), FormId(id)), f)
    }

    /// Draw the pages of a form and say how much was drawn; the form stays as it was.
    fn draw(s: &mut Session, g: GlobalId, pages: usize) -> usize {
        let ctx = egui::Context::default();
        let mut form = s.open_form(g).unwrap();
        let mut view = FormView::default();
        let mut least = usize::MAX;
        for page in 0..pages {
            view.page = page;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| crate::forms::show(ui, s, &mut form, &mut view));
            });
            least = least.min(out.shapes.len());
        }
        assert!(!form.is_changed() && view.error.is_none());
        least
    }

    /// The same windows on a plugin made here, so that they are checked without the game: a cell with a landscape, a
    /// navmesh and a projectile, the map of the navmeshes, a dialogue view with a branch and its topic.
    #[test]
    fn windows_of_a_made_plugin() {
        let id = |v: u32| v.to_le_bytes().to_vec();
        let name = |s: &str| [s.as_bytes(), &[0]].concat();
        let group = |label: [u8; 4], t: GroupType, entries: Vec<Entry>| {
            let mut g = Group::new(GroupHeader::new(label, t));
            g.entries = entries;
            Entry::Group(g)
        };
        // The first point 10 steps up, all others level with it.
        let mut heights = vec![0; 4 + POINTS + 3];
        heights[4] = 10;
        let land = rec(b"LAND", 0x831, vec![(b"DATA", id(1)), (b"VHGT", heights), (b"BTXT", [id(0x801), vec![0; 4]].concat())]);
        let triangle = |vertices, edges, flags| Triangle { vertices, edges, flags, cover: 0 };
        let mesh = Geometry {
            version: 12,
            crc: 0,
            parent: Parent::Grid { world: 0x820, x: 0, y: 0 },
            vertices: vec![[0.0; 3], [64.0, 0.0, 0.0], [64.0, 64.0, 0.0], [0.0, 64.0, 0.0]],
            triangles: vec![triangle([0, 1, 2], [0, -1, 1], 0x1 | 0x200), triangle([0, 2, 3], [0, -1, -1], 0x40)],
            edge_links: vec![EdgeLink { kind: 0, navmesh: 0x832, triangle: 1 }],
            doors: vec![],
            cover_triangles: vec![],
            grid: None,
            tail: vec![],
        };
        let info = NavmeshInfo {
            navmesh: 0x832,
            flags: 0,
            location: [32.0, 32.0, 0.0],
            preferred: 0.0,
            edge_links: vec![0x832],
            preferred_links: vec![],
            doors: vec![(0, 0x833)],
            has_island: 0,
            island: None,
            crc: 0,
            parent: mesh.parent,
            tail: vec![],
        };
        let children = vec![
            land,
            rec(b"NAVM", 0x832, vec![(b"NVNM", mesh.encode())]),
            rec(b"PGRE", 0x834, vec![(b"NAME", id(0x802)), (b"DATA", vec![0; 24])]),
        ];
        let cell = 0x830u32.to_le_bytes();
        let block = group([0; 4], GroupType::ExteriorBlock, vec![group([0; 4], GroupType::ExteriorSubBlock, vec![
            Entry::Record(rec(b"CELL", 0x830, vec![(b"DATA", vec![0; 2]), (b"XCLC", vec![0; 12])])),
            group(cell, GroupType::CellChildren, vec![group(cell, GroupType::CellTemporary, children.into_iter().map(Entry::Record).collect())]),
        ])]);
        let world = group(*b"WRLD", GroupType::Top, vec![
            Entry::Record(rec(b"WRLD", 0x820, vec![(b"EDID", name("Land"))])),
            group(0x820u32.to_le_bytes(), GroupType::WorldChildren, vec![block]),
        ]);
        let mut header = rec(b"TES4", 0, vec![(b"HEDR", [&1.71f32.to_le_bytes()[..], &[0; 4], &id(0x900)].concat())]);
        header.header.flags.set(RecordFlags::ESM, true);
        let mut p = Plugin { header, entries: Vec::new() };
        for r in [
            rec(b"LTEX", 0x801, vec![(b"EDID", name("Mud"))]),
            rec(b"PROJ", 0x802, vec![(b"EDID", name("Rune"))]),
            rec(b"NAVI", 0x803, vec![(b"NVER", id(12)), (b"NVMI", info.encode())]),
            rec(b"QUST", 0x810, vec![(b"EDID", name("Quest"))]),
            rec(b"DLBR", 0x811, vec![(b"EDID", name("Branch")), (b"QNAM", id(0x810)), (b"SNAM", id(0x812))]),
            rec(b"DIAL", 0x812, vec![(b"EDID", name("Topic")), (b"FULL", name("Hello")), (b"BNAM", id(0x811)), (b"QNAM", id(0x810))]),
        ] {
            p.insert_record(r).unwrap();
        }
        p.entries.push(world);
        let game = std::env::temp_dir().join(format!("openck-editor-windows-{}", std::process::id()));
        std::fs::create_dir_all(game.join("Data")).unwrap();
        std::fs::write(game.join("Data").join("A.esm"), p.to_bytes()).unwrap();
        let mut s = Session::open(&OpenOptions { game: game.clone(), plugins: vec!["A.esm".into()], active: Active::New("T.esp".into()) }).unwrap();

        s.build_world().unwrap();
        let l = s.landscape(GlobalId(0x830)).unwrap();
        assert!(l.heights.iter().all(|h| *h == 80.0) && s.land_uses(GlobalId(0x830)).len() == 1);
        let m = s.navmesh_map(GlobalId(0x803)).unwrap();
        assert_eq!((m.navmeshes, m.islands, m.links, m.doors, m.paths), (1, 0, 1, 1, false));
        for (g, pages) in [(0x831, 1), (0x832, 1), (0x803, 1), (0x834, 9)] {
            let n = draw(&mut s, GlobalId(g), pages);
            assert!(n > 12, "{g:X}: {n}");
        }
        let v = s.view_add(GlobalId(0x810), "View").unwrap();
        let empty = draw(&mut s, v, 1);
        s.view_put(v, GlobalId(0x811)).unwrap();
        assert!(draw(&mut s, v, 1) > empty);
        let _ = std::fs::remove_dir_all(game);
    }

    /// The windows of the service types and of the placed projectiles on forms of the game: something is said, nothing is changed.
    #[test]
    fn windows() {
        let Some(data) = openck_testdata::data_dir() else { return };
        let game = data.parent().unwrap().to_path_buf();
        let mut s = Session::open(&OpenOptions { game, plugins: vec!["Update.esm".into()], active: Active::New("OpenCK-service-test.esp".into()) }).unwrap();
        let w = s.build_world().unwrap();
        let mut shots: Vec<GlobalId> = w.refs.values().filter(|r| matches!(&r.sig.0, b"PGRE" | b"PHZD")).map(|r| r.id).collect();
        let (mut lands, mut navmeshes): (Vec<GlobalId>, Vec<GlobalId>) = (w.lands.keys().copied().collect(), w.navmeshes.keys().copied().collect());
        [&mut shots, &mut lands, &mut navmeshes].into_iter().for_each(|v| v.sort());
        let maps = s.forms_of(Sig(*b"NAVI"));
        for (all, pages) in [(lands, 1), (navmeshes, 1), (maps, 1), (shots, 9)] {
            assert!(!all.is_empty());
            for g in all.iter().step_by(all.len().div_ceil(12)) {
                let n = draw(&mut s, *g, pages);
                assert!(n > 12, "{}: {n}", s.describe(*g));
            }
        }
    }
}
