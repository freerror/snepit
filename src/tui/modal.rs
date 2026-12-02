use super::{
    App,
    app::{Nav, move_list, retain_index},
    edit::{Editor, Field},
    keys::{Motion, motion},
    line,
};
use anyhow::Result;
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M, MouseEvent, MouseEventKind};
use ratatui::widgets::ListState;
use snepit::{
    Revision,
    model::{Id, Status},
    query::fuzzy,
};

#[derive(Clone, Copy)]
pub enum Target {
    Project(Id),
    Snippet(Id),
}

#[derive(Clone, Copy)]
pub enum PromptKind {
    Projects,
    Titles,
    Content,
    Tags,
    History,
}

impl PromptKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Projects => "Search project paths",
            Self::Titles => "Search snippet titles",
            Self::Content => "Search snippet content",
            Self::Tags => "Filter by tags (comma separated; all must match)",
            Self::History => "Search properties and revision labels",
        }
    }
}

#[derive(Clone, Copy)]
pub enum PickerKind {
    Project,
    DeletedProjects,
    Context,
    Move(Target),
    SetStatus(Id),
    FilterStatus,
}

#[derive(Clone, Copy)]
pub enum Value {
    Nav(Nav),
    DeletedProject(Id),
    Project(Option<Id>),
    Status(Option<Status>),
}

pub struct Picker {
    pub title: &'static str,
    pub kind: PickerKind,
    pub choices: Vec<(String, Value)>,
    pub visible: Vec<usize>,
    pub list: ListState,
    pub query: Field,
    pub searching: bool,
    pending_g: bool,
}

impl Picker {
    pub fn new(title: &'static str, kind: PickerKind, choices: Vec<(String, Value)>) -> Self {
        let mut picker = Self {
            title,
            kind,
            choices,
            visible: Vec::new(),
            list: ListState::default(),
            query: Field::new("Filter", "", false),
            searching: false,
            pending_g: false,
        };
        picker.refresh();
        picker
    }

    fn refresh(&mut self) {
        let query = self.query.value();
        self.visible = self
            .choices
            .iter()
            .enumerate()
            .filter_map(|(i, (label, _))| fuzzy(&query, label).then_some(i))
            .collect();
        retain_index(&mut self.list, None, self.visible.len());
    }

    fn selected(&self) -> Option<Value> {
        self.list
            .selected()
            .and_then(|i| self.visible.get(i))
            .map(|i| self.choices[*i].1)
    }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> Result<bool> {
        if self.searching {
            match key.code {
                K::Esc | K::Enter => self.searching = false,
                _ => {
                    self.query.insert(key);
                    self.refresh();
                }
            }
            return Ok(false);
        }
        if let Some(step) = motion(&mut self.pending_g, key) {
            move_list(&mut self.list, self.visible.len(), step);
        }
        match key.code {
            K::Esc => return Ok(true),
            K::Char('/') => self.searching = true,
            K::Char('a') if key.modifiers.is_empty() => match self.kind {
                PickerKind::Project => {
                    app.create_project()?;
                    return Ok(true);
                }
                PickerKind::Context => {
                    app.create_context();
                    return Ok(true);
                }
                _ => {}
            },
            K::Char('R')
                if matches!(self.kind, PickerKind::Project)
                    && !key.modifiers.intersects(M::CONTROL | M::ALT) =>
            {
                app.deleted_project_picker();
                return Ok(true);
            }
            K::Enter | K::Char('e' | 'v' | 'D')
                if !key.modifiers.intersects(M::CONTROL | M::ALT) =>
            {
                if let Some(value) = self.selected() {
                    return app.pick(self.kind, value, key.code);
                }
            }
            _ => {}
        }
        Ok(false)
    }
}

pub enum Confirm {
    Delete(Target),
    Restore(Revision),
    RecoverProject(Id),
    Discard,
}

pub struct Preview {
    pub title: String,
    pub body: String,
    pub row: u16,
    pub col: u16,
    pub visible_rows: u16,
    pending_g: bool,
}

impl Preview {
    fn move_by(&mut self, step: Motion) {
        let last = self
            .body
            .split('\n')
            .count()
            .saturating_sub(usize::from(self.visible_rows));
        self.row = step
            .index(usize::from(self.row), last + 1)
            .min(u16::MAX as usize) as u16;
    }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> bool {
        if let Some(step) = motion(&mut self.pending_g, key) {
            self.move_by(step);
        }
        match key.code {
            K::Esc | K::Char('q') => return true,
            K::Char('h') | K::Left => self.col = self.col.saturating_sub(8),
            K::Char('l') | K::Right => self.col = self.col.saturating_add(8),
            K::Char('0') => self.col = 0,
            K::Char('y') => app.copy_text(self.body.clone()),
            _ => {}
        }
        false
    }
}

pub enum Modal {
    Editor(Box<Editor>),
    Prompt(PromptKind, Box<Field>),
    Picker(Box<Picker>),
    Confirm(String, Confirm),
    Preview(Preview),
}

impl Modal {
    pub fn picker(picker: Picker) -> Self {
        Self::Picker(Box::new(picker))
    }

    pub fn preview(title: &str, body: String) -> Self {
        Self::Preview(Preview {
            title: line(title),
            body,
            row: 0,
            col: 0,
            visible_rows: 1,
            pending_g: false,
        })
    }

    pub fn help() -> Self {
        Self::preview("Snepit help", super::help::HELP.into())
    }

    pub fn key(&mut self, app: &mut App, key: KeyEvent) -> Result<bool> {
        match self {
            Self::Editor(editor) => editor.key(app, key),
            Self::Picker(picker) => picker.key(app, key),
            Self::Preview(preview) => Ok(preview.key(app, key)),
            Self::Prompt(kind, field) => match key.code {
                K::Esc => Ok(true),
                K::Enter => {
                    app.apply_search(*kind, field.value());
                    Ok(true)
                }
                _ => {
                    field.insert(key);
                    Ok(false)
                }
            },
            Self::Confirm(_, action) => match key.code {
                K::Esc | K::Char('n') => Ok(true),
                K::Char('y') if !key.modifiers.intersects(M::CONTROL | M::ALT) => {
                    app.confirm(action)?;
                    Ok(true)
                }
                _ => Ok(false),
            },
        }
    }

    pub fn paste(&mut self, text: &str) -> Result<()> {
        match self {
            Self::Editor(editor) => editor.paste(text),
            Self::Prompt(_, field) => field.paste(text),
            Self::Picker(picker) if picker.searching => {
                picker.query.paste(text)?;
                picker.refresh();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn mouse(&mut self, mouse: MouseEvent) {
        let step = match mouse.kind {
            MouseEventKind::ScrollUp => Some(Motion::Prev),
            MouseEventKind::ScrollDown => Some(Motion::Next),
            _ => None,
        };
        match self {
            Self::Editor(editor) => editor.mouse(mouse),
            Self::Picker(picker) => {
                if let Some(step) = step {
                    move_list(&mut picker.list, picker.visible.len(), step);
                }
            }
            Self::Preview(preview) => {
                if let Some(step) = step {
                    preview.move_by(step);
                }
            }
            _ => {}
        }
    }
}
