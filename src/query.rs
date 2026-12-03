//! Collection queries shared by terminal and future frontends.
use crate::model::{Collection, Id, Snippet, Status};
use std::{cmp::Reverse, collections::BTreeSet};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    Recent,
}

#[derive(Default)]
pub struct Filter {
    pub project: Option<Id>,
    pub context: Option<usize>,
    pub tags: BTreeSet<String>,
    pub status: Option<Status>,
    pub title: String,
    pub content: String,
    pub archived: bool,
    pub sort: Sort,
}

impl Filter {
    /// Match all snippet filters except the active/archived view toggle.
    pub fn matches_scope(&self, data: &Collection, item: &Snippet) -> bool {
        let context = self.context.and_then(|i| data.contexts.get(i));
        self.status.is_none_or(|status| item.status == status)
            && self.project.is_none_or(|id| data.within(item.project, id))
            && self.tags.is_subset(&item.tags)
            && context.is_none_or(|ctx| ctx.tags.is_subset(&item.tags))
            && fuzzy(&self.title, &item.title)
            && fuzzy(&self.content, &item.body)
    }

    pub fn snippets(&self, data: &Collection) -> Vec<Id> {
        let mut ids: Vec<_> = data
            .snippets
            .iter()
            .filter(|(_, s)| s.archived == self.archived && self.matches_scope(data, s))
            .map(|(id, s)| (*id, s.title.to_lowercase(), s.modified))
            .collect();
        order(&mut ids, self.sort)
    }

    pub fn projects(&self, data: &Collection, search: &str) -> Vec<Id> {
        let mut ids: Vec<_> = data
            .projects
            .iter()
            .filter_map(|(id, p)| {
                let path = data.project_path(*id);
                (p.archived == self.archived && fuzzy(search, &path))
                    .then(|| (*id, path.to_lowercase(), p.modified))
            })
            .collect();
        order(&mut ids, self.sort)
    }
}

fn order(items: &mut [(Id, String, i64)], sort: Sort) -> Vec<Id> {
    items.sort_by(|a, b| match sort {
        Sort::Name => (&a.1, a.0).cmp(&(&b.1, b.0)),
        Sort::Recent => (Reverse(a.2), &a.1, Reverse(a.0)).cmp(&(Reverse(b.2), &b.1, Reverse(b.0))),
    });
    items.iter().map(|entry| entry.0).collect()
}

/// Case-insensitive ordered-subsequence matching; sorting is independent of match.
pub fn fuzzy(needle: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars().flat_map(char::to_lowercase);
    needle
        .trim()
        .chars()
        .flat_map(char::to_lowercase)
        .all(|ch| chars.any(|candidate| candidate == ch))
}
