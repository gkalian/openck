//! The parts every window is made of, so that they look the same everywhere: tables, tabs, the buttons under a dialog and
//! the dialogs that ask (docs/ck/form-windows.md#вид-элементов). Colours and sizes of the controls are in [`crate::dock::style`].

use eframe::egui::emath::GuiRounding as _;
use eframe::egui::{self, Button, Color32, Frame, Margin, Mesh, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, epaint, layers::ShapeIdx, pos2, vec2};

use crate::i18n::tl;

/// The size of OK and Cancel: 50 × 14 units of a dialog.
const PUSH: egui::Vec2 = vec2(75.0, 23.0);
/// How far the field of a list goes past what is in it: a point further than the stripes of its rows, not to lose its edge.
const PAST: egui::Vec2 = vec2(5.0, 2.0);

/// A rectangle lit from above.
pub fn shade(r: Rect, top: Color32, bottom: Color32) -> Shape {
    let mut m = Mesh::default();
    for (p, c) in [(r.left_top(), top), (r.right_top(), top), (r.right_bottom(), bottom), (r.left_bottom(), bottom)] {
        m.colored_vertex(p, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    Shape::mesh(m)
}

/// The colours of the header of a list.
pub fn header(dark: bool) -> (Color32, Color32) {
    if dark { (Color32::from_gray(35), Color32::from_gray(27)) } else { (Color32::from_gray(252), Color32::from_gray(240)) }
}

/// The field of a list with the strip of its header, `head` points high; no strip for zero.
fn field(ui: &Ui, r: Rect, head: f32) -> Shape {
    let v = ui.visuals();
    let r = r.expand2(PAST).round_ui();
    let edge = v.widgets.inactive.bg_stroke;
    let mut all = vec![epaint::RectShape::new(r, 0.0, v.extreme_bg_color, edge, StrokeKind::Inside).into()];
    if head > 0.0 {
        let strip = Rect::from_min_size(r.min, vec2(r.width(), head + PAST.y + 1.0)).shrink(1.0);
        let (top, bottom) = header(v.dark_mode);
        all.push(shade(strip, top, bottom));
        all.push(Shape::hline(strip.x_range(), strip.bottom() + 0.5, edge));
    }
    Shape::Vec(all)
}

/// The lines and stripes on the field of a list.
fn on_field(ui: &mut Ui) {
    let v = ui.visuals_mut();
    let dark = v.dark_mode;
    v.faint_bg_color = Color32::from_gray(if dark { 37 } else { 249 });
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_gray(if dark { 50 } else { 228 }));
}

/// A list that takes the rest of `ui`: to be called right before it.
pub fn list(ui: &mut Ui, head: f32) {
    let shape = field(ui, ui.available_rect_before_wrap(), head);
    ui.painter().add(shape);
    on_field(ui);
}

/// A list of this height, whatever is in it; the rows scroll.
pub fn list_of(ui: &mut Ui, head: f32, height: f32, add: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui(size, |ui| {
        list(ui, head);
        ui.set_min_height(height);
        add(ui);
    });
    ui.add_space(PAST.y);
}

/// A list as high as its rows are: `add` draws it.
pub fn short_list<R>(ui: &mut Ui, head: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let at: ShapeIdx = ui.painter().add(Shape::Noop);
    ui.add_space(PAST.y);
    let r = ui.scope(|ui| {
        on_field(ui);
        add(ui)
    });
    let rect = r.response.rect;
    let whole = Rect::from_min_max(rect.min, pos2(rect.left() + ui.available_width().max(rect.width()), rect.bottom().max(rect.top() + 18.0)));
    ui.painter().set(at, field(ui, whole, head));
    ui.add_space(PAST.y);
    r.inner
}

/// A line of a list, also after a checkbox or a mark: it takes the rest of the line, and a long text is cut.
pub fn row(ui: &mut Ui, on: bool, text: impl Into<egui::WidgetText>) -> Response {
    ui.vertical(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.selectable_label(on, text)
    })
    .inner
}

/// A button under a dialog.
pub fn push(ui: &mut Ui, text: &'static str) -> Response {
    push_if(ui, true, text)
}

pub fn push_if(ui: &mut Ui, on: bool, text: &'static str) -> Response {
    ui.add_enabled(on, Button::new(tl(text)).min_size(PUSH))
}

/// The row of buttons under a dialog, in the middle as in the CK.
pub fn buttons<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(6.0);
    let id = ui.id().with("buttons");
    let was = ui.data(|d| d.get_temp::<f32>(id));
    // The width of what stands above: a dialog is as wide as its text.
    let whole = ui.min_rect().width();
    let r = ui.horizontal(|ui| {
        // Their own width is known from the frame before.
        ui.add_space(((whole - was.unwrap_or(0.0)) / 2.0).max(0.0));
        let left = ui.cursor().left();
        let r = add(ui);
        (r, ui.min_rect().right() - left)
    });
    if was != Some(r.inner.1) {
        ui.data_mut(|d| d.insert_temp(id, r.inner.1));
        ui.ctx().request_repaint();
    }
    ui.add_space(4.0);
    r.inner.0
}

/// A dialog over everything, with a title like that of a window.
pub fn dialog<R>(ctx: &egui::Context, id: &str, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut out = None;
    dialog_of(ctx, id, title, None, |ui| out = Some(add(ui)));
    out.unwrap()
}

/// Whether a reference is being pointed at in the Render Window.
pub fn aiming() -> egui::Id {
    egui::Id::new("a reference is being pointed at")
}

/// The same; of a given size it has no margins, as a window at the CK's places. `true`: Esc.
pub fn dialog_of(ctx: &egui::Context, id: &str, title: &str, size: Option<egui::Vec2>, add: impl FnOnce(&mut Ui)) -> bool {
    let style = ctx.style();
    let v = &style.visuals;
    let frame = Frame::NONE.fill(v.window_fill).stroke(v.window_stroke).shadow(v.window_shadow);
    let (width, least, margin) = match size {
        Some(s) => (s.x, s.x, Margin::ZERO),
        None => (560.0, 260.0, Margin { left: 16, right: 16, top: 12, bottom: 8 }),
    };
    let place = egui::Id::new((id, "place"));
    let body = |ui: &mut Ui| {
            let back = ui.painter().add(Shape::Noop);
            ui.set_max_width(width + 12.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let bar = ui.allocate_exact_size(vec2(least, 24.0), Sense::hover()).0;
            let r = Frame::NONE.inner_margin(margin).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.set_min_width(least);
                let Some(s) = size else { return add(ui) };
                let most = ctx.screen_rect().height() - 24.0 - 8.0;
                if s.y <= most {
                    ui.set_min_height(s.y);
                    return add(ui);
                }
                // A dialog of the CK that is higher than the window: with a scroll bar.
                ui.set_min_width(s.x + 12.0);
                ui.set_min_height(most);
                egui::ScrollArea::vertical().max_height(most).auto_shrink([false, false]).show(ui, add);
            });
            let bar = Rect::from_min_max(bar.min, pos2(r.response.rect.right(), bar.bottom()));
            let v = ui.visuals();
            ui.painter().set(back, epaint::RectShape::filled(bar, 0.0, v.widgets.open.weak_bg_fill));
            ui.painter().text(bar.center(), egui::Align2::CENTER_CENTER, title, egui::FontId::proportional(12.0), v.text_color());
    };
    // While a reference is being pointed at, the dialog stays as in the CK, takes nothing and can be moved aside.
    if ctx.data(|d| d.get_temp::<bool>(aiming())).unwrap_or(false) {
        let at = ctx.data(|d| d.get_temp::<egui::Pos2>(place)).unwrap_or(pos2(40.0, 60.0));
        egui::Area::new(egui::Id::new((id, "aside"))).order(egui::Order::Foreground).default_pos(at).movable(true).show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.disable();
                body(ui);
            });
        });
        return false;
    }
    let r = egui::Modal::new(egui::Id::new(id)).frame(frame).show(ctx, body);
    ctx.data_mut(|d| d.insert_temp(place, r.response.rect.min));
    // A click beside it would lose what is typed.
    r.should_close() && !r.backdrop_response.clicked()
}

/// A small level of a texture, not more than about `side` pixels.
pub fn dds(file: &[u8], side: u32) -> Option<egui::ColorImage> {
    let d = openck_mesh::dds::Dds::parse(file).ok()?;
    let mip = (0..d.mip_count.max(1)).find(|m| (d.width.max(d.height)) >> m <= side).unwrap_or(0);
    let i = d.decode(file, 0, mip).ok()?;
    Some(egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba))
}

/// The height of the row of tabs.
pub const TAB: f32 = 22.0;

/// A row of tabs over the width of `ui`.
pub fn tab_row(ui: &mut Ui, names: &[String], cur: &mut usize) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), TAB), Sense::hover());
    tabs(ui, row, names, cur);
    ui.add_space(4.0);
}

/// The row of tabs: the chosen one is blue, as the CK's; arrows appear when they do not fit.
pub fn tabs(ui: &mut Ui, row: Rect, names: &[String], cur: &mut usize) {
    let id = ui.id().with("tabs");
    let font = egui::TextStyle::Body.resolve(ui.style());
    let blue = Color32::from_rgb(0, 120, 215);
    let ink = ui.visuals().widgets.inactive.fg_stroke.color;
    let all: Vec<_> = names.iter().map(|n| ui.painter().layout_no_wrap(n.clone(), font.clone(), Color32::PLACEHOLDER)).collect();
    let widths: Vec<f32> = all.iter().map(|g| (g.size().x + 14.0).round()).collect();
    let total: f32 = widths.iter().sum();
    let arrows = if total > row.width() { 34.0 } else { 0.0 };
    let room = row.width() - arrows;
    let (mut shift, last) = ui.data(|d| d.get_temp::<(f32, usize)>(id)).unwrap_or((0.0, usize::MAX));
    if last != *cur {
        // The chosen one comes into view.
        let x: f32 = widths[..*cur].iter().sum();
        shift = shift.min(x).max(x + widths[*cur] - room);
    }
    let shown = *cur;
    let clip = Rect::from_min_size(row.min, vec2(room, row.height()));
    let p = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    let mut x = row.left() - shift;
    for (i, (g, w)) in all.into_iter().zip(&widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, row.top()), vec2(*w, row.height() - 2.0));
        x += w;
        let seen = r.intersect(clip);
        if seen.width() <= 0.0 {
            continue;
        }
        let resp = ui.interact(seen, id.with(i), Sense::click());
        if resp.clicked() {
            *cur = i;
        }
        if i == shown {
            p.rect_filled(r, 0.0, blue);
        } else if resp.hovered() {
            p.rect_filled(r, 0.0, blue.gamma_multiply(0.25));
        }
        let color = if i == shown { Color32::WHITE } else { ink };
        p.galley((r.center() - g.size() / 2.0).round(), g, color);
    }
    ui.painter().hline(row.x_range(), row.bottom() - 1.0, Stroke::new(2.0_f32, blue));
    if arrows > 0.0 {
        for k in 0..2 {
            let r = Rect::from_min_size(pos2(row.right() - arrows + 1.0 + 16.5 * k as f32, row.top() + 1.0), vec2(16.0, row.height() - 5.0));
            let to = if k == 0 { -1.0 } else { 1.0 };
            if ui.put(r, Button::new("").min_size(r.size())).clicked() {
                shift += 80.0 * to;
            }
            let c = r.center();
            let tip = vec![c + vec2(2.0 * to, 0.0), c + vec2(-1.5 * to, -3.5), c + vec2(-1.5 * to, 3.5)];
            ui.painter().add(Shape::convex_polygon(tip, ink, Stroke::NONE));
        }
    }
    ui.data_mut(|d| d.insert_temp(id, (shift.clamp(0.0, (total - room).max(0.0)), *cur)));
}
