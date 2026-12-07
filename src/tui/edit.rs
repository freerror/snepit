use super::{
    App,
    keys::{Motion, ctrl, motion},
    safe,
};
use anyhow::{Result, ensure};
use crossterm::event::{KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers as M};
use ratatui::{
    layout::{Position, Rect},
    style::Style,
};
use ratatui_textarea::{CursorMove as C, TextArea};
use snepit::model::{Collection, Context, Draft, parse_tags};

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
    line_ending: &'static str,
    pub read_only: bool,
    original: String,
}

impl Field {
    pub fn new(label: &'static str, value: &str, multiline: bool) -> Self {
        // TextArea works in logical lines. Only allow edits when joining those
        // lines with the stored delimiter can reproduce the original exactly.
        let line_ending = if multiline && value.contains("\r\n") {
            "\r\n"
        } else if multiline && value.contains('\r') {
            "\r"
        } else {
            "\n"
        };
        let display = if multiline {
            safe(&normalize_breaks(value))
        } else {
            super::line(value)
        };
        let read_only = !display.split('\n').eq(value.split(line_ending));
        let mut text = TextArea::new(display.split('\n').map(str::to_string).collect());
        text.set_cursor_line_style(Style::default());
        Self {
            label,
            text,
            multiline,
            rect: Rect::ZERO,
            line_ending,
            read_only,
            original: value.to_owned(),
        }
    }

    pub fn value(&self) -> String {
        if self.read_only {
            return self.original.clone();
        }
        self.text.lines().join(self.line_ending)
    }

    fn edited_value(&self) -> Option<String> {
        let changed = !self.read_only
            && !self
                .text
                .lines()
                .iter()
                .eq(self.original.split(self.line_ending));
        changed.then(|| self.value())
    }

    fn ensure_editable(&self) -> Result<()> {
        ensure!(
            !self.read_only,
            "{} is read-only: editing would change stored line endings or control characters",
            self.label
        );
        Ok(())
    }

    pub fn paste(&mut self, text: &str) -> Result<()> {
        self.ensure_editable()?;
        ensure!(
            self.multiline || !text.chars().any(char::is_control),
            "{} needs one line of text. Use Content or Notes for multiline paste.",
            self.label
        );
        ensure!(
            !text
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t')),
            "Paste rejected: unsupported control character; nothing inserted"
        );
        // Terminals may send bare CR; preserve every logical break, including the last.
        self.text.insert_str(normalize_breaks(text));
        Ok(())
    }

    pub(super) fn select_all(&mut self) {
        // TextArea::select_all jumps to (u16::MAX, u16::MAX), short of EOF for large fields.
        self.text.move_cursor(C::Jump(0, 0));
        self.text.start_selection();
        self.text.move_cursor(C::Bottom);
        self.text.move_cursor(C::End);
    }

    pub fn point_at(&mut self, pos: Position) {
        let (top, left) = self.text.scroll_offset();
        let cursor = self.text.screen_to_data(
            usize::from(top) + usize::from(pos.y - self.rect.y - 1),
            usize::from(left) + usize::from(pos.x - self.rect.x - 1),
        );
        self.navigate(C::Jump(
            cursor.0.try_into().unwrap_or(u16::MAX),
            cursor.1.try_into().unwrap_or(u16::MAX),
        ));
    }

    fn navigate(&mut self, motion: C) {
        self.text.cancel_selection();
        self.text.move_cursor(motion);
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
            K::Left => self.navigate(C::Back),
            K::Right => self.navigate(C::Forward),
            K::Up => self.navigate(C::Up),
            K::Down => self.navigate(C::Down),
            K::Home => self.navigate(C::Head),
            K::End => self.navigate(C::End),
            K::Backspace => {
                self.text.delete_char();
            }
            K::Delete => {
                self.text.delete_next_char();
            }
            K::Enter if self.multiline => self.text.insert_newline(),
            // Crossterm decodes a raw, unbracketed LF as Ctrl+j.
            K::Char('j') if self.multiline && key.modifiers == M::CONTROL => {
                self.text.insert_newline()
            }
            K::Char(ch) if !ch.is_control() && !key.modifiers.intersects(M::CONTROL | M::ALT) => {
                self.text.insert_char(ch)
            }
            _ => {}
        }
    }
}

fn normalize_breaks(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub struct Editor {
    pub document: Document,
    pub fields: Vec<Field>,
    pub index: usize,
    pub insert: bool,
    pub expand_on_copy: Option<bool>, // Only snippet documents have this control.
    pending_g: bool,
    discard_armed: bool,
}

impl Editor {
    pub fn new(document: Document, notes: bool, insert: bool, data: &Collection) -> Self {
        let mut fields = fields(&document, data);
        if insert && !notes && matches!(&document, Document::Item(Draft::Snippet(None, _))) {
            fields[0].select_all();
        }
        let index = if notes { fields.len() - 1 } else { 0 };
        let expand_on_copy = match &document {
            Document::Item(Draft::Snippet(_, s)) => Some(s.expand_on_copy),
            _ => None,
        };
        Self {
            document,
            expand_on_copy,
            fields,
            index,
            insert,
            pending_g: false,
            discard_armed: false,
        }
    }

    pub fn key(&mut self, app: &mut App, key: KeyEvent) -> Result<bool> {
        if ctrl(key, 'x') {
            return Ok(key.kind == KeyEventKind::Press && self.discard(app));
        }
        self.discard_armed = false;
        if ctrl(key, 't')
            && let Some(enabled) = &mut self.expand_on_copy
        {
            if key.kind == KeyEventKind::Press {
                *enabled = !*enabled;
            }
            return Ok(false);
        }
        if ctrl(key, 's') {
            let close = !matches!(self.document, Document::Scratch(_));
            app.save_document(self.updated())?;
            return Ok(close);
        }
        if matches!(key.code, K::Esc | K::Tab | K::BackTab) {
            self.fields[self.index].text.cancel_selection();
        }
        match key.code {
            _ if self.insert && ctrl(key, 'a') => self.fields[self.index].select_all(),
            K::Esc if self.insert => self.insert = false,
            K::Esc => {
                let updated = self.updated();
                app.leave_editor(&self.document, updated)?;
                return Ok(true);
            }
            K::Tab => self.index = (self.index + 1) % self.fields.len(),
            K::BackTab => self.index = (self.index + self.fields.len() - 1) % self.fields.len(),
            _ if self.insert => {
                self.fields[self.index].ensure_editable()?;
                self.fields[self.index].insert(key);
            }
            K::Char('d') if key.modifiers.is_empty() => {
                let field = &mut self.fields[self.index];
                field.ensure_editable()?;
                field.select_all();
                field.text.cut();
            }
            K::Char('r') if key.modifiers.is_empty() => {
                if let Document::Item(Draft::Project(Some(id), _, _)) = self.document {
                    app.request_archive(super::modal::Target::Project(id))?;
                }
            }
            _ => self.normal(app, key),
        }
        Ok(false)
    }

    fn discard(&mut self, app: &mut App) -> bool {
        if self.discard_armed {
            app.notice = "Editor closed without saving; parked draft unchanged".into();
            return true;
        }
        self.discard_armed = true;
        app.notice = "Press Ctrl+x again to close without saving".into();
        false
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
            _ => {}
        }
    }

    pub fn paste(&mut self, text: &str) -> Result<()> {
        self.discard_armed = false;
        self.pending_g = false;
        // Bracketed paste is literal text, not a sequence of editor commands.
        self.fields[self.index].paste(text)
    }

    pub fn point_at(&mut self, pos: Position) {
        self.discard_armed = false;
        let Some(i) = self
            .fields
            .iter()
            .position(|field| field.rect.contains(pos))
        else {
            return;
        };
        self.fields[self.index].text.cancel_selection();
        self.index = i;
        self.fields[i].point_at(pos);
    }

    fn updated(&self) -> Document {
        let mut result = self.document.clone();
        // The editor's safe display projection is never written back for untouched fields.
        let value = |i: usize| self.fields[i].edited_value();
        let trimmed = |i| value(i).map(|text| text.trim().to_owned());
        let tags = |i| value(i).map(|text| parse_tags(&text));
        match &mut result {
            Document::Item(Draft::Snippet(_, snippet)) => {
                replace(&mut snippet.expand_on_copy, self.expand_on_copy);
                replace(&mut snippet.title, trimmed(0));
                replace(&mut snippet.tags, tags(1));
                replace(&mut snippet.body, value(2));
                replace(&mut snippet.notes, value(3));
            }
            Document::Item(Draft::Project(_, project, path)) => {
                replace(&mut project.title, trimmed(0));
                if let Some(edited) = value(1) { *path = Some(edited); }
                replace(&mut project.notes, value(2));
            }
            Document::Context(_, context) => {
                replace(&mut context.name, trimmed(0));
                replace(&mut context.tags, tags(1));
            }
            Document::Scratch(text) => replace(text, value(0)),
        }
        result
    }
}

fn replace<T>(target: &mut T, edited: Option<T>) {
    if let Some(edited) = edited {
        *target = edited;
    }
}

fn fields(document: &Document, data: &Collection) -> Vec<Field> {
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
        Document::Item(draft @ Draft::Project(_, project, _)) => vec![
            Field::new("Project title", &project.title, false),
            Field::new("Parent path (existing project; blank for root)", &draft.parent_path(data).unwrap_or_default(), false),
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
