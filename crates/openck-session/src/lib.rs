//! An editor session without UI (docs/decisions/0015-interface.md): the loaded plugin set, the active plugin
//! and its edit history. Every edit goes through [`openck_history::History`]; a form of another plugin is first
//! copied into the active one (override), the masters it needs are added on the way. The GUI (`openck-editor`)
//! only calls this API, so everything here is tested without a window.
//!
//! FormIDs outside the session are global ([`GlobalId`], the load order space): a form window edits values
//! with global FormIDs, and [`Session::apply`] maps them to the active plugin's local ones.

mod actor;
mod animation;
mod hands;
mod addon;
mod attach;
mod batch;
mod cell_copy;
mod cells;
mod columns;
mod components;
mod dialogue;
mod edit;
mod elements;
mod flow;
mod folders;
mod fragment;
mod form;
mod gear;
mod heights;
mod idles;
mod image_space;
mod items;
#[path = "lod.rs"]
mod world_lod;
mod regions;
mod reports;
mod read_files;
mod reference;
mod replace;
mod cell_move;
mod lips;
mod palette;
mod land;
mod lamps;
mod lang;
mod max_heights;
mod upkeep;
mod model;
mod navmesh;
mod npc_file;
mod open;
mod packages;
mod papyrus;
mod params;
mod person;
mod place;
mod primitives;
mod rows;
mod scene;
mod scenes;
mod script_text;
mod sky;
mod sounds;
mod text;
mod talk_files;
mod tools;
mod uses;
mod views;

mod story;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use openck_data::{DataFs, PluginStrings};
use openck_esp::{FormId, RecordFlags, Sig};
use openck_history::History;
use openck_lang::tr;
use openck_plugins::{GlobalId, PluginSet};
use openck_world::World;

pub use batch::{BatchAction, BatchReport, Target as BatchTarget};
pub use cells::{CellRow, ObjectKind, ObjectRow};
pub use columns::{ACTOR_VALUE_KEYS, ACTOR_VALUES, Column, EffectLook, actor_value, columns};
pub use edit::{Form, Saved};
pub use elements::Elements;
pub use open::{Active, Available, OpenOptions, available};
pub use land::{Brush, LAND_SPACING, LandStroke, LandTool, LandUse};
pub use flow::{FlowStroke, FlowTool};
pub use lamps::LampPart;
pub use talk_files::VoiceLine;
pub use world_lod::{LodBlock, LodChange, LodOf, LodTree, LodTrees, LodWorld};
pub use dialogue::{CATEGORIES, SUBTYPES, SessionNames, Talk, TalkBranch, TalkInfo, TalkQuest, TalkTopic, info_flag};
pub use openck_conditions as conditions;
pub use openck_lod as lod;
pub use items::{Found, Leveled, Spreads, put_found, roll};
pub use addon::{AddonIndex, reserved_indexes};
pub use heights::{HeightSaved, LandWorld};
pub use image_space::{Focus, ImageSpace, RoomImages, hdr};
pub use regions::{RegionData, RegionForm, RegionPart, RegionRow, RegionSaved, region_object};
pub use openck_world::region;
pub use openck_world::land::grass::Grass;
pub use openck_world::land::map as heightmap;
pub use openck_world::flow::FlowMap;
pub use openck_world::water::WaterLook;
pub use folders::{has_folders, model_folder};
pub use actor::ActorLook;
pub use animation::{Clip, ClipTable, EventData, EventRow, FaceMorphs, Mark, Project};
pub use openck_calc::npc::Settings as StatSettings;
pub use primitives::{COLLISION, MULTIBOUND, PLANE, OCCLUSION, PrimitiveKind, Shape, portal_between};
pub use person::{RaceFace, Relation, TintLayer, TintPreset, race_and_sex};
pub use model::{AltTextures, Alternate, BodyLook, ModelRef, alternate_for, texture_path};
pub use navmesh::{EdgeCover, NavCorner, NavDone, NavEdge, NavFinal, NavFlag, NavHow, NavTest, NavTriangle, NavWay, NavmeshMap, SceneNavmesh};
pub use openck_world::CellPart;
pub use openck_navgen::ck::Settings as NavSettings;
pub use openck_navgen::cut::Settings as NavCutSettings;
pub use openck_navgen::refine::Pass as NavPass;
pub use cell_copy::{Duplicate, Kept};
pub use cell_move::CellMove;
pub use script_text::{ScriptDesk, ScriptText, Written};
pub use lips::{LipJob, Lips, VoiceMade, VoiceMaker};
pub use openck_papyrus::psc;
pub use openck_dialogue::voice::{Pcm, VOICE_RATE, pcm};
pub use palette::{PaletteItem, Spread, read_palette, write_palette};
pub use reference::{Hold, Teleport};
pub use replace::{Scope, Swap};
pub use reports::{Report, ReportRow, ReportTable};
pub use rows::{Row, RowState, TypeInfo};
pub use scene::{BaseKind, LandLayer, Light, Primitive, SceneBase, SceneCell, SceneGrass, SceneLand, SceneRef, Swing};
pub use sky::{Climate, CloudLayer, DayPart, Precipitation, SceneSky, WeatherLook, sky_color, sun_at, sun_seen, sunlight_at};
pub use openck_edit::find::{Entry as TextEntry, Kind as TextKind, Query as TextQuery, TextIndex};
pub use openck_ops::{check, clean, esl};
pub use openck_ops::assets::{Needed, pack};
pub use openck_ops::export::{Table, Texts};
pub use tools::Export;
pub use views::{ViewNode, view_nodes};
pub use attach::{PropInfo, PropKind};
pub use fragment::{Fragment, QuestAlias};
pub use openck_dialogue::quest::story::StoryManager;
pub use idles::{IdleNode, IdlePlace, Idles};
pub use params::{EventMember, MemberKind, event_members};
pub use story::story_events;
pub use openck_logic as logic;
pub use openck_papyrus::fragments::Slot;
pub use papyrus::{NewProperty, NewScript, Script, ScriptUseIndex, ScriptUses};
pub use openck_papyrus::{self as compile, Builder};
pub use text::Encoding;
pub use tools::Launch;
pub use uses::{CellPlace, Use, UseCount, is_placed};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Esp(#[from] openck_esp::Error),
    #[error(transparent)]
    Plugins(#[from] openck_plugins::Error),
    #[error(transparent)]
    Data(#[from] openck_data::Error),
    #[error(transparent)]
    Model(#[from] openck_model::Error),
    #[error(transparent)]
    History(#[from] openck_history::Error),
    #[error(transparent)]
    Forms(#[from] openck_edit::forms::Error),
    #[error(transparent)]
    World(#[from] openck_world::Error),
    #[error(transparent)]
    Land(#[from] openck_world::land::Error),
    #[error(transparent)]
    Navmesh(#[from] openck_world::navmesh::Error),
    #[error(transparent)]
    Navgen(#[from] openck_navgen::Error),
    #[error(transparent)]
    Quest(#[from] openck_dialogue::quest::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

fn other<T>(s: impl Into<String>) -> Result<T> {
    Err(Error::Other(s.into()))
}

/// An open set with one active plugin.
pub struct Session {
    /// The game folder (with `Data` inside).
    pub game: PathBuf,
    pub set: PluginSet,
    /// Shared with the threads that read models and textures.
    pub fs: Arc<DataFs>,
    /// The language strings are shown and edited in: from the CK ini (`english`, `russian`…), changed by
    /// [`Session::set_language`].
    pub language: String,
    /// How non-UTF-8 strings are read and how edited text is written.
    pub encoding: Encoding,
    /// The active plugin's index in the set.
    pub active: usize,
    pub history: History,
    /// The active plugin is not on disk yet.
    pub unsaved_new: bool,
    /// String tables of localized plugins by set index, in [`Session::language`].
    strings: Vec<Option<PluginStrings>>,
    /// The active plugin's string tables changed (written on save).
    strings_dirty: bool,
    /// Tables of the other languages loaded so far.
    others: BTreeMap<String, lang::Tables>,
    /// Languages of the loaded localized plugins (and the current one).
    languages: Vec<String>,
    /// Languages of the active plugin.
    active_languages: Vec<String>,
    /// Built for Cell View and on the first override of a cell or a reference; dropped when an edit touches cells.
    world: Option<World>,
    /// Forms of the plugins other than the active one by type (built on first use; the active plugin's forms
    /// are added on every query, it changes).
    catalog: Option<HashMap<Sig, Vec<GlobalId>>>,
    /// Object Window rows by type, dropped for a type when its form changes.
    rows: HashMap<Sig, Vec<Row>>,
    /// The spell cost settings for the Cost column, read from the GMSTs on first use.
    magic: std::sync::OnceLock<columns::Magic>,
    /// Who uses which form ([`Session::index_uses`]).
    uses: uses::Uses,
    /// Water flow maps read and edited.
    flows: flow::Flows,
    /// The pictures of dialogue views that were edited.
    views: views::Views,
    /// Grows with every edit that may change how an actor looks.
    looks: u64,
    /// Problems met while loading (missing string tables and the like).
    pub warnings: Vec<String>,
}

impl Session {
    /// The active plugin's file name.
    pub fn active_name(&self) -> &str {
        &self.set.plugins[self.active].entry.name
    }

    /// Whether the active plugin has edits not written to disk.
    pub fn is_modified(&self) -> bool {
        self.unsaved_new || self.history.is_modified() || self.strings_modified()
    }

    /// Whether plugin `p` is localized (TES4 flag 0x80).
    pub fn localized(&self, p: usize) -> bool {
        self.set.plugins.get(p).is_some_and(|l| l.plugin.flags().has(RecordFlags::LOCALIZED))
    }

    /// The form's local FormID in plugin `p` as text (`01000800`), or the global one if `p` does not see it.
    pub fn local_id(&self, p: usize, g: GlobalId) -> FormId {
        self.set.to_local(p, g).unwrap_or(FormId(g.0))
    }

    /// The version of `g` an edit starts from: the last one loaded not after the active plugin. `None` if the
    /// form exists only in plugins after it.
    pub fn base_version(&self, g: GlobalId) -> Option<usize> {
        self.set.chain(g).into_iter().rfind(|&q| q <= self.active)
    }

    /// Text of lstring `id` of field `sub` in a record of type `rec` of plugin `p`.
    pub fn lstring(&self, p: usize, rec: Sig, sub: Sig, id: u32) -> Option<String> {
        let b = self.strings.get(p)?.as_ref()?.lookup(rec.0, sub.0, id)?;
        Some(self.encoding.decode(b))
    }

    /// The editor ID of the version of `g` the active plugin sees; empty if none.
    pub fn editor_id(&self, g: GlobalId) -> String {
        self.edid_of(g).unwrap_or_default()
    }

    /// Short description of a form: `EDID "Name" [FormID]`.
    pub fn describe(&self, g: GlobalId) -> String {
        if g.0 == 0 {
            return "NULL".into();
        }
        match self.set.winner(g) {
            Some((p, rec)) => {
                let (edid, name) = self.names_of(p, rec);
                let mut parts = Vec::new();
                if !edid.is_empty() {
                    parts.push(edid);
                }
                if !name.is_empty() {
                    parts.push(format!("\"{name}\""));
                }
                if parts.is_empty()
                    && let Some(place) = self.exterior_place(p, g, rec)
                {
                    parts.push(place);
                }
                parts.push(format!("[{} {g}]", rec.sig()));
                parts.join(" ")
            }
            // The engine makes the player's reference itself.
            None if g.0 == 0x14 => format!("PlayerRef [{g}]"),
            None => tr!("[{g}]: no form", "[{g}] — нет формы"),
        }
    }

    /// Drop what an edit made stale: the rows of type `sig` (all types for `None`) and the world, if it is a type
    /// that lies in it.
    fn touched(&mut self, sig: Option<Sig>) {
        self.looks += u64::from(sig.is_none_or(|s| actor::LOOKS.contains(&&s.0)));
        if sig.is_none_or(Session::in_world) {
            self.world = None;
        }
        self.uses.touched();
        match sig {
            // Cells show other forms' Editor IDs and names: those stay as they were until the type is rebuilt.
            Some(s) => {
                self.rows.remove(&s);
                if &s.0 == b"GMST" {
                    self.magic.take();
                    self.rows.clear();
                }
            }
            None => {
                self.rows.clear();
                self.magic.take();
            }
        }
    }
}
