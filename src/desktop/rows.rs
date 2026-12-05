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
    let detail = preview.map(|job| ui.fonts(|f| f.layout_job(job)));
    const INSET: f32 = 3.0;
    const GAP: f32 = 2.0;
    let text_height = heading.size().y
        + detail
            .as_ref()
            .map_or(0.0, |g| GAP + g.size().y + 2.0 * INSET);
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
            let top = pos + egui::vec2(0.0, heading.size().y + GAP);
            let frame = egui::Rect::from_min_size(
                top,
                egui::vec2(
                    (width - reserved - 2.0 * padding.x).max(1.0),
                    detail.size().y + 2.0 * INSET,
                ),
            );
            let fill = if ui.visuals().dark_mode {
                ui.visuals().extreme_bg_color
            } else {
                ui.visuals().code_bg_color
            };
            ui.painter().rect(
                frame,
                3,
                fill,
                ui.visuals().widgets.noninteractive.bg_stroke,
                egui::StrokeKind::Inside,
            );
            ui.painter().with_clip_rect(frame.shrink(INSET)).galley(
                top + egui::Vec2::splat(INSET),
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
    fn preview_shows_five_small_source_lines_inside_its_outline() {
        let ctx = egui::Context::default();
        let item = snepit::model::Snippet {
            body: format!("{}\r\n\r\nthird\nfourth\nfifth\nsixth", "λ".repeat(500)),
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(260., 240.),
            )),
            ..Default::default()
        };
        let out =
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(240.0);
                    let preview = super::super::code::preview(ui, &item);
                    assert!(
                        preview.sections.iter().all(|s| s.format.font_id.size
                            < TextStyle::Monospace.resolve(ui.style()).size)
                    );
                    snippet(ui, false, "Title", preview, "C");
                });
            });
        let (clip, text) = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text.ends_with("fifth") => {
                    Some((s.clip_rect, t))
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(text.galley.rows.len(), 5);
        assert!(
            text.galley.size().x > clip.width(),
            "galley {:?}, clip {clip:?}",
            text.galley.size()
        );
        assert!(text.galley.size().y <= clip.height() + 0.1);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.rect == clip.expand(3.0) && r.stroke.width > 0.0)));
    }

    #[test]
    fn preview_surface_and_highlighted_text_contrast_in_both_themes() {
        let item = snepit::model::Snippet {
            title: "Cargo.toml".into(),
            body: "name = \"value\" # comment".into(),
            ..Default::default()
        };
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let ctx = egui::Context::default();
            ctx.set_theme(theme);
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let preview = super::super::code::preview(ui, &item);
                    snippet(ui, true, &item.title, preview, "C");
                });
            });
            let (clip, text) = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == item.body => {
                        Some((s.clip_rect, t))
                    }
                    _ => None,
                })
                .unwrap();
            let bg = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.rect == clip.expand(3.0) => Some(r.fill),
                    _ => None,
                })
                .unwrap();
            assert_eq!(bg.a(), 255);
            let light = theme == egui::Theme::Light;
            assert!(if light {
                (200..250).contains(&bg.r())
            } else {
                bg.r() < 27
            });
            assert_eq!((bg.r(), bg.g()), (bg.g(), bg.b()));
            let luminance = |c| {
                let c = egui::Rgba::from(c);
                0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
            };
            for section in &text.galley.job.sections {
                let (bg, fg) = (luminance(bg), luminance(section.format.color));
                let (bright, dark) = if light { (bg, fg) } else { (fg, bg) };
                let ratio = (bright + 0.05) / (dark + 0.05);
                assert!(
                    ratio >= 4.5,
                    "{theme:?} {:?}: {ratio:.2}:1",
                    section.format.color
                );
            }
        }
    }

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
