use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub type Id = u64;

#[derive(Clone, Copy)]
pub enum ItemTarget {
    Project(Id),
    Snippet(Id),
}

impl ItemTarget {
    pub(crate) fn would_create_cycle(self, data: &Collection, parent: Option<Id>) -> bool {
        matches!(self, Self::Project(id) if data.within(parent, id))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Draft,
    Ready,
    Reference,
}

impl Status {
    pub const ALL: [Self; 3] = [Self::Draft, Self::Ready, Self::Reference];
    pub fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Ready => "Ready",
            Self::Reference => "Reference",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub title: String,
    pub notes: String,
    pub parent: Option<Id>,
    pub archived: bool,
    pub modified: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub title: String,
    pub body: String,
    /// Expand snippet includes on copy. Older snapshots without a setting stay literal.
    #[serde(default)]
    pub expand_on_copy: bool,
    /// Explicit highlighting syntax; None detects from tags and title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub notes: String,
    pub tags: BTreeSet<String>,
    pub project: Option<Id>,
    pub status: Status,
    pub archived: bool,
    pub modified: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub name: String,
    pub tags: BTreeSet<String>,
}

/// The most recently parked editor document, not yet applied to the collection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Draft {
    Snippet(Option<Id>, Snippet),
    Project(
        Option<Id>,
        Project,
        #[serde(default, skip_serializing_if = "Option::is_none")] Option<String>,
    ),
}

impl Draft {
    /// An untouched parent follows the live project, even after a parked draft resumes.
    pub fn parent_path(&self, data: &Collection) -> Option<String> {
        let Self::Project(id, project, edited) = self else {
            return None;
        };
        Some(edited.clone().unwrap_or_else(|| {
            let parent = id
                .and_then(|id| data.projects.get(&id))
                .map_or(project.parent, |p| p.parent);
            parent.map(|id| data.project_path(id)).unwrap_or_default()
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    next_id: Id,
    // Encrypted recovery catalog: display path and the Git tip just before deletion.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) deleted_projects: BTreeMap<Id, DeletedProject>,
    pub projects: BTreeMap<Id, Project>,
    pub snippets: BTreeMap<Id, Snippet>,
    pub contexts: Vec<Context>,
    pub scratch: String,
    pub draft: Option<Draft>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DeletedProject {
    pub path: String,
    pub revision: String,
}

impl Default for Collection {
    fn default() -> Self {
        Self {
            next_id: 1,
            deleted_projects: BTreeMap::new(),
            projects: BTreeMap::new(),
            snippets: BTreeMap::new(),
            contexts: ["Home", "Work"]
                .into_iter()
                .map(|name| Context {
                    name: name.into(),
                    tags: BTreeSet::from([name.to_lowercase()]),
                })
                .collect(),
            scratch: String::new(),
            draft: None,
        }
    }
}

impl Collection {
    fn allocate(&mut self) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_project(&mut self, project: Project) -> Id {
        let id = self.allocate();
        self.projects.insert(id, project);
        id
    }

    pub fn add_snippet(&mut self, snippet: Snippet) -> Id {
        let id = self.allocate();
        self.snippets.insert(id, snippet);
        id
    }

    /// Apply an editor document without rolling back properties (status, parent,
    /// archive state) that may have changed while the draft was parked.
    pub fn apply_draft(&mut self, draft: Draft) -> Result<Option<Id>> {
        use anyhow::Context as _;
        let snippet = match draft {
            Draft::Snippet(Some(id), item) => {
                let live = self
                    .snippets
                    .get_mut(&id)
                    .context("Snippet was deleted; discard this draft")?;
                live.title = item.title;
                live.body = item.body;
                live.expand_on_copy = item.expand_on_copy;
                live.language = item.language;
                live.tags = item.tags;
                live.notes = item.notes;
                Some(id)
            }
            Draft::Snippet(None, item) => Some(self.add_snippet(item)),
            Draft::Project(Some(id), item, path) => {
                if let Some(path) = path {
                    let parent = self.resolve_parent_path(&path)?;
                    self.move_item(ItemTarget::Project(id), parent)?;
                }
                let live = self
                    .projects
                    .get_mut(&id)
                    .context("Project was deleted; discard this draft")?;
                live.title = item.title;
                live.notes = item.notes;
                None
            }
            Draft::Project(None, mut item, path) => {
                if let Some(path) = path {
                    item.parent = self.resolve_parent_path(&path)?;
                    self.check_active_destination(item.parent)?;
                }
                self.add_project(item);
                None
            }
        };
        self.draft = None;
        Ok(snippet)
    }

    /// Match the displayed path, tolerating whitespace around separators. Never guess between duplicates.
    fn resolve_parent_path(&self, input: &str) -> Result<Option<Id>> {
        let path = input.trim();
        if path.is_empty() {
            return Ok(None);
        }
        let parts = path.split('/').map(str::trim);
        let mut matches = self.projects.keys().copied().filter(|&id| {
            self.project_path(id)
                .split('/')
                .map(str::trim)
                .eq(parts.clone())
        });
        let id = matches.next().ok_or_else(|| {
            anyhow::anyhow!(
                "Parent path not found. Enter an existing project path or leave it blank for root."
            )
        })?;
        ensure!(
            matches.next().is_none(),
            "Ambiguous parent path. Use the project move picker to select a specific project."
        );
        Ok(Some(id))
    }

    pub fn project_path(&self, id: Id) -> String {
        let mut parts = Vec::new();
        let mut cursor = Some(id);
        for _ in 0..self.projects.len() {
            let Some(project) = cursor.and_then(|item| self.projects.get(&item)) else {
                break;
            };
            parts.push(project.title.as_str());
            cursor = project.parent;
        }
        parts.reverse();
        parts.join(" / ")
    }

    pub fn within(&self, mut cursor: Option<Id>, ancestor: Id) -> bool {
        for _ in 0..=self.projects.len() {
            let Some(id) = cursor else { break };
            if id == ancestor {
                return true;
            }
            cursor = self.projects.get(&id).and_then(|project| project.parent);
        }
        false
    }

    /// A project's owned subtree includes archived descendants and their snippets.
    pub(crate) fn subtree(&self, root: Id) -> Result<(BTreeSet<Id>, Vec<Id>)> {
        ensure!(self.projects.contains_key(&root), "Project does not exist");
        let projects: BTreeSet<_> = self
            .projects
            .keys()
            .copied()
            .filter(|&id| self.within(Some(id), root))
            .collect();
        let snippets = self
            .snippets
            .iter()
            .filter(|(_, item)| item.project.is_some_and(|id| projects.contains(&id)))
            .map(|(&id, _)| id)
            .collect();
        Ok((projects, snippets))
    }

    /// Independently allocated IDs can only merge individually when both sides still
    /// hold every overlapping ID as a leaf snippet and nothing can reference it.
    pub(crate) fn needs_allocation_choice(&self, local: &Self, incoming: &Self) -> bool {
        let first = self.next_id;
        let end = local.next_id.min(incoming.next_id);
        first < end
            && [local, incoming].into_iter().any(|side| {
                side.draft.is_some()
                    || side.snippets.range(first..end).count() as u64 != end - first
                    || side.snippets.values().any(|s| s.expand_on_copy)
            })
    }

    pub(crate) fn previously_allocated(&self, id: Id) -> bool {
        id < self.next_id
    }

    pub(crate) fn same_items(&self, other: &Self) -> bool {
        self.snippets == other.snippets
            && self.projects == other.projects
            && self.contexts == other.contexts
    }

    pub(crate) fn with_current_workspace(&self, mut checkpoint: Self) -> Self {
        checkpoint.next_id = checkpoint.next_id.max(self.next_id);
        checkpoint.scratch.clone_from(&self.scratch);
        checkpoint.draft.clone_from(&self.draft);
        for (id, item) in &mut checkpoint.snippets {
            if let Some(live) = self.snippets.get(id) {
                item.modified = live.modified;
            }
        }
        for (id, item) in &mut checkpoint.projects {
            if let Some(live) = self.projects.get(id) {
                item.modified = live.modified;
            }
        }
        checkpoint
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.next_id > 0
                && self
                    .projects
                    .keys()
                    .chain(self.snippets.keys())
                    .all(|id| *id > 0 && *id < self.next_id),
            "Invalid item identifiers"
        );
        ensure!(
            !self
                .projects
                .keys()
                .any(|id| self.snippets.contains_key(id)),
            "Project and snippet IDs overlap"
        );
        for (id, project) in &self.projects {
            ensure!(
                !project.title.trim().is_empty(),
                "Project title is required"
            );
            self.check_project(project.parent)?;
            ensure!(
                !self.within(project.parent, *id),
                "Project nesting would create a cycle"
            );
        }
        for snippet in self.snippets.values() {
            ensure!(
                !snippet.title.trim().is_empty(),
                "Snippet title is required"
            );
            self.check_project(snippet.project)?;
        }
        self.validate_draft()?;
        self.validate_contexts()
    }

    fn validate_draft(&self) -> Result<()> {
        let target_exists = match &self.draft {
            Some(Draft::Snippet(Some(id), _)) => self.snippets.contains_key(id),
            Some(Draft::Project(Some(id), _, _)) => self.projects.contains_key(id),
            Some(Draft::Snippet(None, item)) => item
                .project
                .is_none_or(|id| self.projects.contains_key(&id)),
            Some(Draft::Project(None, item, _)) => {
                item.parent.is_none_or(|id| self.projects.contains_key(&id))
            }
            None => true,
        };
        ensure!(
            target_exists,
            "Resume or discard the parked draft before removing its item or project"
        );
        Ok(())
    }

    pub(crate) fn validate_new_destinations(&self, previous: &Self) -> Result<()> {
        for (id, item) in &self.snippets {
            if !previous.snippets.contains_key(id) {
                self.check_active_destination(item.project)?;
            }
        }
        for (id, item) in &self.projects {
            if !previous.projects.contains_key(id) {
                self.check_active_destination(item.parent)?;
            }
        }
        Ok(())
    }

    pub fn move_item(&mut self, target: ItemTarget, parent: Option<Id>) -> Result<()> {
        use anyhow::Context as _;
        self.check_active_destination(parent)?;
        ensure!(
            !target.would_create_cycle(self, parent),
            "Project nesting would create a cycle"
        );
        match target {
            ItemTarget::Project(id) => {
                self.projects
                    .get_mut(&id)
                    .context("Project is missing")?
                    .parent = parent
            }
            ItemTarget::Snippet(id) => {
                self.snippets
                    .get_mut(&id)
                    .context("Snippet is missing")?
                    .project = parent
            }
        }
        Ok(())
    }

    /// Check a creation or move destination without relying on frontend filters.
    pub fn check_active_destination(&self, id: Option<Id>) -> Result<()> {
        self.check_project(id)?;
        ensure!(
            id.is_none_or(|id| !self.projects[&id].archived),
            "Project destination is archived; restore that project first"
        );
        Ok(())
    }

    fn check_project(&self, id: Option<Id>) -> Result<()> {
        ensure!(
            id.is_none_or(|id| self.projects.contains_key(&id)),
            "Project does not exist"
        );
        Ok(())
    }

    pub fn save_context(&mut self, index: Option<usize>, context: Context) -> Result<()> {
        if let Some(i) = index {
            *self
                .contexts
                .get_mut(i)
                .ok_or_else(|| anyhow::anyhow!("Context no longer exists"))? = context;
        } else {
            self.contexts.push(context);
        }
        Ok(())
    }

    fn validate_contexts(&self) -> Result<()> {
        let mut names = BTreeSet::new();
        for context in &self.contexts {
            let name = context.name.trim().to_lowercase();
            ensure!(
                !name.is_empty() && names.insert(name),
                "Context names must be nonempty and unique"
            );
            ensure!(
                !context.tags.is_empty(),
                "A context must match at least one tag"
            );
        }
        Ok(())
    }

    pub(crate) fn stamp(&mut self, old: &Self, now: i64) {
        for (id, item) in &mut self.snippets {
            if old.snippets.get(id) != Some(item) {
                item.modified = now;
            }
        }
        for (id, item) in &mut self.projects {
            if old.projects.get(id) != Some(item) {
                item.modified = now;
            }
        }
    }
}

pub fn parse_tags(input: &str) -> BTreeSet<String> {
    input
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}
