use super::App;
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::{Block, Paragraph},
};
use snepit::appearance::Scheme;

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
pub fn tint(buffer: &mut Buffer, scheme: Option<Scheme>) {
    let Some(scheme) = scheme else {
        return;
    };
    let p = scheme.palette();
    for c in &mut buffer.content {
        c.fg = match c.fg {
            Color::Reset => p.ink.into(),
            Color::Cyan => p.accent.into(),
            color => color,
        };
        c.bg = match c.bg {
            Color::Reset => p.canvas.into(),
            Color::Blue => p.selection.into(),
            color => color,
        };
        if c.modifier.contains(Modifier::REVERSED) {
            c.fg = p.selection.into();
            c.bg = p.ink.into();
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
        let p = s.palette();
        (p.selection.into(), p.ink.into())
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
