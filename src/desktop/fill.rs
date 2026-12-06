use anyhow::Result;
use eframe::egui;
use snepit::{
    Vault,
    model::{Collection, Id},
    template::{FillSession, RenderPlan},
};

/// Transient UI only. Nothing is parked in the vault while collecting answers.
pub struct Fill {
    session: FillSession,
    pub output: Output,
    field: String,
    focus: bool,
    error: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Copy,
    ReviewAndCopy,
    #[cfg(windows)]
    Type,
}

pub enum Action {
    Stay,
    Cancel,
    Confirm,
}

/// A held Enter from the preceding prompt must not confirm a new preview or destination.
pub fn fresh_enter(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none())))
}

impl Fill {
    pub fn new(data: &Collection, source: Id, plan: RenderPlan, output: Output) -> Result<Self> {
        Ok(Self {
            session: FillSession::new(data, source, plan)?,
            output,
            field: String::new(),
            focus: true,
            error: String::new(),
        })
    }

    fn advance(&mut self) -> Result<()> {
        self.session.answer(&self.field)?;
        self.field.clear();
        self.focus = true;
        Ok(())
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Action {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return Action::Cancel;
        }
        // Read before the title/answer field consumes Enter. A held key must not
        // advance the last input and immediately confirm the new preview.
        let enter = fresh_enter(ctx);
        egui::CentralPanel::default()
            .show(ctx, |ui| {
                ui.add_space(12.0);
                ui.colored_label(ui.visuals().hyperlink_color, "SNIPPET TEMPLATE");
                let review = self.session.preview().is_some();
                if review {
                    self.review(ui);
                } else {
                    self.prompt(ui);
                }
                if !self.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.error);
                }
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    let enabled = !review || !self.session.title.trim().is_empty();
                    let label = if review {
                        match self.output {
                            #[cfg(windows)]
                            Output::Type => "Save & continue to typing [Enter]",
                            _ => "Save & copy [Enter]",
                        }
                    } else {
                        "Next [Enter]"
                    };
                    let button = egui::Button::new(label).fill(ui.visuals().selection.bg_fill);
                    let next = ui.add_enabled(enabled, button).clicked();
                    if ui.button("Cancel [Esc]").clicked() {
                        return Action::Cancel;
                    }
                    if enabled && (next || enter) {
                        if review {
                            return Action::Confirm;
                        }
                        self.error = self
                            .advance()
                            .err()
                            .map_or_else(String::new, |e| e.to_string());
                        self.focus = true;
                    }
                    Action::Stay
                })
                .inner
            })
            .inner
    }

    fn review(&mut self, ui: &mut egui::Ui) {
        ui.heading("Review snippet");
        ui.add_space(8.0);
        let label = ui.strong("Title");
        let field = ui
            .add(egui::TextEdit::singleline(&mut self.session.title).desired_width(f32::INFINITY))
            .labelled_by(label.id);
        if std::mem::take(&mut self.focus) {
            field.request_focus();
        }
        ui.add_space(6.0);
        ui.strong("Preview");
        egui::Frame::group(ui.style())
            .fill(ui.visuals().code_bg_color)
            .show(ui, |ui| {
                egui::ScrollArea::both()
                    .max_height(ui.available_height() * 0.60)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(self.session.preview().unwrap_or_default())
                                    .monospace(),
                            )
                            .extend(),
                        );
                    });
            });
    }

    fn prompt(&mut self, ui: &mut egui::Ui) {
        let (input, index, count) = self.session.prompt().unwrap();
        let label = ui.heading(&input.label);
        ui.weak(format!(
            "Input {} of {} · {}",
            index,
            count,
            if input.required {
                "required"
            } else {
                "optional"
            }
        ));
        ui.add_space(6.0);
        let response = ui
            .add(
                egui::TextEdit::singleline(&mut self.field)
                    .id_salt(index)
                    .hint_text(input.default.as_deref().unwrap_or("")),
            )
            .labelled_by(label.id);
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        }
    }

    pub fn save(&self, vault: &mut Vault) -> Result<(Id, String)> {
        let body = match self.output {
            #[cfg(windows)]
            Output::Type => self.session.typing_text()?,
            _ => self
                .session
                .preview()
                .ok_or_else(|| anyhow::anyhow!("Preview the result before saving"))?
                .to_owned(),
        };
        let id = self.session.save(vault)?;
        Ok((id, body))
    }
}
