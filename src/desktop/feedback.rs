use eframe::egui::{self, Context, Id};
use snepit::{appearance::COPY_FLASH, model};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Other,
    Row(model::Id),
    Revision,
}

pub fn copy(ctx: &Context, text: String, target: Target) {
    ctx.data_mut(|d| d.insert_temp(Id::new("copy origin"), target));
    ctx.copy_text(text);
}

fn active(ctx: &Context) -> Option<(Target, f64)> {
    let now = ctx.input(|i| i.time);
    ctx.data(|d| d.get_temp::<(Target, f64)>(Id::new("copy flash")))
        .filter(|(_, until)| *until > now)
}

pub fn pressed(ctx: &Context, target: Target) -> bool {
    active(ctx).is_some_and(|(t, _)| t == target)
}

/// Observe actual clipboard output (including native text fields), not attempted actions.
/// A painter rather than a window keeps the notification out of focus and hit testing.
pub fn paint(ctx: &Context) {
    if ctx.output(|o| {
        o.commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(_)))
    }) {
        let until = ctx.input(|i| i.time) + COPY_FLASH.as_secs_f64();
        ctx.data_mut(|d| {
            let target = d
                .remove_temp::<Target>(Id::new("copy origin"))
                .unwrap_or_default();
            d.insert_temp(Id::new("copy flash"), (target, until));
        });
        ctx.request_repaint();
    }
    if let Some((_, until)) = active(ctx) {
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::new("copy toast"),
        ));
        let v = &ctx.style().visuals;
        let text = painter.layout_no_wrap(
            "Copied".into(),
            egui::FontId::proportional(19.0),
            v.selection.stroke.color,
        );
        let rect = egui::Rect::from_center_size(
            ctx.screen_rect().center(),
            text.size() + egui::vec2(44.0, 20.0),
        );
        painter.rect(
            rect,
            8,
            v.selection.bg_fill,
            v.selection.stroke,
            egui::StrokeKind::Inside,
        );
        painter.galley(
            rect.center() - text.size() / 2.0,
            text,
            v.selection.stroke.color,
        );
        ctx.request_repaint_after_secs((until - ctx.input(|i| i.time)) as f32);
    }
}

#[cfg(test)]
#[test]
fn flash_tracks_the_copied_row_and_expires() {
    let ctx = Context::default();
    let copied = Target::Row(model::Id::new_v4());
    let other = Target::Row(model::Id::new_v4());
    for (time, trigger, visible) in [
        (0.0, false, false),
        (1.0, true, true),
        (1.19, false, true),
        (1.21, false, false),
    ] {
        let out = ctx.run(
            egui::RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                if trigger {
                    copy(ctx, "private".into(), copied);
                }
                paint(ctx);
                assert_eq!(pressed(ctx, copied), visible);
                assert!(!pressed(ctx, other));
            },
        );
        assert_eq!(
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == "Copied")),
            visible
        );
    }
}
