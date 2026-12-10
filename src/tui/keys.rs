use super::{
    App,
    app::Pane,
    modal::{Modal, PromptKind},
};
use anyhow::Result;
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
use snepit::query::{Filter, Sort};

#[derive(Clone, Copy)]
pub enum Motion {
    First,
    Last,
    Next,
    Prev,
}

impl Motion {
    pub fn index(self, current: usize, count: usize) -> usize {
        match self {
            Self::First => 0,
            Self::Last => count.saturating_sub(1),
            Self::Next => current.saturating_add(1).min(count.saturating_sub(1)),
            Self::Prev => current.saturating_sub(1),
        }
    }
}

pub fn ctrl(key: KeyEvent, ch: char) -> bool {
    matches!(key.code, K::Char(value) if value.eq_ignore_ascii_case(&ch))
        && key.modifiers.contains(M::CONTROL)
}

pub fn motion(pending_g: &mut bool, key: KeyEvent) -> Option<Motion> {
    let gg = *pending_g;
    *pending_g = false;
    if key.modifiers.intersects(M::ALT | M::CONTROL) {
        return None;
    }
    match key.code {
        K::Up | K::Char('k') => Some(Motion::Prev),
        K::Down | K::Char('j') => Some(Motion::Next),
        K::Char('G') => Some(Motion::Last),
        K::Char('g') if gg => Some(Motion::First),
        K::Char('g') => {
            *pending_g = true;
            None
        }
        _ => None,
    }
}

impl App {
    pub fn normal_key(&mut self, key: KeyEvent) -> Result<()> {
        if ctrl(key, 'c') {
            self.quit = true;
            return Ok(());
        }
        if self.focus == Pane::Middle && ctrl(key, 'a') {
            self.marks.select_all(&self.snippets);
            return Ok(());
        }
        if ctrl(key, 'l') {
            self.redraw = true;
            return Ok(());
        }
        if ctrl(key, 'r') {
            self.vault.redo()?;
            self.after_save("Change redone as a new revision");
            return Ok(());
        }
        if key.modifiers.contains(M::ALT) && key.code == K::Char('p') {
            return self.create_project(self.filter.project);
        }
        if let Some(nav) = motion(&mut self.pending_g, key) {
            self.move_in_pane(nav);
            return Ok(());
        }
        if key.modifiers.intersects(M::CONTROL | M::ALT) {
            return Ok(());
        }
        match key.code {
            K::Char('q') => self.quit = true,
            K::Char(',') => self.open_sync_settings(),
            K::Char('T') => self.next_theme(),
            K::Char('I') => self.modal = Some(Modal::Merge(Box::new(super::merge::Merge::new()))),
            K::Char('?') => self.modal = Some(Modal::help()),
            K::Tab => {
                self.focus = match self.focus {
                    Pane::Left => Pane::Middle,
                    Pane::Middle => Pane::Right,
                    Pane::Right => Pane::Left,
                }
            }
            K::Char('h') | K::Left => {
                self.focus = match self.focus {
                    Pane::Right => Pane::Middle,
                    _ => Pane::Left,
                }
            }
            K::Char('l') | K::Right => {
                self.focus = match self.focus {
                    Pane::Left => Pane::Middle,
                    _ => Pane::Right,
                }
            }
            code if self.filter_key(code) => {}
            code => return self.item_key(code),
        }
        Ok(())
    }

    fn filter_key(&mut self, code: K) -> bool {
        match code {
            K::Esc if self.marks.count() != 0 => self.marks.clear(),
            K::Esc if self.scratch_open => self.scratch_open = false,
            K::Esc => {
                self.filter = Filter {
                    sort: self.filter.sort,
                    ..Filter::default()
                };
                self.project_search.clear();
                self.right_search.clear();
                self.filter_history();
                self.sync();
                self.notice = "Filters cleared".into();
            }
            K::Char('/') => self.search(match self.focus {
                Pane::Left => PromptKind::Projects,
                Pane::Middle => PromptKind::Titles,
                Pane::Right => PromptKind::History,
            }),
            K::Char('f') => self.search(PromptKind::Content),
            K::Char('#') => self.search(PromptKind::Tags),
            K::Char('S') => self.status_filter(),
            K::Char('o') => {
                self.filter.sort = match self.filter.sort {
                    Sort::Name => Sort::Recent,
                    Sort::Recent => Sort::Name,
                };
                self.sync();
            }
            K::Char('C') => {
                self.filter.archived = !self.filter.archived;
                self.sync();
            }
            K::Char('w') => self.project_picker(),
            K::Char('c') => self.context_picker(),
            K::Char('[') => self.context_by_name("Home"),
            K::Char(']') => self.context_by_name("Work"),
            _ => return false,
        }
        true
    }

    fn item_key(&mut self, code: K) -> Result<()> {
        match code {
            K::Enter => self.enter()?,
            K::Char('a') => self.add_at_selection()?,
            K::Char('e') => self.edit(false)?,
            K::Char('n') => self.edit(true)?,
            K::Char('v') => self.preview()?,
            K::Char('s') => self.set_status()?,
            K::Char('m' | 'M') => self.move_picker()?,
            K::Char('r') => self.archive()?,
            K::Char('b') if self.focus == Pane::Middle => {
                self.marks.toggle(self.selected_snippet()?)
            }
            K::Char('B') if self.focus == Pane::Middle => self.confirm_marked_delete()?,
            K::Char('D') if self.focus == Pane::Middle && self.marks.count() != 0 => {
                self.confirm_marked_delete()?
            }
            K::Char('D') => self.confirm_delete()?,
            K::Char('y') => self.copy_or_fill(false)?,
            K::Char('i') => self.copy_text(self.selected_snippet()?.to_string()),
            K::Char('F') => self.copy_or_fill(true)?,
            K::Char('Y') => self.copy_list(),
            K::Char('P') => self.paste_snippet()?,
            K::Char('H') => self.history_focus()?,
            K::Char('x') if self.focus == Pane::Right => self.compare()?,
            K::Char('R') if self.focus == Pane::Right => self.confirm_restore()?,
            K::Char('R') => self.deleted_snippet_picker(),
            K::Char('\\') => self.scratch(),
            K::Char('U') => self.resume_draft()?,
            K::Char('X') => self.confirm_discard()?,
            K::Char('u') => {
                self.vault.undo()?;
                self.after_save("Change undone as a new revision");
            }
            _ => {}
        }
        Ok(())
    }
}
