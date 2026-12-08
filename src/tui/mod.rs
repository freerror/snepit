mod app;
mod appearance;
mod edit;
mod fill;
mod help;
mod history;
mod keys;
mod labels;
mod merge;
mod modal;
mod mouse;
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
use ratatui::{Terminal, backend::CrosstermBackend, buffer::Buffer};
use snepit::Vault;
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

const CLIPBOARD_LIMIT: usize = 60_000;

struct RestoreTerminal;

impl Drop for RestoreTerminal {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            event::DisableBracketedPaste,
            event::DisableFocusChange,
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
        // Crossterm's EnableMouseCapture also requests hover (1003). Linux/WSL
        // terminals only need button tracking (1002) and SGR coordinates (1006).
        crossterm::style::Print("\x1b[?1002h\x1b[?1006h"),
        event::EnableFocusChange,
        event::EnableBracketedPaste
    )?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut app = App::new(vault);
    let mut sync = match app.vault.start_sync() {
        Ok(session) => session,
        Err(e) => { app.notice = format!("Sync disabled: {e:#}"); None }
    };
    while !app.quit {
        poll_mirror(&mut app, &mut sync);
        let mut underlying = None;
        app.copy_until = app.copy_until.filter(|end| *end > Instant::now());
        let drawn = terminal.draw(|frame| {
            view::draw(frame, &mut app);
            if app.copy_until.is_some() {
                // Mouse selection copies the underlying text, never the toast.
                underlying = Some(frame.buffer_mut().clone());
                appearance::copied(frame, &app);
            }
        })?;
        // Paint the first frame before scheduling a cold history scan.
        let loading = app.history_loading();
        app.start_history();
        if !loading && app.history_loading() {
            continue;
        }
        loop {
            if app.poll_history() {
                break;
            }
            let history_poll = app.history_loading().then_some(Duration::from_millis(75));
            let expiry = app
                .copy_until
                .map(|end| end.saturating_duration_since(Instant::now()));
            if expiry == Some(Duration::ZERO) {
                break;
            }
            let mirror_poll = sync.as_ref().map(|_| Duration::from_millis(500));
            if let Some(wait) = history_poll.into_iter().chain(expiry).chain(mirror_poll).min()
                && !event::poll(wait)?
            {
                if poll_mirror(&mut app, &mut sync) { break; }
                continue;
            }
            if read_input(&mut app, underlying.as_ref().unwrap_or(drawn.buffer))? {
                break;
            }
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
            app.copy_until = Some(Instant::now() + snepit::appearance::COPY_FLASH);
        }
    }
    Ok(())
}

fn poll_mirror(app: &mut App, session: &mut Option<snepit::SyncSession>) -> bool {
    if app.modal.is_some() { return false; }
    let Some(session) = session else { return false; };
    match session.poll(&mut app.vault) {
        Ok(None) => return false,
        Ok(Some(snepit::SyncUpdate::Synced)) => app.after_save("Vault synced"),
        Ok(Some(snepit::SyncUpdate::Review(review))) => {
            app.after_save("Mirror changes need review");
            app.modal = Some(modal::Modal::Merge(Box::new(merge::Merge::from_review(review))));
        }
        Err(e) => app.notice = format!("{e:#}"),
    }
    true
}

/// A burst of held motion only changes highlight colors, not the hit map or text.
/// Paint the latest endpoint rather than laying out the vault for each queued cell.
fn read_input(app: &mut App, screen: &Buffer) -> Result<bool> {
    let mut dirty = false;
    for _ in 0..32 {
        let event = event::read()?;
        let drag = matches!(&event, Event::Mouse(m) if m.kind == event::MouseEventKind::Drag(event::MouseButton::Left));
        dirty |= handle_event(app, event, screen);
        if !drag || !dirty || !event::poll(Duration::ZERO)? {
            break;
        }
    }
    Ok(dirty)
}

/// False means keep reading against the same frame, with no layout or redraw.
fn handle_event(app: &mut App, event: Event, screen: &Buffer) -> bool {
    let usable = view::usable(screen.area);
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => {
            let quit = app.modal.is_none()
                && (key.code == KeyCode::Char('q') && key.modifiers == KeyModifiers::NONE
                    || keys::ctrl(key, 'c'));
            if !usable && !quit {
                return false;
            }
            app.key(key);
        }
        Event::Paste(text) if usable => app.paste(&text),
        Event::Mouse(mouse) if usable => return app.mouse(mouse, screen),
        Event::Resize(..) | Event::FocusLost => app.pointer.cancel(),
        _ => return false,
    }
    true
}

/// Keep tabs and newlines, not terminal control characters, at display boundaries.
fn safe(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\t' | '\n'))
        .collect()
}

fn line(text: &str) -> String {
    safe(text).replace(['\n', '\t'], " ")
}
