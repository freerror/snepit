use eframe::egui::{self, Response, Sense, TextStyle, Ui, WidgetInfo, WidgetText, WidgetType};

/// A single hit target for the entire row, including its optional snippet preview.
pub fn row(
    ui: &mut Ui,
    selected: bool,
    title: &str,
    preview: Option<egui::text::LayoutJob>,
) -> Response {
    draw_row(ui, selected, title, preview, None).0
}

pub fn snippet(
    ui: &mut Ui,
    selected: bool,
    title: &str,
    preview: egui::text::LayoutJob,
    copy_icon: &str,
) -> (Response, bool) {
    draw_row(ui, selected, title, Some(preview), Some(copy_icon))
}

fn draw_row(
    ui: &mut Ui,
    selected: bool,
    title: &str,
    preview: Option<egui::text::LayoutJob>,
    copy_icon: Option<&str>,
) -> (Response, bool) {
    let width = ui.available_width();
    let icon_size = ui.spacing().interact_size.y.min(width);
    let reserved = if copy_icon.is_some() {
        icon_size + ui.spacing().item_spacing.x
    } else {
        0.0
    };
    let padding = ui.spacing().button_padding;
    let layout = |text: WidgetText| {
        text.into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (width - reserved - 2.0 * padding.x).max(1.0),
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
    // Paint the shared background behind the nested button, but keep its click independent.
    let background = ui.painter().add(egui::Shape::Noop);
    let copy = copy_icon.map(|icon| {
        let center = egui::pos2(rect.right() - padding.x - icon_size / 2.0, rect.center().y);
        let bounds = egui::Rect::from_center_size(center, egui::Vec2::splat(icon_size));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
        let button = child
            .add_sized(bounds.size(), egui::Button::new(icon).frame(false))
            .on_hover_text("Copy snippet content");
        button.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), format!("Copy {title}"))
        });
        button
    });
    if ui.is_rect_visible(rect) {
        let active = copy
            .as_ref()
            .filter(|r| r.hovered() || r.has_focus())
            .unwrap_or(&response);
        let visuals = ui.style().interact_selectable(active, selected);
        if selected || active.hovered() || active.has_focus() || active.highlighted() {
            ui.painter().set(
                background,
                egui::Shape::rect_filled(rect, 0, visuals.weak_bg_fill),
            );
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
    (response, copy.is_some_and(|r| r.clicked()))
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
    fn snippet_highlight_covers_the_copy_icon_on_selection_and_hover() {
        let ctx = egui::Context::default();
        let mut pointer = egui::Pos2::ZERO;
        for selected in [true, false] {
            let mut bounds = egui::Rect::NOTHING;
            let output = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::PointerMoved(pointer)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let preview = super::super::code::layout(ui, "preview", "Plain text");
                        bounds = snippet(ui, selected, "Title", preview, "C").0.rect;
                    });
                },
            );
            let icon = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == "C" => {
                        Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
                .unwrap();
            assert!(bounds.contains_rect(icon));
            assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.rect == bounds && r.fill != egui::Color32::TRANSPARENT)));
            pointer = icon.center();
        }
    }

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
