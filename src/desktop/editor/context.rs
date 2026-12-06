use super::{Field, valid};
use eframe::egui::{self, Key, Modifiers};
use snepit::{
    Vault,
    model::{Context, parse_tags},
};

/// Context edits, like their TUI counterparts, stay in memory until saved.
pub struct ContextEditor {
    index: Option<usize>,
    original: Context,
    name: Field,
    tags: Field,
    focus_name: bool,
    error: String,
}

const NAME: &str = "Context name";
const TAGS: &str = "Required tags (comma-separated)";

impl ContextEditor {
    pub fn new(target: Option<(usize, &Context)>) -> Self {
        let original = target.map(|(_, c)| c.clone()).unwrap_or_default();
        let tags = original.tags.iter().cloned().collect::<Vec<_>>().join(", ");
        Self {
            index: target.map(|(i, _)| i),
            name: Field::new(&original.name, false),
            tags: Field::new(&tags, false),
            original,
            focus_name: true,
            error: String::new(),
        }
    }

    fn updated(&self) -> Context {
        let mut value = self.original.clone();
        if self.name.editable && self.name.text != value.name {
            value.name = self.name.text.trim().to_owned();
        }
        if self.tags.editable
            && self.tags.text != value.tags.iter().cloned().collect::<Vec<_>>().join(", ")
        {
            value.tags = parse_tags(&self.tags.text);
        }
        value
    }

    /// Return true only on cancel or successful save; keep invalid input available for correction.
    pub fn show(&mut self, ctx: &egui::Context, vault: &mut Vault) -> bool {
        let mut cancel = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut save = ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::S));
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                if matches!(event, egui::Event::Paste(s) if !valid(s, false)) {
                    self.error = "Paste rejected: context fields require single-line text.".into();
                    return false;
                }
                true
            })
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(if self.index.is_some() {
                "Edit context"
            } else {
                "New context"
            });
            if std::mem::take(&mut self.focus_name) && self.name.editable {
                ui.memory_mut(|m| m.request_focus(egui::Id::new(NAME)));
            }
            self.name.show(ui, NAME);
            self.tags.show(ui, TAGS);
            ui.horizontal(|ui| {
                save |= ui.button("Save (Ctrl+S)").clicked();
                cancel |= ui.button("Cancel (Esc)").clicked();
            });
            if !self.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &self.error);
            }
        });
        if !cancel && save {
            match vault.update(|data| data.save_context(self.index, self.updated())) {
                Ok(()) => return true,
                Err(e) => self.error = format!("{e:#}"),
            }
        }
        cancel
    }
}
