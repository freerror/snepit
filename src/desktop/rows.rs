use eframe::egui::{self, Response, Sense, TextStyle, Ui, WidgetInfo, WidgetText, WidgetType};

/// A single hit target for the entire row, including its optional snippet preview.
pub fn row(
    ui: &mut Ui,
    selected: bool,
    title: &str,
    preview: Option<egui::text::LayoutJob>,
) -> Response {
    let width = ui.available_width();
    let padding = ui.spacing().button_padding;
    let layout = |text: WidgetText| {
        text.into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (width - 2.0 * padding.x).max(1.0),
            TextStyle::Body,
        )
    };
    let heading = layout(title.into());
    let detail = preview.map(|job| layout(job.into()));
    let text_height = heading.size().y + detail.as_ref().map_or(0.0, |g| g.size().y);
    let height = (text_height + 2.0 * padding.y).max(ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            title,
        )
    });
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, selected);
        if selected || response.hovered() || response.has_focus() || response.highlighted() {
            ui.painter().rect_filled(rect, 0, visuals.weak_bg_fill);
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(rect, 0, visuals.fg_stroke, egui::StrokeKind::Inside);
        }
        let pos = egui::pos2(rect.left() + padding.x, rect.center().y - text_height / 2.0);
        if let Some(detail) = detail {
            ui.painter().galley(
                pos + egui::vec2(0.0, heading.size().y),
                detail,
                visuals.text_color(),
            );
        }
        ui.painter().galley(pos, heading, visuals.text_color());
    }
    response
}

pub fn value<T: PartialEq>(ui: &mut Ui, current: &mut T, option: T, title: &str) -> Response {
    let mut response = row(ui, *current == option, title, None);
    if response.clicked() && *current != option {
        *current = option;
        response.mark_changed();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_and_trailing_space_are_part_of_the_selectable_row() {
        let ctx = egui::Context::default();
        let mut target = egui::Pos2::ZERO;
        let mut selected = false;
        for frame in 0..4 {
            let events = match frame {
                0 => vec![],
                1 => vec![egui::Event::PointerMoved(target)],
                _ => vec![egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed: frame == 2,
                    modifiers: egui::Modifiers::NONE,
                }],
            };
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let width = ui.available_width();
                        let preview = super::super::code::layout(ui, "preview", "Plain text");
                        let response = row(ui, selected, "Title", Some(preview));
                        assert!((response.rect.width() - width).abs() < 0.1);
                        target = response.rect.right_bottom() - egui::vec2(2.0, 3.0);
                        if frame == 1 {
                            assert!(response.hovered());
                        }
                        selected |= response.clicked();
                    });
                },
            );
        }
        assert!(selected);
    }
}
