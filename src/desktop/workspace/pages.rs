use eframe::egui;
use std::rc::{Rc, Weak};

// Snippet cards have different heights (one to five preview lines). Reserve space
// for whole offscreen pages without formatting their text. Keep measured heights
// for the current query only; never retain snippet content or a past result list.
const ROWS: usize = 12;

pub(super) struct Layout {
    pub reveal: Option<usize>,
    pub estimated_row_height: f32,
}

pub(super) struct Pages<T> {
    list: Option<Weak<[T]>>,
    heights: Vec<f32>,
}

impl<T> Default for Pages<T> {
    fn default() -> Self {
        Self {
            list: None,
            heights: Vec::new(),
        }
    }
}

impl<T> Pages<T> {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        list: &Rc<[T]>,
        layout: Layout,
        mut row: impl FnMut(&mut egui::Ui, &T),
    ) {
        let Layout {
            reveal,
            estimated_row_height,
        } = layout;
        let key = Rc::downgrade(list);
        if !self.list.as_ref().is_some_and(|old| old.ptr_eq(&key)) {
            self.list = Some(key);
            self.heights.clear();
            self.heights.extend(
                list.chunks(ROWS)
                    .map(|page| estimated_row_height * page.len() as f32),
            );
        }
        egui::ScrollArea::vertical()
            .id_salt("paged list")
            .animated(false)
            .show_viewport(ui, |ui, viewport| {
                let origin = ui.cursor().top();
                for (i, (page, height)) in list.chunks(ROWS).zip(&mut self.heights).enumerate() {
                    let top = ui.cursor().top();
                    let y = top - origin;
                    if reveal.map(|index| index / ROWS) != Some(i)
                        && (y > viewport.max.y || y + *height < viewport.min.y)
                    {
                        ui.add_space(*height);
                        ui.skip_ahead_auto_ids(1); // One scope per page, visible or not.
                        continue;
                    }
                    // Measure the target page even for a jump across the entire list.
                    ui.push_id(i, |ui| {
                        for (j, item) in page.iter().enumerate() {
                            let start = ui.cursor().top();
                            row(ui, item);
                            if Some(i * ROWS + j) == reveal {
                                let bounds = egui::Rect::from_x_y_ranges(
                                    ui.max_rect().x_range(),
                                    start..=ui.cursor().top(),
                                );
                                ui.scroll_to_rect(bounds, None);
                            }
                        }
                    });
                    *height = ui.cursor().top() - top;
                }
            });
    }
}

#[cfg(test)]
#[test]
fn layout_visits_only_visible_pages_and_the_requested_target() {
    let ctx = egui::Context::default();
    let list: Rc<[_]> = (0..10_000).collect();
    let mut pages = Pages::default();
    let mut visited = Vec::new();
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(500., 400.),
            )),
            ..Default::default()
        },
        |ctx| {
            visited.clear();
            egui::CentralPanel::default().show(ctx, |ui| {
                pages.show(
                    ui,
                    &list,
                    Layout {
                        reveal: Some(9_999),
                        estimated_row_height: 60.,
                    },
                    |ui, &index| {
                        visited.push(index);
                        ui.add_space(if index % 2 == 0 { 45. } else { 75. });
                    },
                );
            });
        },
    );
    assert!(visited.contains(&9_999));
    assert!(visited.len() <= 3 * ROWS, "laid out {} rows", visited.len());
}
