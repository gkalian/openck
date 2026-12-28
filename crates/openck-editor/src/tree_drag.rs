//! Dragging lines of a tree: where on a line one is dropped and what is drawn for it, as in the trees of the CK.

use eframe::egui::{self, Id, Rect, Response, Ui};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    Before,
    After,
    Into,
}

/// The halves of a line with something under it, the thirds of one without.
fn zone(r: Rect, y: f32, full: bool) -> Zone {
    let (up, h) = (r.bottom() - y, r.height());
    match full {
        true if up < h / 2.0 => Zone::After,
        true => Zone::Before,
        false if up < h / 3.0 => Zone::After,
        false if up < h * 2.0 / 3.0 => Zone::Into,
        false => Zone::Before,
    }
}

/// Call for every line that is drawn: `Some` when another line was dropped on this one.
pub fn line<K: Clone + PartialEq + Send + Sync + 'static>(ui: &mut Ui, tree: Id, hit: &Response, key: &K, full: bool, can: bool) -> Option<(K, Zone)> {
    if can && hit.interact(egui::Sense::click_and_drag()).drag_started_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(tree, key.clone()));
    }
    let held = ui.data(|d| d.get_temp::<K>(tree))?;
    let at = ui.input(|i| i.pointer.interact_pos()).filter(|p| hit.rect.contains(*p) && ui.clip_rect().contains(*p))?;
    if held == *key {
        return None;
    }
    let (z, r) = (zone(hit.rect, at.y, full), hit.rect);
    let s = egui::Stroke::new(2.0_f32, ui.visuals().selection.bg_fill);
    match z {
        Zone::Before => _ = ui.painter().hline(r.x_range(), r.top(), s),
        Zone::After => _ = ui.painter().hline(r.x_range(), r.bottom() - 1.0, s),
        Zone::Into => _ = ui.painter().rect_stroke(r, 0.0, s, egui::StrokeKind::Inside),
    }
    ui.input(|i| i.pointer.primary_released()).then_some((held, z))
}

/// Call after the lines, inside the scroll area: the tree goes on under a line held at its edge.
pub fn done<K: Clone + Send + Sync + 'static>(ui: &mut Ui, tree: Id) {
    if ui.data(|d| d.get_temp::<K>(tree)).is_none() {
        return;
    }
    if !ui.input(|i| i.pointer.primary_down()) {
        return ui.data_mut(|d| d.remove::<K>(tree));
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let r = ui.clip_rect();
    let Some(p) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let d = if p.y < r.top() + 10.0 {
        8.0
    } else if p.y > r.bottom() - 10.0 {
        -8.0
    } else {
        return;
    };
    ui.scroll_with_delta(egui::vec2(0.0, d));
    ui.ctx().request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_of_a_line() {
        let r = Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(50.0, 18.0));
        assert_eq!([101.0, 108.0, 110.0, 117.0].map(|y| zone(r, y, true)), [Zone::Before, Zone::Before, Zone::After, Zone::After]);
        assert_eq!([101.0, 108.0, 110.0, 117.0].map(|y| zone(r, y, false)), [Zone::Before, Zone::Into, Zone::Into, Zone::After]);
    }

    /// A line of a scrolled list is pulled with the mouse to another one, and a click is still a click.
    #[test]
    fn the_mouse_carries_a_line() {
        let ctx = egui::Context::default();
        let mut clicked = Vec::new();
        let mut got = Vec::new();
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 200.0))), ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let id = Id::new("tree");
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 18.0, 50, |ui, rows| {
                        for i in rows {
                            let (_, hit) = ui.allocate_exact_size(egui::vec2(150.0, 18.0), egui::Sense::click());
                            if hit.clicked() {
                                clicked.push(i);
                            }
                            got.extend(line(ui, id, &hit, &i, false, i > 0).map(|(from, z)| (from, i, z)));
                        }
                        done::<usize>(ui, id);
                    });
                });
            });
        };
        let at = |line: usize, y: f32| egui::pos2(40.0, line as f32 * 18.0 + y);
        let press = |p, pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        // The root is not to be moved; the thirds of a line are three places.
        for (from, to, y) in [(2, 5, 9.0), (5, 1, 2.0), (1, 4, 16.0), (0, 3, 9.0), (3, 3, 9.0)] {
            frame(vec![egui::Event::PointerMoved(at(from, 9.0))]);
            frame(vec![press(at(from, 9.0), true)]);
            for k in 1..=4 {
                let p = at(from, 9.0) + (at(to, y) - at(from, 9.0)) * (k as f32 / 4.0);
                frame(vec![egui::Event::PointerMoved(p)]);
            }
            frame(vec![press(at(to, y), false)]);
            frame(vec![]);
        }
        assert_eq!(got, [(2, 5, Zone::Into), (5, 1, Zone::Before), (1, 4, Zone::After)]);
        assert_eq!(clicked, [3]);
    }
}
