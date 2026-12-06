//! In-memory results for an immediate-mode browser. Keep only the current lists,
//! not one result per search string or per ancestor of every snippet.
use super::{Filter, Sort};
use crate::{
    Vault,
    model::{Collection, Id},
};
use git2::Oid;
use std::{collections::BTreeMap, rc::Rc};

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests;

#[derive(Default)]
struct Members {
    children: Vec<Id>,
    snippets: Vec<Id>,
}

#[derive(Default)]
struct Filing(BTreeMap<Id, Members>);

impl Filing {
    fn new(data: &Collection) -> Self {
        let mut filing = Self::default();
        for (&id, project) in &data.projects {
            if let Some(parent) = project.parent {
                filing.0.entry(parent).or_default().children.push(id);
            }
        }
        for (&id, snippet) in &data.snippets {
            if let Some(project) = snippet.project {
                filing.0.entry(project).or_default().snippets.push(id);
            }
        }
        filing
    }

    fn subtree(&self, root: Id) -> impl Iterator<Item = &Id> {
        // Vault collections are validated trees. Use a stack even for deeply nested projects.
        let mut stack = vec![root];
        std::iter::from_fn(move || {
            while let Some(id) = stack.pop() {
                if let Some(members) = self.0.get(&id) {
                    stack.extend(&members.children);
                    return Some(&members.snippets);
                }
            }
            None
        })
        .flatten()
    }
}

struct Sidebar {
    search: String,
    archived: bool,
    sort: Sort,
    rows: Rc<[(Id, String)]>,
}

#[derive(Default)]
pub struct Browser {
    snapshot: Option<Oid>,
    filing: Option<Filing>,
    sidebar: Option<Sidebar>,
    snippets: Option<(Filter, Rc<[Id]>)>,
}

impl Browser {
    fn sync(&mut self, vault: &Vault) {
        if self.snapshot != vault.snapshot_id() {
            *self = Self {
                snapshot: vault.snapshot_id(),
                ..Self::default()
            };
        }
    }

    pub fn projects(&mut self, vault: &Vault, filter: &Filter, search: &str) -> Rc<[(Id, String)]> {
        self.sync(vault);
        if let Some(sidebar) = &self.sidebar
            && sidebar.search == search
            && sidebar.archived == filter.archived
            && sidebar.sort == filter.sort
        {
            return Rc::clone(&sidebar.rows);
        }
        let data = vault.collection();
        let rows = filter.project_rows(data, search).collect();
        self.sidebar = Some(Sidebar {
            search: search.into(),
            archived: filter.archived,
            sort: filter.sort,
            rows: Rc::clone(&rows),
        });
        rows
    }

    pub fn snippets(&mut self, vault: &Vault, filter: &Filter) -> Rc<[Id]> {
        self.sync(vault);
        if let Some((key, ids)) = &self.snippets
            && key == filter
        {
            return Rc::clone(ids);
        }
        let data = vault.collection();
        let ids = if let Some(root) = filter.project {
            let filing = self.filing.get_or_insert_with(|| Filing::new(data));
            filter.matching_snippets(
                data,
                filing.subtree(root).map(|id| (id, &data.snippets[id])),
                |_| true,
            )
        } else {
            filter.snippets(data)
        }
        .into();
        self.snippets = Some((filter.clone(), Rc::clone(&ids)));
        ids
    }
}
