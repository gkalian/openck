//! The table of the CK's windows (`SysListView32`): a header that sorts, columns to pull, lines down to the bottom,
//! the menu of the right button, Ins and Del (docs/ck/form-windows.md#таблицы).

use eframe::egui::{self, Color32, FontId, Id, Key, Rect, Sense, Shape, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use openck_esp::Sig;
use openck_plugins::GlobalId;

use crate::i18n::tl;

pub const HEADER: f32 = 24.0;
pub const ROW: f32 = 17.0;
const BAR: f32 = 10.0;

/// A column: the title, its share of the width and whether the text stands in the middle.
#[derive(Clone, Copy)]
pub struct Col {
    pub title: &'static str,
    pub share: f32,
    pub center: bool,
}

#[derive(Default)]
pub struct Cell {
    pub text: String,
    /// The icon of a form type before the text.
    pub icon: Option<Sig>,
    pub color: Option<Color32>,
}

impl From<String> for Cell {
    fn from(text: String) -> Cell {
        Cell { text, ..Cell::default() }
    }
}

/// What the menu of the right button and the keys do.
#[derive(Clone, Copy, Default)]
pub struct Can {
    /// New elements by kind; empty is none.
    pub new: &'static [&'static str],
    pub delete: bool,
    pub open: bool,
    /// The column the rows are sorted by until a click on another; the CK shows no arrow for it.
    pub sort: Option<usize>,
    /// A menu instead of the usual one: the names, empty for a line, and whether a row is needed.
    pub menu: Option<&'static [(&'static str, bool)]>,
    /// More items under the usual ones; the chosen one is in `Out::more`.
    pub extra: &'static [(&'static str, bool)],
    /// Left and Right move the row in the list.
    pub shift: bool,
    /// The order is that of the record: the header does not sort.
    pub fixed: bool,
}

#[derive(Default)]
pub struct Out {
    /// The chosen row after this frame.
    pub row: usize,
    pub new: Option<usize>,
    pub delete: Option<usize>,
    /// A click on a cell of the row that was already chosen, with its column and place: the caller may edit it there.
    pub again: Option<(usize, usize, Rect)>,
    /// A double click or Open in the menu.
    pub open: Option<usize>,
    /// A form was dropped here from the Object Window.
    pub dropped: Option<GlobalId>,
    pub rect: Option<Rect>,
    /// The number of what was chosen in the menu of the list's own.
    pub more: Option<usize>,
    /// To the end or to the beginning.
    pub shift: Option<bool>,
}

#[derive(Clone, Default)]
struct State {
    shares: Vec<f32>,
    /// The column it is sorted by and whether from the end.
    sort: Option<(usize, bool)>,
    /// By a click.
    clicked: bool,
    /// The chosen row and the scrolling after the last frame.
    row: Option<usize>,
    top: f32,
    /// The list was the last to be clicked. The focus itself does not tell: a press on a row takes it from the area under
    /// the rows before the click is over.
    focused: bool,
}

/// Numbers as numbers, the rest without case.
fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    let n = |t: &str| t.trim_end_matches([' ', '%']).parse::<f64>().ok();
    match (n(a), n(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

fn write(ui: &Ui, rect: Rect, text: &str, font: &FontId, color: Color32, center: bool) {
    if text.is_empty() || rect.width() < 4.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font.clone(), color);
    job.wrap = egui::text::TextWrapping { max_width: rect.width(), max_rows: 1, break_anywhere: true, ..Default::default() };
    let g = ui.fonts(|f| f.layout_job(job));
    let x = if center { rect.center().x - g.size().x / 2.0 } else { rect.left() };
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(pos2(x, rect.center().y - g.size().y / 2.0).round(), g, color);
}

/// Where to scroll for line `k` to be seen, if it is not.
fn reveal(k: usize, top: f32, height: f32) -> Option<f32> {
    let y = k as f32 * ROW;
    (y < top || y + ROW > top + height).then(|| (y - (height - ROW) / 2.0).max(0.0))
}

#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut Ui, id: Id, size: Vec2, cols: &[Col], n: usize, row: usize, can: Can, cell: &mut dyn FnMut(usize, usize) -> Cell) -> Out {
    let mut out = Out { row, ..Out::default() };
    let (rect, _) = ui.allocate_exact_size(size.max(vec2(40.0, HEADER + ROW)), Sense::hover());
    out.rect = Some(rect);
    let mut st = ui.data(|d| d.get_temp::<State>(id)).filter(|s| s.shares.len() == cols.len()).unwrap_or_else(|| State {
        shares: cols.iter().map(|c| c.share).collect(),
        sort: can.sort.map(|c| (c, false)),
        clicked: false,
        row: None,
        top: 0.0,
        focused: false,
    });
    let enabled = ui.is_enabled();
    let v = ui.visuals().clone();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let (text, line) = (v.widgets.inactive.fg_stroke.color, if v.dark_mode { Color32::from_gray(50) } else { Color32::from_gray(228) });
    let border = v.widgets.inactive.bg_stroke;
    ui.painter().rect(rect, 0.0, v.extreme_bg_color, border, egui::StrokeKind::Inside);
    let inner = rect.shrink(1.0);
    let area = Rect::from_min_max(pos2(inner.left(), inner.top() + HEADER), inner.max);
    let full = (inner.width() - BAR).max(10.0);

    // The header: a click sorts, the edges are pulled.
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), HEADER));
    let (top, bottom) = crate::look::header(v.dark_mode);
    ui.painter().add(crate::look::shade(head, top, bottom));
    ui.painter().hline(head.x_range(), head.bottom() - 0.5, border);
    let mut edges = vec![inner.left()];
    for i in 0..cols.len() {
        let x = edges[i];
        let w = (st.shares[i] * full).max(4.0);
        let end = (x + w).round();
        let r = Rect::from_min_max(pos2(x, head.top()), pos2(end.min(inner.right()), head.bottom()));
        if r.width() > 0.0 {
            let click = ui.interact(r.shrink2(vec2(4.0, 0.0)), id.with(("head", i)), Sense::click());
            if click.clicked() && !can.fixed {
                st.sort = Some((i, st.sort.is_some_and(|s| s == (i, false))));
                st.clicked = true;
            }
            if click.hovered() && enabled {
                ui.painter().rect_filled(r, 0.0, Color32::from_white_alpha(8));
            }
            let title = tl(cols[i].title);
            write(ui, r.shrink2(vec2(5.0, 0.0)), title, &font, text, cols[i].center);
            if let Some((_, back)) = st.sort.filter(|s| s.0 == i && st.clicked) {
                let c = pos2(r.center().x, r.top() + 4.0);
                let d = if back { 2.5 } else { -2.5 };
                ui.painter().add(Shape::convex_polygon(vec![c + vec2(-4.0, -d / 2.0), c + vec2(4.0, -d / 2.0), c + vec2(0.0, d)], text, Stroke::NONE));
            }
            let pull = Rect::from_x_y_ranges(end - 3.0..=end + 3.0, head.y_range());
            let pull = ui.interact(pull, id.with(("edge", i)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if pull.dragged() {
                st.shares[i] = (st.shares[i] + pull.drag_delta().x / full).max(12.0 / full);
            }
        }
        edges.push(end);
    }

    let mut order: Vec<usize> = (0..n).collect();
    if let Some((c, back)) = st.sort {
        let keys: Vec<String> = (0..n).map(|i| cell(i, c).text).collect();
        order.sort_by(|&a, &b| compare(&keys[a], &keys[b]));
        if back {
            order.reverse();
        }
    }

    // The rows, over an area that takes the clicks past them.
    let bg = ui.interact(area, id.with("area"), Sense::click());
    let focused = bg.has_focus();
    let mut pointed = None;
    let mut menu = bg.clone();
    let mut jump = None;
    if focused && enabled {
        ui.memory_mut(|m| m.set_focus_lock_filter(bg.id, egui::EventFilter { vertical_arrows: true, horizontal_arrows: can.shift, ..Default::default() }));
        let press = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let at = order.iter().position(|&i| i == out.row);
        if press(Key::ArrowDown) && at.map_or(0, |i| i + 1) < n {
            jump = Some(at.map_or(0, |i| i + 1));
        }
        if press(Key::ArrowUp)
            && let Some(i) = at.filter(|i| *i > 0)
        {
            jump = Some(i - 1);
        }
        if press(Key::Insert) && !can.new.is_empty() {
            out.new = Some(0);
        }
        if press(Key::Delete) && can.delete && out.row < n {
            out.delete = Some(out.row);
        }
        if can.shift && press(Key::ArrowLeft) {
            out.shift = Some(false);
        }
        if can.shift && press(Key::ArrowRight) {
            out.shift = Some(true);
        }
        if let Some(j) = jump {
            out.row = order[j];
        }
    }
    let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    // The caller may be a place of a dialog, with its size as the least size of a control.
    child.spacing_mut().item_spacing = Vec2::ZERO;
    child.spacing_mut().interact_size = vec2(0.0, 0.0);
    let lines = |ui: &Ui, y: f32| ui.painter().hline(area.x_range(), y - 0.5, Stroke::new(1.0_f32, line));
    let mut end = area.top();
    // A row chosen by somebody else, as when a window opens, is brought into view.
    let mut scroll = egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]);
    if st.row != Some(row)
        && let Some(k) = order.iter().position(|&i| i == row)
        && let Some(top) = reveal(k, st.top, area.height())
    {
        scroll = scroll.vertical_scroll_offset(top);
    }
    let shown = scroll.show_rows(&mut child, ROW, n, |ui, range| {
        for k in range {
            let i = order[k];
            let r = Rect::from_min_size(pos2(area.left(), ui.cursor().top()), vec2(area.width(), ROW));
            ui.allocate_exact_size(vec2(full, ROW), Sense::hover());
            let resp = ui.interact(r, id.with(("row", i)), Sense::click());
            if resp.clicked()
                && st.focused
                && i == row
                && let Some(x) = resp.interact_pointer_pos().map(|p| p.x)
                && let Some(c) = (0..cols.len()).find(|c| (edges[*c]..edges[c + 1]).contains(&x))
            {
                out.again = Some((i, c, Rect::from_x_y_ranges(edges[c]..=edges[c + 1].min(area.right()), r.y_range())));
            }
            if resp.clicked() || resp.secondary_clicked() {
                out.row = i;
                bg.request_focus();
            }
            if resp.double_clicked() {
                out.open = Some(i);
            }
            if jump == Some(k) {
                ui.scroll_to_rect(r, None);
            }
            if i == out.row {
                let fill = if focused { v.selection.bg_fill } else if v.dark_mode { Color32::from_gray(58) } else { Color32::from_gray(217) };
                ui.painter().rect_filled(r, 0.0, fill);
            }
            let ink = if i == out.row && focused { Color32::WHITE } else { text };
            for (c, col) in cols.iter().enumerate() {
                let x = cell(i, c);
                let mut at = Rect::from_min_max(pos2(edges[c], r.top()), pos2(edges[c + 1].min(area.right()), r.bottom())).shrink2(vec2(4.0, 0.0));
                if let Some(sig) = x.icon {
                    crate::toolbar::form_icon(ui, Rect::from_min_size(at.min + vec2(0.0, 0.5), Vec2::splat(16.0)), sig);
                    at.min.x += 18.0;
                }
                write(ui, at, &x.text, &font, x.color.unwrap_or(ink), col.center);
            }
            lines(ui, r.bottom());
            end = r.bottom();
            if resp.context_menu_opened() || resp.secondary_clicked() {
                pointed = Some(i);
                menu = resp.clone();
            }
        }
    });
    while end + ROW < area.bottom() {
        end += ROW;
        lines(ui, end);
    }
    for x in edges.iter().skip(1).filter(|x| **x < area.right()) {
        ui.painter().vline(*x - 0.5, area.y_range(), Stroke::new(1.0_f32, line));
        ui.painter().vline(*x - 0.5, head.y_range().shrink(1.0), border);
    }
    if bg.clicked() {
        bg.request_focus();
    }
    if let Some(all) = can.menu.filter(|_| enabled) {
        menu.context_menu(|ui| {
            for (k, (name, row)) in all.iter().enumerate() {
                if name.is_empty() {
                    ui.separator();
                } else if ui.add_enabled(!row || pointed.is_some(), egui::Button::new(tl(name))).clicked() {
                    out.more = Some(k);
                    ui.close_menu();
                }
            }
        });
    } else if enabled && (can.delete || can.open || !can.new.is_empty() || !can.extra.is_empty()) {
        menu.context_menu(|ui| {
            let item = |ui: &mut Ui, on: bool, t: &'static str| {
                let hit = ui.add_enabled(on, egui::Button::new(tl(t))).clicked();
                if hit {
                    ui.close_menu();
                }
                hit
            };
            for (k, t) in can.new.iter().enumerate() {
                if item(ui, true, t) {
                    out.new = Some(k);
                }
            }
            if can.open && item(ui, pointed.is_some(), "Open") {
                out.open = pointed;
            }
            if can.delete && item(ui, pointed.is_some(), "Delete") {
                out.delete = pointed;
            }
            for (k, (t, row)) in can.extra.iter().enumerate() {
                if item(ui, !row || pointed.is_some(), t) {
                    out.more = Some(k);
                }
            }
        });
    }
    if enabled && ui.rect_contains_pointer(rect) && ui.input(|i| i.pointer.any_released()) {
        out.dropped = egui::DragAndDrop::take_payload::<GlobalId>(ui.ctx()).map(|g| *g);
    }
    st.row = Some(out.row);
    st.top = shown.state.offset.y;
    if bg.has_focus() {
        st.focused = true;
    } else if ui.memory(|m| m.focused().is_some()) || ui.input(|i| i.pointer.any_pressed() && !i.pointer.interact_pos().is_some_and(|p| area.contains(p))) {
        st.focused = false;
    }
    ui.data_mut(|d| d.insert_temp(id, st));
    out
}

/// A cell being typed in its row; it opens a little after the click, for that may be the first of two.
#[derive(Clone)]
struct Typed {
    who: GlobalId,
    text: String,
    at: Rect,
    since: f64,
    open: bool,
}

/// The field over a cell: `start` begins the typing, `stop` ends it without a result. What was typed for whom, once it
/// is done; Escape leaves all as it was.
pub fn typed(ui: &mut Ui, id: egui::Id, start: Option<(GlobalId, String, Rect)>, stop: bool) -> Option<(GlobalId, String)> {
    const WAIT: f64 = 0.35;
    let id = id.with("typed");
    let now = ui.input(|i| i.time);
    let mut cur = ui.data(|d| d.get_temp::<Typed>(id)).filter(|_| !stop);
    if let Some((who, text, at)) = start.filter(|_| !stop) {
        cur = Some(Typed { who, text, at, since: now, open: false });
    }
    let mut done = None;
    if let Some(r) = &mut cur {
        if now - r.since < WAIT {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        } else {
            let edit = ui.put(r.at, egui::TextEdit::singleline(&mut r.text).id(id.with("text")).margin(vec2(4.0, 1.0)));
            if !r.open {
                edit.request_focus();
            }
            r.open = true;
            if edit.lost_focus() {
                done = (!ui.input(|i| i.key_pressed(egui::Key::Escape))).then(|| (r.who, r.text.clone()));
                cur = None;
            }
        }
    }
    ui.data_mut(|d| match cur {
        Some(r) => {
            d.insert_temp(id, r);
        }
        None => d.remove::<Typed>(id),
    });
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The field opens a little after the click; Enter gives what was typed, Escape and a double click give nothing.
    #[test]
    fn typed_in_a_cell() {
        let ctx = egui::Context::default();
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::default() };
        let mut time = 0.0;
        let mut frame = |start: bool, stop: bool, events: Vec<egui::Event>| {
            time += 0.2;
            let input = egui::RawInput { time: Some(time), events, screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))), ..Default::default() };
            let mut got = None;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let start = start.then(|| (GlobalId(5), "Old".to_string(), Rect::from_min_size(pos2(10.0, 10.0), vec2(120.0, 18.0))));
                    got = typed(ui, Id::new("list"), start, stop).or(got.take());
                });
            });
            got
        };
        for (end, want) in [(Key::Enter, Some((GlobalId(5), "OldX".to_string()))), (Key::Escape, None)] {
            assert_eq!(frame(true, false, vec![]), None);
            for _ in 0..3 {
                assert_eq!(frame(false, false, vec![]), None);
            }
            assert_eq!(frame(false, false, vec![key(Key::End), egui::Event::Text("X".into())]), None);
            assert_eq!(frame(false, false, vec![key(end)]), want);
            assert_eq!(frame(false, false, vec![key(Key::Enter)]), None);
        }
        frame(true, false, vec![]);
        frame(false, true, vec![]);
        for _ in 0..3 {
            assert_eq!(frame(false, false, vec![egui::Event::Text("X".into()), key(Key::Enter)]), None);
        }
    }

    #[test]
    fn numbers_sort_as_numbers() {
        let mut v = ["10", "9", "100.00 %", "-1"];
        v.sort_by(|a, b| compare(a, b));
        assert_eq!(v, ["-1", "9", "10", "100.00 %"]);
        let mut v = ["b", "A", "c"];
        v.sort_by(|a, b| compare(a, b));
        assert_eq!(v, ["A", "b", "c"]);
    }

    #[test]
    fn only_a_row_out_of_sight_scrolls() {
        let height = 10.0 * ROW;
        assert_eq!((reveal(0, 0.0, height), reveal(9, 0.0, height), reveal(7, 5.0 * ROW, height)), (None, None, None));
        assert_eq!(reveal(100, 0.0, height), Some(95.5 * ROW));
        assert_eq!(reveal(1, 50.0 * ROW, height), Some(0.0));
    }

    /// Down in a table with nothing chosen goes to the first shown row, Up to none.
    #[test]
    fn keys_from_nothing() {
        let ctx = egui::Context::default();
        let mut row = usize::MAX;
        let frame = |row: &mut usize, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::Area::new(Id::new("a")).fixed_pos(pos2(0.0, 0.0)).show(ctx, |ui| {
                    let cols = [Col { title: "Name", share: 1.0, center: false }];
                    *row = show(ui, Id::new("t"), vec2(300.0, 200.0), &cols, 3, *row, Can::default(), &mut |r, _| r.to_string().into()).row;
                });
            });
        };
        let at = pos2(50.0, 190.0);
        let mouse = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        // An area only measures itself in its first frame.
        frame(&mut row, Vec::new());
        frame(&mut row, vec![egui::Event::PointerMoved(at)]);
        frame(&mut row, vec![mouse(true)]);
        frame(&mut row, vec![mouse(false)]);
        // The arrows belong to the table from the frame after the click.
        frame(&mut row, Vec::new());
        frame(&mut row, vec![key(Key::ArrowUp)]);
        assert_eq!(row, usize::MAX);
        frame(&mut row, vec![key(Key::ArrowDown)]);
        assert_eq!(row, 0);
        frame(&mut row, vec![key(Key::ArrowDown)]);
        assert_eq!(row, 1);
    }

    /// The first frames: nothing is chosen by itself, and the size is what was asked for.
    #[test]
    fn stays_as_it_is() {
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let cols = [Col { title: "Count", share: 0.2, center: true }, Col { title: "Object", share: 0.8, center: false }];
                    let can = Can { new: &["New"], delete: true, open: true, ..Can::default() };
                    let o = show(ui, Id::new("t"), vec2(300.0, 200.0), &cols, 3, 1, can, &mut |r, c| format!("{r}{c}").into());
                    assert_eq!((o.row, o.new, o.delete, o.open), (1, None, None, None));
                    assert_eq!(o.rect.unwrap().size(), vec2(300.0, 200.0));
                });
            });
        }
    }
}
