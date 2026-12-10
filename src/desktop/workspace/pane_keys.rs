use super::*;

impl Workspace {
    fn set_pane(&mut self, ctx: &egui::Context, pane: Pane) {
        self.pane = pane;
        self.pending_g = false;
        self.scroll_cursor = true;
        ctx.request_repaint();
    }

    pub(super) fn focus_on_click(&mut self, ui: &egui::Ui, pane: Pane) {
        if ui.input(|i| i.pointer.primary_pressed()) && ui.rect_contains_pointer(ui.max_rect()) {
            self.pane = pane;
            self.pending_g = false;
        }
    }

    pub(super) fn sidebar_cursor(&mut self, ui: &egui::Ui, row: &egui::Response, nav: Nav) {
        if row.clicked() {
            row.surrender_focus();
            self.nav = nav;
            self.pane = Pane::Sidebar;
        }
        if self.pane == Pane::Sidebar && self.nav == nav {
            // Fill shows the applied filters. The outline is the independent keyboard cursor.
            ui.painter().rect_stroke(
                row.rect,
                0,
                ui.visuals().selection.stroke,
                egui::StrokeKind::Inside,
            );
            if std::mem::take(&mut self.scroll_cursor) {
                row.scroll_to_me(None);
            }
        }
    }

    pub(super) fn shortcuts(&mut self, ctx: &egui::Context, ids: &[Id], projects: &[(Id, String)]) {
        if !self.can_start_action()
            || ctx.is_context_menu_open()
            || ctx.memory(|m| m.any_popup_open())
        {
            return;
        }
        let key = |k| pressed(ctx, Modifiers::NONE, k);
        // egui may already have assigned Tab to a widget this frame. Only reclaim
        // it if the key started in pane navigation, never inside a text field.
        if !self.widget_had_focus && (key(Key::Tab) || pressed(ctx, Modifiers::SHIFT, Key::Tab)) {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            self.set_pane(ctx, self.pane.cycle(ctx.input(|i| i.modifiers.shift)));
            return;
        }
        if ctx.wants_keyboard_input() || self.widget_had_focus {
            self.pending_g = false;
            return;
        }
        if key(Key::Comma) {
            self.open_sync_settings();
            ctx.request_repaint();
            return;
        }
        let redo = pressed(ctx, Modifiers::CTRL, Key::R);
        if redo || key(Key::U) {
            self.apply_session_edit(redo);
            ctx.request_repaint();
            return;
        }
        if self.vault.collection().draft.is_some() && pressed(ctx, Modifiers::SHIFT, Key::X) {
            self.confirmation = Some(VaultAction::DiscardDraft);
            return;
        }
        if key(Key::H) || key(Key::ArrowLeft) {
            self.set_pane(ctx, self.pane.left());
            return;
        }
        if key(Key::L) || key(Key::ArrowRight) {
            self.set_pane(ctx, self.pane.right());
            return;
        }
        if pressed(ctx, Modifiers::SHIFT, Key::H) {
            self.set_pane(ctx, Pane::History);
            return;
        }
        if key(Key::W) {
            self.nav = Nav::Project(self.filter.project);
            self.set_pane(ctx, Pane::Sidebar);
            return;
        }
        if self.pane == Pane::History {
            if key(Key::Escape) {
                self.set_pane(ctx, Pane::Snippets);
            }
            return;
        }
        if key(Key::Slash) {
            let field = if self.pane == Pane::Sidebar {
                "project search"
            } else {
                "title search"
            };
            ctx.memory_mut(|m| m.request_focus(field.into()));
            return;
        }
        if pressed(ctx, Modifiers::ALT, Key::P) {
            self.create(true, self.filter.project);
            return;
        }
        if self.pane == Pane::Sidebar {
            self.sidebar_keys(ctx, projects);
        } else {
            self.snippet_keys(ctx, ids);
        }
    }

    fn sidebar_keys(&mut self, ctx: &egui::Context, projects: &[(Id, String)]) {
        let rows = std::iter::once(Nav::Context(None))
            .chain((0..self.vault.collection().contexts.len()).map(|i| Nav::Context(Some(i))))
            .chain([Nav::Project(None)])
            .chain(projects.iter().map(|(id, _)| Nav::Project(Some(*id))));
        let index = rows.clone().position(|row| row == self.nav).unwrap_or(0);
        let next = navigate(ctx, index, rows.clone().count() - 1, &mut self.pending_g);
        if next != index {
            self.nav = rows.into_iter().nth(next).unwrap();
            self.scroll_cursor = true;
            ctx.request_repaint();
        }
        let key = |k| pressed(ctx, Modifiers::NONE, k);
        if let Nav::Project(id) = self.nav {
            for action in ProjectAction::for_row(id) {
                let (mods, k) = action.shortcut();
                if pressed(ctx, mods, k) || (k == Key::M && pressed(ctx, Modifiers::SHIFT, k)) {
                    self.project_action(action);
                    return;
                }
            }
        }
        if key(Key::Enter) {
            match self.nav {
                Nav::Context(i) => self.filter.context = i,
                Nav::Project(id) => {
                    self.filter.project = id;
                    self.set_pane(ctx, Pane::Snippets);
                }
            }
            ctx.request_repaint();
        } else if key(Key::E) {
            if let Nav::Context(Some(i)) = self.nav {
                self.context_editor = Some(ContextEditor::new(Some((
                    i,
                    &self.vault.collection().contexts[i],
                ))));
            }
        } else if key(Key::A) {
            if let Nav::Project(Some(id)) = self.nav {
                self.create(true, Some(id));
            } else {
                self.create(false, self.filter.project);
            }
        }
    }
}
