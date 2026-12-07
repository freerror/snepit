use super::navigation::pressed;
use eframe::egui::{self, Key, Modifiers};

pub(super) enum Accent {
    Destructive,
    Normal,
}

pub(super) enum Decision {
    Pending,
    Cancel,
    Confirm,
}

pub(super) struct Prompt {
    heading: &'static str,
    subject: String,
    effect: &'static str,
    button: &'static str,
}

impl Prompt {
    pub(super) fn new(
        heading: &'static str,
        subject: String,
        effect: &'static str,
        button: &'static str,
    ) -> Self {
        Self {
            heading,
            subject,
            effect,
            button,
        }
    }
}

/// Callers apply their captured target only on Confirm, never on dismissal.
pub(super) fn show(ctx: &egui::Context, accent: Accent, prompt: Prompt) -> Decision {
    let Prompt {
        heading,
        subject,
        effect,
        button,
    } = prompt;
    let card = egui::Frame::popup(&ctx.style())
        .inner_margin(20)
        .corner_radius(10);
    let response = egui::Modal::new("vault confirmation".into())
        .frame(card)
        .show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 64.0).clamp(1.0, 390.0));
            let color = match accent {
                Accent::Destructive => ui.visuals().error_fg_color,
                Accent::Normal => ui.visuals().hyperlink_color,
            };
            ui.label(
                egui::RichText::new("VAULT  /  CONFIRM ACTION")
                    .small()
                    .strong()
                    .color(color),
            );
            ui.heading(heading);
            ui.add_space(6.0);
            ui.add(egui::Label::new(egui::RichText::new(&subject).strong()).truncate())
                .on_hover_text(subject);
            ui.label(effect);
            ui.add_space(8.0);
            ui.separator();
            ui.weak("N or Esc to cancel · Tab to choose · Enter to activate");
            ui.horizontal(|ui| {
                let cancel = ui.add_sized([100.0, 30.0], egui::Button::new("Cancel [Esc]"));
                if ui.memory(|m| m.top_modal_layer() != Some(ui.layer_id())) {
                    cancel.request_focus();
                }
                let confirm = egui::Button::new(egui::RichText::new(button).strong().color(color));
                (
                    cancel.clicked(),
                    ui.add_sized([148.0, 30.0], confirm).clicked(),
                )
            })
            .inner
        });
    let (cancel, confirm) = response.inner;
    let decision = if cancel
        || response.should_close()
        || (response.is_top_modal && pressed(ctx, Modifiers::NONE, Key::N))
    {
        Decision::Cancel
    } else if response.is_top_modal && (confirm || pressed(ctx, Modifiers::NONE, Key::Y)) {
        Decision::Confirm
    } else {
        return Decision::Pending;
    };
    ctx.memory_mut(|m| m.stop_text_input());
    ctx.request_repaint();
    decision
}
