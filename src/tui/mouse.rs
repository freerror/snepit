use super::{App, app::Pane, modal::Modal};
use crossterm::event::{MouseButton::Left, MouseEvent, MouseEventKind as Kind};
use ratatui::{
    buffer::{Buffer, CellWidth},
    layout::{Margin, Position, Rect},
    style::Color,
};
use std::ops::Range;

/// Only the interiors of widgets on the frontmost screen participate.
#[derive(Default)]
pub struct Pointer {
    pub regions: Vec<Rect>,
    held: Option<Selection>,
}

impl Pointer {
    pub fn register(&mut self, panel: Rect) {
        self.regions.push(panel.inner(Margin::new(1, 1)));
    }

    pub fn cancel(&mut self) {
        self.held = None;
    }

    pub fn cancel_in(&mut self, panel: Rect) {
        if self.held.is_some_and(|s| panel.contains(s.start)) {
            self.cancel();
        }
    }

    pub fn highlight(&mut self, buffer: &mut Buffer) {
        if let Some(s) = self.held {
            if !self.regions.contains(&s.area) {
                self.cancel();
            } else if s.start != s.end {
                for (y, cols) in s.rows() {
                    for x in s.glyph_start(buffer, y, cols.start)..cols.end {
                        buffer[(x, y)].set_bg(Color::Blue).set_fg(Color::White);
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Selection {
    area: Rect,
    start: Position,
    end: Position,
    dragged: bool,
}

impl Selection {
    fn endpoint(&self, pos: Position) -> Position {
        Position::new(
            pos.x.clamp(self.area.x, self.area.right() - 1),
            pos.y.clamp(self.area.y, self.area.bottom() - 1),
        )
    }

    fn rows(self) -> impl Iterator<Item = (u16, Range<u16>)> {
        let (mut a, mut b) = (self.start, self.end);
        if (a.y, a.x) > (b.y, b.x) {
            std::mem::swap(&mut a, &mut b);
        }
        (a.y..=b.y).map(move |y| {
            let left = if y == a.y { a.x } else { self.area.x };
            let right = if y == b.y { b.x + 1 } else { self.area.right() };
            (y, left..right)
        })
    }

    // Include the whole glyph when a selection starts on its continuation cell.
    fn glyph_start(self, buffer: &Buffer, y: u16, left: u16) -> u16 {
        let mut x = self.area.x;
        while x < left {
            let next = x.saturating_add(buffer[(x, y)].cell_width().max(1));
            if next > left {
                break;
            }
            x = next;
        }
        x
    }

    fn text(self, buffer: &Buffer) -> String {
        let mut lines = Vec::new();
        for (y, cols) in self.rows() {
            let mut line = String::new();
            let mut x = self.glyph_start(buffer, y, cols.start);
            while x < cols.end {
                let cell = &buffer[(x, y)];
                line.push_str(cell.symbol());
                x = x.saturating_add(cell.cell_width().max(1));
            }
            if cols.end == self.area.right() {
                line.truncate(line.trim_end_matches(' ').len());
            }
            lines.push(line);
        }
        lines.join("\n")
    }
}

impl App {
    /// Returns whether the event changed the visible UI. In particular, passive motion
    /// and orphan drags/releases must not focus a pane, update history, or request a frame.
    pub fn mouse(&mut self, mouse: MouseEvent, screen: &Buffer) -> bool {
        let pos = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            Kind::Down(Left) => {
                let had_selection = self.pointer.held.take().is_some();
                if self.copy_button.contains(pos) {
                    if let Err(error) = self.copy_visible() {
                        self.notice = error.to_string();
                    }
                    return true;
                }
                if let Some(&area) = self.pointer.regions.iter().find(|r| r.contains(pos)) {
                    self.pointer.held = Some(Selection {
                        area,
                        start: pos,
                        end: pos,
                        dragged: false,
                    });
                }
                had_selection
            }
            Kind::Drag(Left) => {
                let Some(s) = &mut self.pointer.held else {
                    return false;
                };
                let end = s.endpoint(pos);
                let changed = end != s.end;
                s.end = end;
                s.dragged |= changed;
                changed
            }
            Kind::Up(Left) => {
                let Some(mut s) = self.pointer.held.take() else {
                    return false;
                };
                s.end = s.endpoint(pos);
                if s.end != s.start {
                    self.copy_text(s.text(screen));
                } else if !s.dragged && pos == s.start {
                    self.point_at(pos, s.area);
                }
                true
            }
            _ => false,
        }
    }

    fn point_at(&mut self, pos: Position, region: Rect) {
        if let Some(modal) = &mut self.modal {
            match modal {
                Modal::SyncSettings(form) => form.point_at(pos),
                Modal::Fill(fill) => fill.field.point_at(pos),
                Modal::Editor(editor) => editor.point_at(pos),
                Modal::Prompt(_, field) => field.point_at(pos),
                Modal::Picker(picker) if picker.query.rect.contains(pos) => {
                    picker.searching = true;
                    picker.query.point_at(pos);
                }
                Modal::Picker(picker) => {
                    let i = picker.list.offset() + usize::from(pos.y - region.y);
                    if i < picker.visible.len() {
                        picker.searching = false;
                        picker.list.select(Some(i));
                    }
                }
                _ => {}
            }
        } else if let Some(index) = self.lists.iter().position(|r| r.contains(pos)) {
            self.focus = [Pane::Left, Pane::Middle, Pane::Right][index];
            self.click(index, pos.y);
        }
    }
}
