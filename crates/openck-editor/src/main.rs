//! OpenCK: the editor window (docs/decisions/0015-interface.md). The data work is done by `openck-session`;
//! here are only the widgets.

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod archive;
mod batch;
mod categories;
mod categorize;
mod cells;
mod columns;
mod combat_dialogs;
mod commands;
mod crash;
mod data;
mod dialogs;
mod dock;
mod faction;
mod faction_dialogs;
mod fields;
mod height;
mod height_solid;
mod conditions;
mod dialogue_window;
mod story_window;
mod follow;
mod forms;
mod fragments;
mod effect_dialogs;
mod knobs;
mod item_dialogs;
mod item_list;
mod items;
mod layout;
mod list_box;
#[cfg(test)]
mod made_game;
mod look;
mod magic_dialogs;
mod model_pane;
mod microphone;
mod model_window;
mod actor;
mod animation_pages;
mod attacks;
mod actor_dialogs;
mod outdoor_dialogs;
mod outdoor_knobs;
mod default_objects;
mod idle;
mod idle_menu;
mod nav_jobs;
mod node;
mod tree_dialogs;
mod tree_drag;
mod package;
mod package_dialogs;
mod quest;
mod quest_dialogs;
mod quest_tabs;
mod rule_dialogs;
mod rule_knobs;
mod scene;
mod scene_dialogs;
mod scene_list;
mod script_check;
mod script_editor;
mod scripts;
mod service_forms;
mod settings_window;
mod sky_dialogs;
mod sky_knobs;
mod sound_dialogs;
mod spell_effects;
mod world_dialogs;
mod lod_window;
mod race;
mod race_dialogs;
mod ref_pick;
mod reference;
mod reverb;
mod reference_dialogs;
mod region_window;
mod i18n;
mod objects;
mod page_dialogs;
mod page_knobs;
mod papyrus;
mod perk;
mod perk_dialogs;
mod person;
mod portrait;
mod preview;
mod render;
mod render_window;
mod report_window;
mod settings;
mod sound;
mod things;
mod toolbar;
mod tools;
mod unload_event;
mod use_info;
mod voice_take;
mod world_tools;

use eframe::egui;

fn main() {
    let st = settings::Settings::load();
    i18n::set_ru(st.ru);
    let args = match app::Args::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            rfd::MessageDialog::new().set_title("OpenCK").set_description(e).show();
            return;
        }
    };
    crash::install(args.screenshot.is_some());
    crash::crumb("start");
    i18n::set_ru(args.lang.unwrap_or(st.ru));
    egui::widgets::color_picker::set_translator(i18n::color_tr);
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([st.win_w, st.win_h])
            .with_min_inner_size([800.0, 500.0])
            .with_title(format!("OpenCK {}", env!("CARGO_PKG_VERSION"))),
        // MFRCS: no vsync, frames are drawn on demand.
        vsync: false,
        ..Default::default()
    };
    let r = eframe::run_native("OpenCK", opts, Box::new(move |cc| Ok(Box::new(app::App::new(cc, st, args)))));
    if let Err(e) = r {
        crash::log(&format!("eframe: {e}"));
    }
}
