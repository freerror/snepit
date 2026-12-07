use super::{Draft, Id, Key, Modifiers, Workspace, egui, pressed};
use anyhow::{Result, ensure};

#[derive(Clone)]
pub(super) enum DestructiveAction {
    DiscardDraft,
    DeleteProject(Id),
    DeleteMarked(super::Rc<[Id]>),
}

impl DestructiveAction {
    pub(super) fn show(self, ctx: &egui::Context, app: &mut Workspace) {
        let data = app.vault.collection();
        let (heading, subject, effect, button) = match self {
            Self::DiscardDraft => {
                let subject = match &data.draft {
                    Some(Draft::Snippet(_, s)) => format!("Snippet: {}", s.title),
                    Some(Draft::Project(_, p, _)) => format!("Project: {}", p.title),
                    None => {
                        app.confirmation = None;
                        return;
                    }
                };
                (
                    "Discard parked draft?",
                    subject,
                    "This removes the parked changes. It does not delete the saved item or its earlier revisions.",
                    "Discard draft [Y]",
                )
            }
            Self::DeleteMarked(ref ids) => (
                "Delete marked snippets?",
                format!("{} marked for deletion", ids.len()),
                "This removes the marked snippets from the live vault. Earlier encrypted revisions remain.",
                "Delete marked [Y]",
            ),
            Self::DeleteProject(id) => (
                "Delete project?",
                data.project_path(id),
                "This removes the project, its subprojects, and their snippets from the live vault. You can recover them from All projects.",
                "Delete project [Y]",
            ),
        };
        let card = egui::Frame::popup(&ctx.style())
            .inner_margin(20)
            .corner_radius(10);
        let response = egui::Modal::new("destructive confirmation".into())
            .frame(card)
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 64.0).clamp(1.0, 390.0));
                let accent = ui.visuals().error_fg_color;
                ui.label(
                    egui::RichText::new("VAULT  /  CONFIRM ACTION")
                        .small()
                        .strong()
                        .color(accent),
                );
                ui.heading(heading);
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(&subject).strong()).truncate())
                    .on_hover_text(&subject);
                ui.label(effect);
                ui.add_space(8.0);
                ui.separator();
                ui.weak("N or Esc to cancel · Tab to choose · Enter to activate");
                ui.horizontal(|ui| {
                    let cancel = ui.add_sized([100.0, 30.0], egui::Button::new("Cancel [Esc]"));
                    if ui.memory(|m| m.top_modal_layer() != Some(ui.layer_id())) {
                        cancel.request_focus();
                    }
                    let confirm =
                        egui::Button::new(egui::RichText::new(button).strong().color(accent));
                    (
                        cancel.clicked(),
                        ui.add_sized([148.0, 30.0], confirm).clicked(),
                    )
                })
                .inner
            });
        let (cancel, confirm) = response.inner;
        let cancelled = cancel
            || response.should_close()
            || (response.is_top_modal && pressed(ctx, Modifiers::NONE, Key::N));
        if !cancelled {
            if !response.is_top_modal || !(confirm || pressed(ctx, Modifiers::NONE, Key::Y)) {
                return;
            }
            if let Err(e) = self.apply(app) {
                app.message = format!("{e:#}");
            }
        }
        app.confirmation = None;
        // A dismissed button must not keep the workspace's next shortcut for itself.
        ctx.memory_mut(|m| m.stop_text_input());
        ctx.request_repaint();
    }

    fn apply(self, app: &mut Workspace) -> Result<()> {
        match self {
            Self::DiscardDraft => {
                app.vault.update(|c| {
                    ensure!(c.draft.take().is_some(), "No parked draft");
                    Ok(())
                })?;
                app.message = "Draft discarded from the live vault.".into();
            }
            Self::DeleteMarked(ids) => {
                app.vault.delete_snippets(&ids)?;
                app.marks.clear();
                app.history.invalidate();
                app.message = format!("Deleted {} marked snippets.", ids.len());
            }
            Self::DeleteProject(id) => {
                app.vault.delete_project(id)?;
                app.project_changed(
                    "Project deleted. Right-click All projects to recover it and its contents.",
                );
            }
        }
        Ok(())
    }
}
