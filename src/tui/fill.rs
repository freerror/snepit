use super::{App, edit::Field, keys::ctrl, line, safe, view::overlays::draw_field};
use anyhow::{Result, ensure};
use crossterm::event::{KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers as M};
use ratatui::{
    Frame,
    layout::{Constraint as C, Layout, Rect},
    widgets::{Block, Clear, Paragraph},
};
use snepit::{model::Id, template::FillSession};

pub struct Fill {
    session: FillSession,
    source: Id,
    pub field: Field,
    row: u16,
    col: u16,
    page: u16,
}

impl Fill {
    pub fn new(source: Id, session: FillSession) -> Self {
        let field = Self::field(&session);
        Self {
            session,
            source,
            field,
            row: 0,
            col: 0,
            page: 1,
        }
    }

    fn field(session: &FillSession) -> Field {
        if session.preview().is_some() {
            let mut title = Field::new("Title", &session.title, false);
            title.select_all();
            title
        } else {
            Field::new("Answer", "", false)
        }
    }

    pub fn key(&mut self, app: &mut App, key: KeyEvent) -> Result<bool> {
        match key.code {
            K::Esc => {
                app.notice = "Fill canceled".into();
                return Ok(true);
            }
            K::Enter if key.kind == KeyEventKind::Press && key.modifiers.is_empty() => {
                if let Some(body) = self.session.preview() {
                    ensure!(
                        body.len() <= super::CLIPBOARD_LIMIT,
                        "Too large for terminal clipboard; nothing saved"
                    );
                    self.session.title = self.field.value();
                    let id = self.session.save(&mut app.vault)?;
                    app.copied = Some(app.data().snippets[&self.source].clone());
                    app.copy_text(app.data().snippets[&id].body.clone());
                    app.after_save("Rendered snippet saved and sent to terminal clipboard");
                    app.focus_saved_snippet(id);
                    return Ok(true);
                }
                self.session.answer(&self.field.value())?;
                self.field = Self::field(&self.session);
                app.notice.clear();
            }
            K::PageDown => self.row = self.row.saturating_add(self.page),
            K::PageUp => self.row = self.row.saturating_sub(self.page),
            K::Right if key.modifiers == M::ALT => self.col = self.col.saturating_add(8),
            K::Left if key.modifiers == M::ALT => self.col = self.col.saturating_sub(8),
            _ if ctrl(key, 'a') => self.field.select_all(),
            _ if !self.field.read_only => self.field.insert(key),
            _ => {}
        }
        Ok(false)
    }

    pub fn draw(&mut self, frame: &mut Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        let [heading, field, content, hint] =
            Layout::vertical([C::Length(1), C::Length(3), C::Min(1), C::Length(1)]).areas(area);
        draw_field(frame, &mut self.field, field, true);
        if let Some((input, index, count)) = self.session.prompt() {
            frame.render_widget(
                Paragraph::new(format!(
                    "Input {index}/{count}: {} ({})",
                    line(&input.label),
                    if input.required {
                        "required"
                    } else {
                        "optional"
                    }
                )),
                heading,
            );
            if let Some(default) = &input.default {
                frame.render_widget(
                    Paragraph::new(format!("Default: {}", line(default))),
                    content,
                );
            }
            frame.render_widget(Paragraph::new("[Enter] Next   [Esc] Cancel"), hint);
        } else if let Some(body) = self.session.preview() {
            frame.render_widget(Paragraph::new("Review rendered snippet"), heading);
            self.page = content.height.saturating_sub(2).max(1);
            let last = body.split('\n').count().saturating_sub(self.page.into());
            self.row = self.row.min(u16::try_from(last).unwrap_or(u16::MAX));
            frame.render_widget(
                Paragraph::new(safe(body).replace('\t', "    "))
                    .block(Block::bordered().title(" Preview "))
                    .scroll((self.row, self.col)),
                content,
            );
            frame.render_widget(
                Paragraph::new("[Enter] Save & copy  [Esc] Cancel  PgUp/Dn · Alt+←/→"),
                hint,
            );
        }
    }
}
