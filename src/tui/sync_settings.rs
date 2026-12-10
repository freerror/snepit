use super::{App, edit::Field, keys::ctrl, modal::Modal, view::overlays::draw_field};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Constraint as C, Layout, Position, Rect},
    widgets::{Block, Clear, Paragraph},
};
use zeroize::Zeroizing;

pub struct Dialog {
    pub fields: [Field; 2],
    focus: usize,
    enabled: bool,
}

impl App {
    pub fn open_sync_settings(&mut self) {
        let url = match self.vault.sync_address() {
            Ok(url) => {
                self.notice.clear();
                url.unwrap_or_default()
            }
            Err(e) => {
                self.notice = format!("Cannot load settings: {e:#}");
                String::new()
            }
        };
        let mut token = Field::new("Bearer token (not your vault passphrase)", "", false);
        token.text.set_mask_char('•');
        self.modal = Some(Modal::SyncSettings(Box::new(Dialog {
            fields: [
                Field::new("Mirror URL · https://sync.example.com", &url, false),
                token,
            ],
            focus: 0,
            enabled: self.mirror.is_some(),
        })));
    }
}

impl Dialog {
    pub fn focused(&mut self) -> &mut Field {
        &mut self.fields[self.focus]
    }

    pub fn point_at(&mut self, pos: Position) {
        if let Some(index) = self
            .fields
            .iter()
            .position(|field| field.rect.contains(pos))
        {
            self.focus = index;
            self.focused().point_at(pos);
        }
    }

    pub fn key(&mut self, app: &mut App, key: KeyEvent) -> Result<bool> {
        if ctrl(key, 'a') {
            self.focused().select_all();
            return Ok(false);
        }
        if ctrl(key, 'd') {
            app.vault.configure_sync(&mut app.mirror, None)?;
            app.notice = "Disconnected. This vault is local only.".into();
            return Ok(true);
        }
        if ctrl(key, 's') {
            let url = self.fields[0].value();
            let token = Zeroizing::new(self.fields[1].value());
            app.vault
                .configure_sync(&mut app.mirror, Some((&url, &token)))?;
            app.notice = "Settings saved. Connecting to mirror…".into();
            return Ok(true);
        }
        match key.code {
            KeyCode::Esc => return Ok(true),
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Enter => self.focus ^= 1,
            _ => self.focused().insert(key),
        }
        Ok(false)
    }

    pub fn draw(&mut self, frame: &mut Frame<'_>, rect: Rect) {
        frame.render_widget(Clear, rect);
        let block = Block::bordered().title(if self.enabled {
            " Sync settings · enabled "
        } else {
            " Sync settings · local only "
        });
        let inner = block.inner(rect);
        frame.render_widget(block, rect);
        let [url, token, hints] =
            Layout::vertical([C::Length(3), C::Length(3), C::Min(3)]).areas(inner);
        draw_field(frame, &mut self.fields[0], url, self.focus == 0);
        draw_field(frame, &mut self.fields[1], token, self.focus == 1);
        frame.render_widget(Paragraph::new("Enter a token to connect. Saved encrypted on this device.\nTab fields · Ctrl+s save & connect\nCtrl+d disconnect · Esc cancel"), hints);
    }
}
