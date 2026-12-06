use eframe::egui::{self, Response, Sense, TextStyle, Ui, WidgetInfo, WidgetText, WidgetType};

// nf-fa-copy from the bundled Nerd Font.
pub const COPY_ICON: &str = "\u{f0c5}";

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
    pressed: bool,
) -> (Response, bool) {
    draw_row(
        ui,
        selected,
        title,
        Some(preview),
        Some((COPY_ICON, pressed)),
    )
}

fn row_heading(ui: &Ui, title: &str, width: f32, snippet: bool) -> std::sync::Arc<egui::Galley> {
    let text: WidgetText = if snippet {
        egui::RichText::new(title)
            .size(TextStyle::Body.resolve(ui.style()).size + 2.0)
            .into()
    } else {
        title.into()
    };
    text.into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        width.max(1.0),
        TextStyle::Body,
    )
}

fn draw_row(
    ui: &mut Ui,
    selected: bool,
    title: &str,
    preview: Option<egui::text::LayoutJob>,
    copy_icon: Option<(&str, bool)>,
) -> (Response, bool) {
    let width = ui.available_width();
    let icon_size = ui.spacing().interact_size.y.min(width);
    let reserved = if copy_icon.is_some() {
        icon_size + ui.spacing().item_spacing.x
    } else {
        0.0
    };
    let mut padding = ui.spacing().button_padding;
    if copy_icon.is_some() {
        padding.x += 2.0;
        padding.y += 3.0;
    }
    let heading = row_heading(ui, title, width - 2.0 * padding.x, copy_icon.is_some());
    let detail = preview.map(|job| ui.fonts(|f| f.layout_job(job)));
    const INSET: f32 = 3.0;
    const GAP: f32 = 2.0;
    let frame_height = detail.as_ref().map_or(0.0, |g| {
        let content_height = if copy_icon.is_some() {
            g.size().y.max(icon_size)
        } else {
            g.size().y
        };
        content_height + 2.0 * INSET
    });
    let text_height = heading.size().y
        + if detail.is_some() {
            GAP + frame_height
        } else {
            0.0
        };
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
    let pos = egui::pos2(rect.left() + padding.x, rect.center().y - text_height / 2.0);
    let top = pos + egui::vec2(0.0, heading.size().y + GAP);
    let frame = egui::Rect::from_min_size(
        top,
        egui::vec2((width - 2.0 * padding.x).max(1.0), frame_height),
    );
    if detail.is_some() {
        preview_surface(ui, frame);
    }
    let copy = copy_icon.map(|(icon, pressed)| {
        let corner = frame.right_top() + egui::vec2(-INSET - icon_size, INSET);
        let bounds = egui::Rect::from_min_size(corner, egui::Vec2::splat(icon_size))
            .shrink(if pressed { 1.0 } else { 0.0 });
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
        let button = child
            .add_sized(
                bounds.size(),
                egui::Button::new(icon).frame(true).selected(pressed),
            )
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
        if let Some(detail) = detail {
            let mut clip = frame.shrink(INSET);
            clip.max.x -= reserved;
            ui.painter().with_clip_rect(clip).galley(
                top + egui::Vec2::splat(INSET),
                detail,
                visuals.text_color(),
            );
        }
        ui.painter().galley(pos, heading, visuals.text_color());
    }
    (response, copy.is_some_and(|r| r.clicked()))
}

fn preview_surface(ui: &Ui, frame: egui::Rect) {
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
                    snippet(ui, false, "Title", preview, false);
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
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.rect.left_top() == clip.expand(3.0).left_top() && r.rect.contains_rect(clip) && r.stroke.width > 0.0)));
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
                    snippet(ui, true, &item.title, preview, false);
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
                    egui::Shape::Rect(r)
                        if r.rect.left_top() == clip.expand(3.0).left_top()
                            && r.rect.contains_rect(clip) =>
                    {
                        Some(r.fill)
                    }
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
                        bounds = snippet(ui, selected, "Title", preview, false).0.rect;
                    });
                },
            );
            let icon = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == COPY_ICON => {
                        Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
                .unwrap();
            assert!(bounds.contains_rect(icon));
            assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.stroke.width > 0.0 && r.rect.contains_rect(icon) && (r.rect.right() - icon.right()) < 16.0 && (icon.top() - r.rect.top()) < 12.0)), "icon must be inside the top-right of the preview");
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
