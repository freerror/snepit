use super::App;
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::{Block, Paragraph},
};
use snepit::appearance::{Mode, Scheme, THEMES};

pub fn terminal_mode() -> Mode {
    THEMES.mode.unwrap_or_else(|| {
        let colors = std::env::var("COLORFGBG").unwrap_or_default();
        match colors.rsplit(';').next().and_then(|n| n.parse::<u8>().ok()) {
            Some(7 | 9..=15 | 231 | 244..=255) => Mode::Light,
            _ => Mode::Dark,
        }
    })
}

impl App {
    pub fn next_theme(&mut self) {
        self.scheme = match self.scheme {
            None => Scheme::ALL.first().copied(),
            Some(current) => Scheme::ALL
                .windows(2)
                .find(|pair| pair[0] == current)
                .map(|pair| pair[1]),
        };
        self.notice = format!("Theme: {}", self.scheme.map_or("Terminal", Scheme::name));
    }
}

/// Resolve the terminal's default, focus and selection colors after widget layout.
/// Leave explicit widget styles and the user's terminal defaults alone in Terminal mode.
pub fn tint(buffer: &mut Buffer, scheme: Option<Scheme>, mode: Mode) {
    let Some(scheme) = scheme else {
        return;
    };
    let accent = Color::from(THEMES.accent(scheme, mode));
    let (canvas, ink) = match mode {
        Mode::Dark => ([27; 3], [225; 3]),
        Mode::Light => ([248; 3], [32; 3]),
    };
    let selection = Color::from(mode.selection());
    for c in &mut buffer.content {
        c.fg = match c.fg {
            _ if c.bg == Color::Blue => accent,
            Color::Reset => ink.into(),
            Color::Cyan => accent,
            color => color,
        };
        c.bg = match c.bg {
            Color::Reset => canvas.into(),
            Color::Blue => selection,
            color => color,
        };
        if c.modifier.contains(Modifier::REVERSED) {
            c.fg = selection;
            c.bg = accent;
        }
    }
}

pub fn copied(frame: &mut Frame<'_>, app: &App) {
    let area = frame.area();
    let (w, h) = (14.min(area.width), 3.min(area.height));
    let rect = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let (bg, fg) = app.scheme.map_or((Color::Blue, Color::White), |s| {
        (
            app.theme_mode.selection().into(),
            THEMES.accent(s, app.theme_mode).into(),
        )
    });
    let style = Style::default().bg(bg).fg(fg).add_modifier(Modifier::BOLD);
    frame.render_widget(ratatui::widgets::Clear, rect);
    frame.render_widget(
        Paragraph::new("Copied")
            .centered()
            .style(style)
            .block(Block::bordered().style(style)),
        rect,
    );
    frame
        .buffer_mut()
        .set_style(app.copy_button, style.add_modifier(Modifier::REVERSED));
}
