use eframe::egui::{
    self, Key, Modifiers,
    text::{CCursor, CCursorRange},
};
#[cfg(test)]
mod tests;

use regex::RegexBuilder;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Find {
    query: String,
    hits: Vec<Range<usize>>, // Character offsets for egui, not UTF-8 byte offsets.
    current: usize,
    reveal: bool,
}

impl Find {
    fn query_id() -> egui::Id {
        egui::Id::new("snippet find query")
    }

    pub(super) fn shortcuts(slot: &mut Option<Self>, ctx: &egui::Context) {
        let content = egui::Id::new("Content");
        if (slot.is_some() || ctx.memory(|m| m.has_focus(content)))
            && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::F))
        {
            if slot.is_none() {
                *slot = Some(Self::default());
                egui::text_edit::TextEditState::default().store(ctx, Self::query_id());
            }
            ctx.memory_mut(|m| m.request_focus(Self::query_id()));
        }
        if slot.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            Self::close(slot, ctx);
        }
    }

    pub(super) fn close(slot: &mut Option<Self>, ctx: &egui::Context) {
        let content = egui::Id::new("Content");
        if let Some(find) = slot.take()
            && let Some(hit) = find.hits.get(find.current)
            && let Some(mut state) = egui::TextEdit::load_state(ctx, content)
        {
            state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(hit.start),
                CCursor::new(hit.end),
            )));
            state.store(ctx, content);
        }
        ctx.memory_mut(|m| m.request_focus(content));
    }

    fn refresh(&mut self, body: &str) {
        self.hits.clear();
        self.current = 0;
        self.reveal = true;
        if self.query.is_empty() {
            return;
        }
        let Ok(pattern) = RegexBuilder::new(&regex::escape(&self.query))
            .case_insensitive(true)
            .build()
        else {
            return;
        };
        let (mut byte_end, mut char_end) = (0, 0);
        for hit in pattern.find_iter(body) {
            let start = char_end + body[byte_end..hit.start()].chars().count();
            byte_end = hit.end();
            char_end = start + hit.as_str().chars().count();
            self.hits.push(start..char_end);
        }
    }

    /// Returns true when the user closes the bar.
    pub(super) fn bar(&mut self, ui: &mut egui::Ui, body: &str) -> bool {
        ui.horizontal(|ui| {
            let id = Self::query_id();
            let focused = ui.memory(|m| m.has_focus(id));
            let enter = |mods| {
                focused && ui.is_enabled() && ui.input_mut(|i| i.consume_key(mods, Key::Enter))
            };
            let prev = enter(Modifiers::SHIFT);
            let next = enter(Modifiers::NONE);
            ui.label("Find in content");
            if ui
                .add(egui::TextEdit::singleline(&mut self.query).id(id))
                .changed()
            {
                self.refresh(body);
            }
            let has_hits = !self.hits.is_empty();
            let previous = ui
                .add_enabled(has_hits, egui::Button::new("Previous"))
                .on_hover_text("Shift+Enter")
                .clicked();
            let forward = ui
                .add_enabled(has_hits, egui::Button::new("Next"))
                .on_hover_text("Enter")
                .clicked();
            if has_hits {
                let n = self.hits.len();
                if prev || previous {
                    self.current = (self.current + n - 1) % n;
                }
                if next || forward {
                    self.current = (self.current + 1) % n;
                }
                self.reveal |= prev || next || previous || forward;
                if previous || forward {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                ui.label(format!("{} of {n}", self.current + 1));
            } else if !self.query.is_empty() {
                ui.label("No matches");
            }
            ui.button("Close (Esc)").clicked()
        })
        .inner
    }

    pub(super) fn mark(&mut self, ui: &egui::Ui, out: egui::text_edit::TextEditOutput, body: &str) {
        if out.response.changed() {
            self.refresh(body);
            self.reveal = false; // Keep the user's editing cursor in view.
        }
        let Some(hit) = self.hits.get(self.current) else {
            return;
        };
        let galley = &out.galley;
        let start = galley.from_ccursor(CCursor::new(hit.start)).rcursor;
        let end = galley.from_ccursor(CCursor::new(hit.end)).rcursor;
        // A literal match can wrap across visual rows. Paint only those rows, clipped to Content.
        let painter = ui
            .painter()
            .with_clip_rect(out.text_clip_rect.intersect(ui.clip_rect()));
        for r in start.row..=end.row {
            let row = &galley.rows[r];
            let mut rect = row.rect;
            if r == start.row {
                rect.min.x = row.x_offset(start.column);
            }
            if r == end.row {
                rect.max.x = row.x_offset(end.column);
            }
            let rect = rect.translate(out.galley_pos.to_vec2());
            painter.rect_filled(
                rect,
                0.0,
                ui.visuals().selection.bg_fill.gamma_multiply(0.55),
            );
            if r == start.row && self.reveal {
                ui.scroll_to_rect(rect, None);
            }
        }
        self.reveal = false;
    }
}
