use super::{
    App,
    keys::{Motion, ctrl, motion},
    safe,
};
use anyhow::Result;
use crossterm::event::{
    KeyCode as K, KeyEvent, KeyModifiers as M, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{
    layout::{Position, Rect},
    style::Style,
};
use snepit::model::{Context, Draft, parse_tags};
use tui_textarea::{CursorMove as C, TextArea};

#[derive(Clone, PartialEq, Eq)]
pub enum Document {
    Item(Draft),
    Context(Option<usize>, Context),
    Scratch(String),
}

pub struct Field {
    pub label: &'static str,
    pub text: TextArea<'static>,
    pub multiline: bool,
    pub rect: Rect,
}

impl Field {
    pub fn new(label: &'static str, value: &str, multiline: bool) -> Self {
        let value = if multiline {
            safe(value)
        } else {
            super::line(value)
        };
        let mut text = TextArea::new(value.split('\n').map(str::to_string).collect());
        text.set_cursor_line_style(Style::default());
        Self {
            label,
            text,
            multiline,
            rect: Rect::ZERO,
        }
    }

    pub fn value(&self) -> String {
        self.text.lines().join("\n")
    }

    pub fn paste(&mut self, text: &str) {
        if self.multiline {
            self.text.insert_str(text);
        } else {
            self.text.insert_str(super::line(text));
        }
    }

    pub fn insert(&mut self, key: KeyEvent) {
        if ctrl(key, 'z') && !key.modifiers.contains(M::SHIFT) {
            self.text.undo();
            return;
        }
        if ctrl(key, 'y') || ctrl(key, 'z') {
            self.text.redo();
            return;
        }
        match key.code {
            K::Left => self.text.move_cursor(C::Back),
            K::Right => self.text.move_cursor(C::Forward),
            K::Up => self.text.move_cursor(C::Up),
            K::Down => self.text.move_cursor(C::Down),
            K::Home => self.text.move_cursor(C::Head),
            K::End => self.text.move_cursor(C::End),
            K::Backspace => {
                self.text.delete_char();
            }
            K::Delete => {
                self.text.delete_next_char();
            }
            K::Enter if self.multiline => self.text.insert_newline(),
            K::Char(ch) if !ch.is_control() && !key.modifiers.intersects(M::CONTROL | M::ALT) => {
                self.text.insert_char(ch)
            }
            _ => {}
        }
    }
}

pub struct Editor {
    pub document: Document,
    pub fields: Vec<Field>,
    pub index: usize,
    pub insert: bool,
    pending_g: bool,
}

impl Editor {
    pub fn new(document: Document, notes: bool, insert: bool) -> Self {
        let fields = fields(&document);
        let index = if notes { fields.len() - 1 } else { 0 };
        Self {
            document,
            fields,
            index,
            insert,
            pending_g: false,
        }
    }

    pub fn key(&mut self, app: &mut App, key: KeyEvent) -> Result<bool> {
        if ctrl(key, 's') {
            let close = !matches!(self.document, Document::Scratch(_));
            let updated = self.updated();
            app.save_document(updated.clone())?;
            self.document = updated;
            return Ok(close);
        }
        match key.code {
            K::Esc if self.insert => self.insert = false,
            K::Esc => {
                let updated = self.updated();
                app.leave_editor(&self.document, updated)?;
                return Ok(true);
            }
            K::Tab => self.index = (self.index + 1) % self.fields.len(),
            K::BackTab => self.index = (self.index + self.fields.len() - 1) % self.fields.len(),
            _ if self.insert => self.fields[self.index].insert(key),
            K::Char('r') if key.modifiers.is_empty() => {
                if let Document::Item(Draft::Project(Some(id), _)) = self.document {
                    app.archive_target(super::modal::Target::Project(id))?;
                }
            }
            _ => self.normal(app, key),
        }
        Ok(false)
    }

    fn normal(&mut self, app: &mut App, key: KeyEvent) {
        let field = &mut self.fields[self.index];
        if ctrl(key, 'r') {
            field.text.redo();
            return;
        }
        if key.modifiers.intersects(M::CONTROL | M::ALT) {
            return;
        }
        if let Some(nav) = motion(&mut self.pending_g, key) {
            field.text.move_cursor(match nav {
                Motion::First => C::Top,
                Motion::Last => C::Bottom,
                Motion::Next => C::Down,
                Motion::Prev => C::Up,
            });
            return;
        }
        match key.code {
            K::Char('i') => self.insert = true,
            K::Char('a') => {
                field.text.move_cursor(C::Forward);
                self.insert = true;
            }
            K::Char('h') | K::Left => field.text.move_cursor(C::Back),
            K::Char('l') | K::Right => field.text.move_cursor(C::Forward),
            K::Char('u') => {
                field.text.undo();
            }
            K::Char('y') => app.copy_text(field.value()),
            K::Char('d') => {
                field.text.select_all();
                field.text.cut();
            }
            _ => {}
        }
    }

    pub fn paste(&mut self, text: &str) {
        if self.insert {
            self.fields[self.index].paste(text);
        }
    }

    pub fn mouse(&mut self, mouse: MouseEvent) {
        let pos = Position::new(mouse.column, mouse.row);
        let Some(i) = self
            .fields
            .iter()
            .position(|field| field.rect.contains(pos))
        else {
            return;
        };
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.index = i;
                let r = self.fields[i].rect;
                self.fields[i].text.move_cursor(C::Jump(
                    mouse.row.saturating_sub(r.y + 1),
                    mouse.column.saturating_sub(r.x + 1),
                ));
            }
            MouseEventKind::ScrollUp => self.fields[i].text.move_cursor(C::Up),
            MouseEventKind::ScrollDown => self.fields[i].text.move_cursor(C::Down),
            _ => {}
        }
    }

    fn updated(&self) -> Document {
        let mut result = self.document.clone();
        let value = |i: usize| self.fields[i].value();
        match &mut result {
            Document::Item(Draft::Snippet(_, snippet)) => {
                snippet.title = value(0).trim().to_owned();
                snippet.tags = parse_tags(&value(1));
                snippet.body = value(2);
                snippet.notes = value(3);
            }
            Document::Item(Draft::Project(_, project)) => {
                project.title = value(0).trim().to_owned();
                project.notes = value(1);
            }
            Document::Context(_, context) => {
                context.name = value(0).trim().to_owned();
                context.tags = parse_tags(&value(1));
            }
            Document::Scratch(text) => *text = value(0),
        }
        result
    }
}

fn fields(document: &Document) -> Vec<Field> {
    let tags = |values: &std::collections::BTreeSet<String>| {
        values.iter().cloned().collect::<Vec<_>>().join(", ")
    };
    match document {
        Document::Item(Draft::Snippet(_, snippet)) => vec![
            Field::new("Title", &snippet.title, false),
            Field::new("Tags (comma separated)", &tags(&snippet.tags), false),
            Field::new("Content", &snippet.body, true),
            Field::new("Notes", &snippet.notes, true),
        ],
        Document::Item(Draft::Project(_, project)) => vec![
            Field::new("Project title", &project.title, false),
            Field::new("Notes", &project.notes, true),
        ],
        Document::Context(_, context) => vec![
            Field::new("Context name", &context.name, false),
            Field::new(
                "Required tags (comma separated)",
                &tags(&context.tags),
                false,
            ),
        ],
        Document::Scratch(text) => vec![Field::new("Scratch buffer", text, true)],
    }
}
