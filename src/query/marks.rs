use crate::model::Id;
use std::collections::BTreeSet;

/// Marks belong to visible snippet IDs, not row numbers or the navigation cursor.
#[derive(Default)]
pub struct SnippetMarks(BTreeSet<Id>);

impl SnippetMarks {
    pub fn toggle(&mut self, id: Id) {
        if !self.0.remove(&id) {
            self.0.insert(id);
        }
    }

    pub fn select_all(&mut self, visible: &[Id]) {
        self.0 = visible.iter().copied().collect();
    }

    pub fn retain_visible(&mut self, visible: &[Id]) {
        if !self.0.is_empty() {
            self.0 = visible
                .iter()
                .copied()
                .filter(|id| self.contains(*id))
                .collect();
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn contains(&self, id: Id) -> bool {
        self.0.contains(&id)
    }
    pub fn count(&self) -> usize {
        self.0.len()
    }
    pub fn ids(&self) -> impl Iterator<Item = Id> + '_ {
        self.0.iter().copied()
    }
}
