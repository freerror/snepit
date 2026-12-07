use super::Vault;
use crate::model::{Collection, Id};
use anyhow::{Context, Result, ensure};
use std::collections::VecDeque;

const UNDO_LIMIT: usize = 16;

#[derive(Default)]
pub(super) struct SessionHistory {
    undo: VecDeque<Collection>,
    redo: VecDeque<Collection>,
}

impl Vault {
    pub(super) fn save_edit(&mut self, next: Collection, restored: Option<Id>) -> Result<()> {
        let before = (!self.collection().same_items(&next)).then(|| self.collection().clone());
        self.save(next, restored)?;
        if let Some(before) = before {
            if self.session.undo.len() == UNDO_LIMIT {
                self.session.undo.pop_front();
            }
            self.session.undo.push_back(before);
            self.session.redo.clear();
        }
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        self.collection().draft.is_none() && !self.session.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.collection().draft.is_none() && !self.session.redo.is_empty()
    }

    /// Undo a collection edit in this session by appending a Git revision.
    pub fn undo(&mut self) -> Result<()> {
        self.apply_checkpoint(false)
    }

    /// Redo a collection edit in this session by appending a Git revision.
    pub fn redo(&mut self) -> Result<()> {
        self.apply_checkpoint(true)
    }

    fn apply_checkpoint(&mut self, redo: bool) -> Result<()> {
        let current = self.collection();
        ensure!(
            current.draft.is_none(),
            "Resume or discard the parked draft before undo or redo"
        );
        let target = if redo {
            &self.session.redo
        } else {
            &self.session.undo
        };
        let checkpoint = target
            .back()
            .cloned()
            .context("No changes in this session to undo or redo")?;
        let next = current.with_current_workspace(checkpoint);
        let previous = current.clone();
        self.save(next, None)?;
        let SessionHistory { undo, redo: undone } = &mut self.session;
        let (from, to) = if redo { (undone, undo) } else { (undo, undone) };
        from.pop_back();
        to.push_back(previous);
        Ok(())
    }
}
