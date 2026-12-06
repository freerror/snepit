use super::{code, pressed};
use crate::feedback;
use eframe::egui::{self, Frame, Key, Margin, Modifiers, RichText, Ui};
use snepit::{Vault, template::CopyMode};

pub(super) struct Viewer {
    pub(super) caption: &'static str,
    pub(super) title: String,
    pub(super) revision: String,
    pub(super) body: String,
    pub(super) language: &'static str,
    pub(super) copy: CopyMode,
    pub(super) error: Option<String>,
}

impl Viewer {
    pub(super) fn show(&mut self, ui: &mut Ui, vault: &Vault) -> bool {
        let screen = ui.ctx().screen_rect();
        ui.set_width((screen.width() * 0.75).min(900.0));
        ui.spacing_mut().item_spacing.y = 0.0;
        let band = Frame::NONE.inner_margin(Margin::symmetric(14, 10));
        band.show(ui, |ui| {
            ui.label(
                RichText::new(self.caption)
                    .small()
                    .strong()
                    .color(ui.visuals().hyperlink_color),
            );
            ui.add(egui::Label::new(RichText::new(&self.title).heading()).truncate())
                .on_hover_text(&self.title);
            ui.weak(&self.revision);
        });
        source(ui, &self.body, self.language, screen.height() * 0.60);
        band.show(ui, |ui| {
            let close = ui
                .horizontal_wrapped(|ui| {
                    let target = feedback::Target::Revision;
                    let copy =
                        egui::Button::new("Copy [y]").selected(feedback::pressed(ui.ctx(), target));
                    if ui.add(copy).clicked() || pressed(ui.ctx(), Modifiers::NONE, Key::Y) {
                        self.error = self
                            .copy
                            .render(vault.collection(), &self.body)
                            .map(|text| feedback::copy(ui.ctx(), text, target))
                            .err()
                            .map(|e| e.to_string());
                    }
                    ui.button("Close [Esc]").clicked()
                })
                .inner;
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            close
        })
        .inner
    }
}

fn source(ui: &mut Ui, body: &str, language: &str, max_height: f32) -> egui::Response {
    Frame::NONE
        .fill(ui.visuals().extreme_bg_color)
        .show(ui, |ui| {
            // Reserve a visible rail only on axes that overflow; leave neither
            // a gutter beside the rail nor a floating thumb over the source.
            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                bar_inner_margin: 0.0,
                foreground_color: true,
                ..egui::style::ScrollStyle::solid()
            };
            egui::ScrollArea::both()
                .auto_shrink([false, true])
                .max_height(max_height)
                .show(ui, |ui| {
                    // Pad the text inside the viewport, not the scrollbar outside it.
                    Frame::NONE
                        .inner_margin(Margin::symmetric(14, 12))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(code::layout(ui, body, language)).extend());
                        });
                });
        })
        .response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_lines_use_the_full_viewer_width_and_long_lines_stay_bounded() {
        let ctx = egui::Context::default();
        for text in ["line\n".repeat(50), "a".repeat(500)] {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(400.0);
                    let width = ui.available_width();
                    let rect = source(ui, &text, code::PLAIN, 160.0).rect;
                    assert_eq!(rect.width(), width);
                    if text.contains('\n') {
                        assert_eq!(rect.height(), 160.0);
                    } else {
                        assert!(
                            rect.height() < 160.0,
                            "one long line should scroll, not wrap"
                        );
                    }
                });
            });
        }
    }
}
