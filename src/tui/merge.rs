use super::{App, edit::Field, safe, view::overlays::draw_field};
use anyhow::Result;
use crossterm::event::{KeyCode as K, KeyEvent, KeyEventKind};
use ratatui::{
    Frame,
    layout::{Constraint as C, Layout, Rect},
    widgets::{Clear, Paragraph, Wrap},
};
use snepit::MergeReview;
use std::path::Path;

pub struct Merge {
    pub path: Field,
    review: Option<MergeReview>,
    row: u16,
}
impl Merge {
    pub fn new() -> Self {
        Self {
            path: Field::new("Source vault directory", "", false),
            review: None,
            row: 0,
        }
    }
    pub fn from_review(review: MergeReview) -> Self { Self { review: Some(review), ..Self::new() } }
    pub fn paste(&mut self, text: &str) -> Result<()> {
        if self.review.is_none() {
            self.path.paste(text)?;
        }
        Ok(())
    }
    pub fn key(&mut self, app: &mut App, key: KeyEvent) -> Result<bool> {
        if key.code == K::Esc {
            if let Some(review) = &self.review {
                app.vault.cancel_merge(review)?;
            }
            app.notice = "Merge cancelled; vault unchanged".into();
            return Ok(true);
        }
        if let Some(plan) = &mut self.review {
            if key.kind != KeyEventKind::Press || !key.modifiers.is_empty() {
                return Ok(false);
            }
            match key.code {
                K::Char(c @ ('l' | 'i')) => {
                    plan.choose(c == 'i');
                    self.row = 0;
                }
                K::PageDown | K::Down => {
                    self.row = self
                        .row
                        .saturating_add(if key.code == K::Down { 1 } else { 10 })
                }
                K::PageUp | K::Up => {
                    self.row = self
                        .row
                        .saturating_sub(if key.code == K::Up { 1 } else { 10 })
                }
                K::Char('d') => {
                    app.vault.defer_merge(plan)?;
                    app.notice = "Review deferred. Select the same vault to resume.".into();
                    return Ok(true);
                }
                K::Enter if plan.remaining() == 0 => {
                    app.vault.apply_merge(plan)?;
                    app.after_save(plan.summary());
                    return Ok(true);
                }
                _ => {}
            }
        } else if key.code == K::Enter {
            let path = self.path.value();
            self.review = Some(if path.is_empty() {
                app.mirror.as_ref().ok_or_else(|| anyhow::anyhow!("No active mirror; open sync settings with ,"))?.review(&app.vault)?
            } else { app.vault.prepare_merge(Path::new(&path))? });
            app.notice.clear();
        } else {
            self.path.insert(key);
        }
        Ok(false)
    }
    pub fn draw(&mut self, frame: &mut Frame<'_>, area: Rect) {
        frame.render_widget(Clear, area);
        let [heading, body, keys] =
            Layout::vertical([C::Length(3), C::Fill(1), C::Length(2)]).areas(area);
        let Some(plan) = &self.review else {
            draw_field(frame, &mut self.path, heading, true);
            frame.render_widget(Paragraph::new("Choose a copy of this vault with the same passphrase, or leave blank to review the sync mirror. Enter: review · Esc: cancel" ).wrap(Wrap {trim: false}),body);
            return;
        };
        if let Some(c) = plan.current() {
            frame.render_widget(
                Paragraph::new(format!(
                    "{} conflict(s) remaining · {}",
                    plan.remaining(),
                    safe(&c.label)
                ))
                .wrap(Wrap { trim: false }),
                heading,
            );
            frame.render_widget(
                Paragraph::new(safe(&c.diff))
                    .wrap(Wrap { trim: false })
                    .scroll((self.row, 0)),
                body,
            );
            frame.render_widget(Paragraph::new("l keep local · i take incoming · ↑/↓/PgUp/PgDn scroll · d defer review · Esc cancel").wrap(Wrap {trim:false}),keys);
        } else {
            frame.render_widget(Paragraph::new(plan.summary()), heading);
            frame.render_widget(
                Paragraph::new("Enter apply · d defer review · Esc cancel"),
                keys,
            );
        }
    }
}
