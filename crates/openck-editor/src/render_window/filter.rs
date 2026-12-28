//! What of the scene is shown and what the mouse takes: the windows «Show/Hide» and «Picking Preferences» of the CK, and
//! the numbers of «Scene Info» (docs/ck/render-window.md#показ-и-выбор).

use std::collections::BTreeMap;

use eframe::egui;
use openck_esp::Sig;
use openck_plugins::GlobalId;
use openck_session::{COLLISION, MULTIBOUND, Session};
use openck_world::rooms::{PORTAL, ROOM};

use super::{BaseKind, Item, RenderWindow};
use crate::i18n::tl;
use crate::render::{ModelState, Renderer};

type Class = (&'static str, fn(&Item) -> bool);

fn is(it: &Item, sigs: &[&[u8; 4]]) -> bool {
    it.sig.is_some_and(|s: Sig| sigs.contains(&&s.0))
}

fn is_room(it: &Item) -> bool {
    matches!(it.base, Some(ROOM | PORTAL))
}

fn is_marker(it: &Item) -> bool {
    matches!(it.kind, BaseKind::Marker | BaseKind::LightMarker | BaseKind::SoundMarker)
}

/// What «Show/Hide» switches besides the switches of the View menu.
pub(super) const KINDS: [Class; 9] = [
    ("Multibounds", |i| i.base == Some(MULTIBOUND)),
    ("Portals and Rooms", is_room),
    ("Collision Objects", |i| i.base == Some(COLLISION)),
    ("Activators", |i| is(i, &[b"ACTI", b"TACT"])),
    ("Doors", |i| is(i, &[b"DOOR"])),
    ("Statics", |i| is(i, &[b"STAT"])),
    ("Actors", |i| is(i, &[b"NPC_", b"LVLN"])),
    ("Dynamics", |i| is(i, &[b"MSTT"])),
    ("Decals", |i| is(i, &[b"TXST"])),
];

/// The rows of «Picking Preferences»; the CK's «Water» is not here: our water cannot be picked at all.
pub(super) const PICKED: [Class; 7] = [
    ("Markers", is_marker),
    ("Statics", |i| is(i, &[b"STAT"])),
    ("Trees", |i| i.kind == BaseKind::Tree),
    ("Actors", |i| is(i, &[b"NPC_", b"LVLN"])),
    ("Portals", is_room),
    ("Activators", |i| is(i, &[b"ACTI", b"TACT"])),
    ("Furniture", |i| is(i, &[b"FURN"])),
];

/// What the mouse does with a class.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Pick {
    #[default]
    Plain,
    Exclude,
    Only,
}

/// The switches in the order of the CK's window; those of the menu by their labels there.
const ORDER: [&str; 15] = [
    "Markers", "Light markers", "Sound markers", "Multibounds", "Occlusion Planes", "Portals and Rooms", "Collision Objects", "Activators",
    "Doors", "Landscape", "Water", "Statics", "Actors", "Dynamics", "Decals",
];

/// What stands in the scene.
#[derive(Default)]
pub struct SceneInfo {
    pub cells: Vec<Vec<String>>,
    pub models: Vec<Vec<String>>,
    pub textures: Vec<Vec<String>>,
    /// Some models or textures are still being read.
    pub partial: bool,
}

impl RenderWindow {
    pub(super) fn kind_shown(&self, it: &Item) -> bool {
        KINDS.iter().zip(self.kinds).all(|(k, on)| on || !(k.1)(it))
    }

    /// Whether the mouse may take it.
    pub(super) fn pickable(&self, it: &Item) -> bool {
        let of = |p: Pick| PICKED.iter().zip(self.picks).any(|(k, x)| x == p && (k.1)(it));
        !of(Pick::Exclude) && (!self.picks.contains(&Pick::Only) || of(Pick::Only))
    }

    pub fn show_hide(&mut self, ctx: &egui::Context, open: &mut bool) {
        crate::dock::window(ctx, tl("Show/Hide")).id(egui::Id::new("show_hide")).open(open).resizable(false).show(ctx, |ui| {
            for name in ORDER {
                match KINDS.iter().position(|k| k.0 == name) {
                    Some(k) => {
                        ui.checkbox(&mut self.kinds[k], tl(name));
                    }
                    None => {
                        let mut on = self.state(super::View::Show(name)).1.unwrap_or(false);
                        if ui.checkbox(&mut on, tl(name)).changed() {
                            self.flip(name);
                        }
                    }
                }
            }
        });
    }

    pub fn pick_window(&mut self, ctx: &egui::Context, open: &mut bool) {
        crate::dock::window(ctx, tl("Picking Preferences")).id(egui::Id::new("pick_prefs")).open(open).resizable(false).show(ctx, |ui| {
            egui::Grid::new("pick_prefs_grid").num_columns(3).spacing([18.0, 4.0]).show(ui, |ui| {
                for t in ["", "Exclude", "Pick Only"] {
                    ui.label(if t.is_empty() { t } else { tl(t) });
                }
                ui.end_row();
                for (k, p) in PICKED.iter().zip(&mut self.picks) {
                    ui.label(tl(k.0));
                    for way in [Pick::Exclude, Pick::Only] {
                        let mut on = *p == way;
                        if ui.checkbox(&mut on, "").changed() {
                            *p = if on { way } else { Pick::Plain };
                        }
                    }
                    ui.end_row();
                }
            });
        });
    }

    /// The cells, models and textures of the scene with their sizes, the heaviest first.
    pub fn scene_info(&self, s: &Session, r: &mut Renderer) -> SceneInfo {
        let mut out = SceneInfo { partial: self.busy(), ..Default::default() };
        let place: std::collections::HashMap<GlobalId, GlobalId> = self.items.iter().filter_map(|i| Some((i.form, s.world()?.refs.get(&i.form)?.cell))).collect();
        let mut models: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut textures: BTreeMap<String, usize> = BTreeMap::new();
        let mut cells: BTreeMap<GlobalId, [usize; 3]> = BTreeMap::new();
        for it in &self.items {
            let own = cells.entry(place.get(&it.form).copied().unwrap_or(it.form)).or_default();
            own[0] += 1;
            own[2] += usize::from(it.light.is_some());
            let parts = self.body_of(it).map_or_else(|| it.model.filter(|_| it.primitive.is_none()).into_iter().collect(), |b| b.parts.clone());
            for id in parts {
                let count = match r.state(id) {
                    ModelState::Ready { triangles, .. } => triangles,
                    ModelState::Loading => {
                        out.partial = true;
                        0
                    }
                    ModelState::Failed(_) => 0,
                };
                own[1] += count;
                let m = models.entry(r.path_of(id).to_string()).or_default();
                *m = (m.0 + 1, count);
                if m.0 == 1 {
                    for (path, bytes) in r.textures_of(id) {
                        out.partial |= bytes.is_none();
                        textures.insert(path.to_string(), bytes.unwrap_or(0));
                    }
                }
            }
        }
        let mut list: Vec<_> = cells.into_iter().collect();
        list.sort_by_key(|(_, n)| std::cmp::Reverse(n[1]));
        out.cells = list.into_iter().map(|(g, n)| [s.describe(g)].into_iter().chain(n.map(|v| v.to_string())).collect()).collect();
        let mut list: Vec<_> = models.into_iter().collect();
        list.sort_by_key(|(_, (n, t))| std::cmp::Reverse(n * t));
        out.models = list.into_iter().map(|(p, (n, t))| vec![p, n.to_string(), t.to_string(), (n * t).to_string()]).collect();
        let mut list: Vec<_> = textures.into_iter().collect();
        list.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
        out.textures = list.into_iter().map(|(p, b)| vec![p, (b / 1024).to_string()]).collect();
        out
    }
}
