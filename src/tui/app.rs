use super::{history::HistoryLoad, keys::Motion, modal::Modal};
use crossterm::event::{KeyEvent, MouseEvent, MouseEventKind};
use ratatui::{layout::Rect, widgets::ListState};
use snepit::{
    Revision, Vault,
    model::{Collection, Id, Snippet},
    query::{Filter, fuzzy},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Context(Option<usize>),
    Project(Option<Id>),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Pane {
    Left,
    #[default]
    Middle,
    Right,
}

pub struct App {
    // Drop (cancel and join) the worker before releasing the vault's session lock.
    pub(super) history_load: HistoryLoad,
    pub vault: Vault,
    pub filter: Filter,
    pub project_search: String,
    pub right_search: String,
    pub focus: Pane,
    pub navigation: Vec<Nav>,
    pub snippets: Vec<Id>,
    versions: Vec<Revision>,
    history_for: Option<Id>,
    pub shown: Vec<usize>,
    pub left: ListState,
    pub middle: ListState,
    pub right: ListState,
    pub lists: [Rect; 3],
    pub modal: Option<Modal>,
    pub notice: String,
    pub copied: Option<Snippet>,
    pub clipboard: Option<String>,
    pub scratch_open: bool,
    pub pending_g: bool,
    pub quit: bool,
    pub redraw: bool,
}

impl App {
    pub fn new(vault: Vault) -> Self {
        let mut app = Self {
            vault,
            filter: Filter::default(),
            project_search: String::new(),
            right_search: String::new(),
            focus: Pane::Middle,
            navigation: Vec::new(),
            snippets: Vec::new(),
            versions: Vec::new(),
            history_for: None,
            history_load: HistoryLoad::default(),
            shown: Vec::new(),
            left: ListState::default(),
            middle: ListState::default(),
            right: ListState::default(),
            lists: [Rect::ZERO; 3],
            modal: None,
            notice: "w then a: add project  •  Alt+p shortcut".into(),
            copied: None,
            clipboard: None,
            scratch_open: false,
            pending_g: false,
            quit: false,
            redraw: false,
        };
        app.sync();
        app
    }

    pub fn data(&self) -> &Collection {
        self.vault.collection()
    }
    pub fn nav(&self) -> Option<Nav> {
        self.left
            .selected()
            .and_then(|i| self.navigation.get(i))
            .copied()
    }
    pub fn snippet_id(&self) -> Option<Id> {
        self.middle
            .selected()
            .and_then(|i| self.snippets.get(i))
            .copied()
    }
    pub fn snippet(&self) -> Option<&Snippet> {
        self.snippet_id()
            .and_then(|id| self.data().snippets.get(&id))
    }
    pub fn revision(&self) -> Option<&Revision> {
        self.right
            .selected()
            .and_then(|i| self.shown.get(i))
            .map(|i| &self.versions[*i])
    }
    pub fn displayed_versions(&self) -> impl Iterator<Item = &Revision> {
        self.shown.iter().map(|i| &self.versions[*i])
    }

    pub fn sync(&mut self) {
        self.filter.project = self.filter.project.filter(|id| {
            self.data()
                .projects
                .get(id)
                .is_some_and(|p| p.archived == self.filter.archived)
        });
        let nav = self.nav();
        let snippet = self.snippet_id();
        self.navigation = self.navigation_items();
        self.snippets = self.filter.snippets(self.data());
        let left = self.navigation.iter().position(|item| Some(*item) == nav);
        let middle = self.snippets.iter().position(|item| Some(*item) == snippet);
        retain_index(&mut self.left, left, self.navigation.len());
        retain_index(&mut self.middle, middle, self.snippets.len());
        self.sync_history();
    }

    fn navigation_items(&self) -> Vec<Nav> {
        let contexts = (0..self.data().contexts.len()).map(|i| Nav::Context(Some(i)));
        let projects = self
            .filter
            .projects(self.data(), &self.project_search)
            .into_iter()
            .map(|id| Nav::Project(Some(id)));
        [Nav::Context(None)]
            .into_iter()
            .chain(contexts)
            .chain([Nav::Project(None)])
            .chain(projects)
            .collect()
    }

    pub fn select_snippet(&mut self, id: Id) {
        if let Some(i) = self.snippets.iter().position(|item| *item == id) {
            self.middle.select(Some(i));
        }
        self.sync_history();
    }

    pub(super) fn history_is_current(&self) -> bool {
        self.snippet_id() == self.history_for
    }

    pub fn sync_history(&mut self) {
        if self.history_is_current() {
            return;
        }
        self.history_for = None;
        self.versions.clear();
        if let Some(id) = self.snippet_id() {
            match self.vault.cached_history(id) {
                Ok(Some(versions)) => {
                    self.history_for = Some(id);
                    self.versions = versions;
                }
                Ok(None) => {}
                Err(error) => self.history_failed(format_args!("{error:#}")),
            }
        }
        self.right.select(None);
        self.filter_history();
    }

    pub fn filter_history(&mut self) {
        self.shown = self
            .versions
            .iter()
            .enumerate()
            .filter_map(|(i, version)| {
                fuzzy(&self.right_search, &super::labels::version_label(version)).then_some(i)
            })
            .collect();
        retain_index(&mut self.right, None, self.shown.len());
    }

    pub fn after_save(&mut self, message: &str) {
        self.notice = message.to_owned();
        self.filter.context = self
            .filter
            .context
            .filter(|i| *i < self.data().contexts.len());
        self.history_for = None;
        self.versions.clear();
        self.filter_history();
        self.sync();
    }

    pub fn copy_text(&mut self, text: String) {
        // Terminals have different OSC 52 limits. P can still paste a large snippet internally.
        if text.len() > 60_000 {
            self.notice =
                "Too large for terminal clipboard (P still works after snippet copy)".into();
        } else {
            self.clipboard = Some(text);
            self.notice = "Copy sent to terminal clipboard (requires OSC 52 support)".into();
        }
    }

    pub fn key(&mut self, key: KeyEvent) {
        let result = if let Some(mut modal) = self.modal.take() {
            let result = modal.key(self, key);
            if !matches!(result, Ok(true)) {
                self.modal = Some(modal);
            }
            result.map(|_| ())
        } else {
            self.normal_key(key)
        };
        if let Err(error) = result {
            self.notice = format!("{error:#}");
        }
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(modal) = &mut self.modal
            && let Err(error) = modal.paste(text)
        {
            self.notice = error.to_string();
        }
    }

    pub fn move_in_pane(&mut self, motion: Motion) {
        match self.focus {
            Pane::Left => move_list(&mut self.left, self.navigation.len(), motion),
            Pane::Middle => move_list(&mut self.middle, self.snippets.len(), motion),
            Pane::Right => move_list(&mut self.right, self.shown.len(), motion),
        }
        self.sync_history();
    }

    pub fn mouse(&mut self, mouse: MouseEvent) {
        if let Some(modal) = &mut self.modal {
            modal.mouse(mouse);
            return;
        }
        let pos = ratatui::layout::Position::new(mouse.column, mouse.row);
        let Some(index) = self.lists.iter().position(|rect| rect.contains(pos)) else {
            return;
        };
        self.focus = [Pane::Left, Pane::Middle, Pane::Right][index];
        match mouse.kind {
            MouseEventKind::ScrollUp => self.move_in_pane(Motion::Prev),
            MouseEventKind::ScrollDown => self.move_in_pane(Motion::Next),
            MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                self.click(index, mouse.row)
            }
            _ => {}
        }
    }

    fn click(&mut self, index: usize, row: u16) {
        let Some(relative) = row.checked_sub(self.lists[index].y + 1) else {
            return;
        };
        if relative >= self.lists[index].height.saturating_sub(2) {
            return;
        }
        let (state, count, height) = match self.focus {
            Pane::Left => (&mut self.left, self.navigation.len(), 1),
            Pane::Middle => (&mut self.middle, self.snippets.len(), 2),
            Pane::Right => (&mut self.right, self.shown.len(), 1),
        };
        let target = state.offset() + usize::from(relative) / height;
        if target < count {
            state.select(Some(target));
        }
        self.sync_history();
    }
}

pub fn retain_index(state: &mut ListState, found: Option<usize>, count: usize) {
    state.select(if count == 0 {
        None
    } else {
        Some(found.or(state.selected()).unwrap_or(0).min(count - 1))
    });
}

pub fn move_list(state: &mut ListState, count: usize, motion: Motion) {
    if count == 0 {
        return;
    }
    state.select(Some(motion.index(state.selected().unwrap_or(0), count)));
}
