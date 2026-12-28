# vendor

Copies of `egui` 0.31.1 and `egui-winit` 0.31.1 with the MFRCS patches (MFR Construction Set 3.7.2, © 2026 aL, MIT),
and a copy of `epaint` 0.31.1 with our patches only,
connected through `[patch.crates-io]` in the root `Cargo.toml`. They are not workspace members (`exclude`): clippy and the
tests do not go through them. The egui licenses (MIT OR Apache-2.0) are next to them.

The patches are marked `MFRCS` in the code:

- `egui/src/input_state/mod.rs`: a double click counts only at the same spot, as in Windows (quick clicks on
  different rows of a list are separate clicks).
- `egui/src/widgets/color_picker.rs`: `set_translator` translates the colour picker tooltips.
- `egui-winit/src/lib.rs`: keep the modifier snapshot when focus moves between windows.

Our own patches are marked `OpenCK`; with the default `Visuals` nothing changes:

- `egui/src/style.rs`: `Visuals::shade` (how much lighter the top of a button is than its bottom, with the light line under it)
  and `Visuals::number_fields` (a `DragValue` looks like an edit field).
- `egui/src/widgets/{button,checkbox,drag_value}.rs`, `egui/src/containers/combo_box.rs`: draw by them; the arrow of a
  drop-down list is small when the corners are square.
- `egui/src/style.rs`: `Visuals::wide_rows`; by it `egui/src/widgets/selected_label.rs` fills the whole line in a vertical layout,
  without an edge, as a row of a Windows list.
- `egui/src/containers/window.rs`: `Window::pad` sets the margins inside a window.
- `epaint/src/text/hinted.rs` with `font.rs` and `fonts.rs`: `FontTweak::hinted` fits the letters to the pixels by the instructions of the font
  ([skrifa](https://github.com/googlefonts/fontations)), with whole pixels between them, as in Windows. Off by default.
- `epaint/src/image.rs`: the coverage of a pixel is raised to the power 0.75, not 0.55, with which dark text on light looked bold.
  This one changes every font.

Updating egui means moving the patches by hand (search for `MFRCS` and `OpenCK`). The decision is in docs/decisions/0015-interface.md.
