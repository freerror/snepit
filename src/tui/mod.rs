mod app;
mod edit;
mod help;
mod history;
mod keys;
mod labels;
mod modal;
#[cfg(test)]
mod tests;
mod view;
mod workflows;

use anyhow::Result;
use app::App;
use base64::{Engine, engine::general_purpose::STANDARD};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, terminal,
};
use ratatui::{Terminal, backend::CrosstermBackend};
use snepit::Vault;
use std::{
    io::{self, Write},
    time::Duration,
};

struct RestoreTerminal;

impl Drop for RestoreTerminal {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            event::DisableBracketedPaste,
            event::DisableMouseCapture,
            terminal::LeaveAlternateScreen,
            crossterm::cursor::Show
        );
    }
}

pub fn run(vault: Vault) -> Result<()> {
    terminal::enable_raw_mode()?;
    let _restore = RestoreTerminal;
    execute!(
        io::stdout(),
        terminal::EnterAlternateScreen,
        event::EnableMouseCapture,
        event::EnableBracketedPaste
    )?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut app = App::new(vault);
    while !app.quit {
        app.poll_history();
        let drawn = terminal.draw(|frame| view::draw(frame, &mut app))?;
        let usable = view::usable(drawn.area);
        // Paint the first frame before scheduling a cold history scan.
        app.start_history();
        if app.history_loading() && !event::poll(Duration::from_millis(75))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                let quit = app.modal.is_none()
                    && (key.code == KeyCode::Char('q') && key.modifiers == KeyModifiers::NONE
                        || keys::ctrl(key, 'c'));
                if usable || quit {
                    app.key(key);
                }
            }
            Event::Paste(text) if usable => app.paste(&text),
            Event::Mouse(mouse) if usable => app.mouse(mouse),
            _ => {}
        }
        if app.redraw {
            terminal.clear()?;
            app.redraw = false;
        }
        if let Some(text) = app.clipboard.take() {
            // OSC 52 is opt-in on some terminals; no subprocess or network is used.
            write!(
                terminal.backend_mut(),
                "\x1b]52;c;{}\x1b\\",
                STANDARD.encode(text)
            )?;
            terminal.backend_mut().flush()?;
        }
    }
    Ok(())
}

/// Keep tabs and newlines, not terminal control characters. This is applied to
/// pasted text and at display boundaries, not to the encrypted snapshot format.
fn safe(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\t' | '\n'))
        .collect()
}

fn line(text: &str) -> String {
    safe(text).replace(['\n', '\t'], " ")
}
