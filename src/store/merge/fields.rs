use crate::model::Collection;
use anyhow::{Result, ensure};
use serde_json::{Map, Value};
use similar::TextDiff;
use std::collections::BTreeSet;

pub struct MergeConflict {
    pub label: String,
    pub diff: String,
    path: Vec<String>,
    incoming: Option<Value>,
}

pub(super) struct Fields {
    order: Vec<String>,
    local: Value,
    incoming: Value,
    candidate: Value,
    conflicts: Vec<MergeConflict>,
    cursor: usize,
}

// Contexts are stored in display order, but a change to one named context is independent
// of an edit to another. Keep local order and append new incoming names during decoding.
fn encode(c: &Collection) -> Result<Value> {
    let mut value = serde_json::to_value(c)?;
    value["contexts"] = Value::Object(
        c.contexts
            .iter()
            .map(|ctx| Ok((ctx.name.trim().to_lowercase(), serde_json::to_value(ctx)?)))
            .collect::<Result<_>>()?,
    );
    if value.get("deleted_projects").is_none() {
        value["deleted_projects"] = Value::Object(Map::new());
    }
    Ok(value)
}

impl Fields {
    pub(super) fn new(
        base: &Collection,
        local: &Collection,
        incoming: &Collection,
    ) -> Result<Self> {
        let order = local
            .contexts
            .iter()
            .chain(&incoming.contexts)
            .map(|c| c.name.trim().to_lowercase())
            .collect();
        let standalone =
            |c: &Collection| c.draft.is_none() && c.snippets.values().all(|s| !s.expand_on_copy);
        let no_references = standalone(local) && standalone(incoming);
        let base = encode(base)?;
        let local = encode(local)?;
        let incoming = encode(incoming)?;
        let mut conflicts = Vec::new();
        let candidate = merge(
            &mut Vec::new(),
            Some(&base),
            Some(&local),
            Some(&incoming),
            &mut conflicts,
        )
        .unwrap();
        let mut fields = Self {
            order,
            local,
            incoming,
            candidate,
            conflicts,
            cursor: 0,
        };
        // IDs appear in project links, recovery history and template source. Combining
        // independently allocated IDs could silently redirect references, even if the
        // colliding objects have since been deleted. Never invent an ID mapping.
        let first = base["next_id"].as_u64().unwrap();
        let end = fields.local["next_id"]
            .as_u64()
            .unwrap()
            .min(fields.incoming["next_id"].as_u64().unwrap());
        // Independent leaf snippets can be reviewed individually; neither side's other
        // records refer to them. Don't iterate over a possibly sparse numeric ID range.
        let leaves = |v: &Value| {
            v["snippets"]
                .as_object()
                .unwrap()
                .keys()
                .filter_map(|k| k.parse::<u64>().ok())
                .filter(|id| (first..end).contains(id))
                .count() as u64
        };
        if end > first
            && !(no_references
                && leaves(&fields.local) == end - first
                && leaves(&fields.incoming) == end - first)
        {
            fields.whole_vault("Both copies allocated overlapping item IDs; choose one complete state to preserve references");
        }
        Ok(fields)
    }

    /// The new common ancestor for a partial sync contains only agreed changes.
    /// Keep disputed fields at their previous base values on this ancestor, never
    /// either side's choice. This makes later edits/reverts to agreed fields visible.
    #[cfg(feature = "sync-client")]
    pub(super) fn agreed(mut self, base: &Collection) -> Result<Collection> {
        let original = encode(base)?;
        for conflict in &self.conflicts {
            let Some((key, parents)) = conflict.path.split_last() else {
                return Ok(base.clone());
            };
            let mut dst = &mut self.candidate;
            let mut src = &original;
            for parent in parents {
                dst = &mut dst[parent];
                src = &src[parent];
            }
            if let Some(old) = src.get(key) {
                dst[key] = old.clone();
            } else {
                dst.as_object_mut().unwrap().remove(key);
            }
        }
        self.collection()
    }

    pub(super) fn whole_vault(&mut self, reason: &str) {
        self.conflicts = vec![conflict(
            &[],
            reason.into(),
            Some(&self.local),
            Some(&self.incoming),
        )];
        self.candidate = self.local.clone();
        self.cursor = 0;
    }

    pub(super) fn remaining(&self) -> usize {
        self.conflicts.len() - self.cursor
    }
    pub(super) fn current(&self) -> Option<&MergeConflict> {
        self.conflicts.get(self.cursor)
    }

    pub(super) fn choose(&mut self, incoming: bool) {
        let Some(conflict) = self.current() else {
            return;
        };
        if incoming {
            let path = conflict.path.clone();
            let value = conflict.incoming.clone();
            if let Some((key, parents)) = path.split_last() {
                let mut node = &mut self.candidate;
                for parent in parents {
                    node = &mut node[parent];
                }
                if let Some(value) = value {
                    node[key] = value;
                } else {
                    node.as_object_mut().unwrap().remove(key);
                }
            } else {
                self.candidate = value.unwrap();
            }
        }
        self.cursor += 1;
    }

    pub(super) fn collection(&self) -> Result<Collection> {
        let mut v = self.candidate.clone();
        // Even a complete-side choice must not reuse IDs from the other history.
        v["next_id"] = self.local["next_id"]
            .as_u64()
            .max(self.incoming["next_id"].as_u64())
            .into();
        let mut map = v["contexts"].as_object_mut().unwrap().clone();
        let mut contexts: Vec<_> = self
            .order
            .iter()
            .filter_map(|key| map.remove(key))
            .collect();
        contexts.extend(map.into_values());
        v["contexts"] = Value::Array(contexts);
        let c: Collection = serde_json::from_value(v)?;
        c.validate()?;
        ensure!(
            c.deleted_projects
                .keys()
                .all(|id| !c.projects.contains_key(id)),
            "Project is both live and deleted"
        );
        Ok(c)
    }

    pub(super) fn check_structure(&mut self) {
        if self.remaining() == 0
            && let Err(e) = self.collection()
        {
            self.whole_vault(&format!(
                "Combined choices are incompatible ({e}); choose one complete state"
            ));
        }
    }
}

fn merge(
    path: &mut Vec<String>,
    base: Option<&Value>,
    local: Option<&Value>,
    incoming: Option<&Value>,
    conflicts: &mut Vec<MergeConflict>,
) -> Option<Value> {
    if local == incoming || incoming == base {
        return local.cloned();
    }
    if local == base {
        return incoming.cloned();
    }
    if matches!(
        path.last().map(String::as_str),
        Some("body" | "notes" | "scratch")
    ) && let (Some(Value::String(b)), Some(Value::String(l)), Some(Value::String(r))) =
        (base, local, incoming)
        && let Ok(text) = git2::merge_file(
            git2::MergeFileInput::new()
                .path("field")
                .content(b.as_bytes()),
            git2::MergeFileInput::new()
                .path("field")
                .content(l.as_bytes()),
            git2::MergeFileInput::new()
                .path("field")
                .content(r.as_bytes()),
            None,
        )
        && text.is_automergeable()
        && let Ok(text) = std::str::from_utf8(text.content())
    {
        return Some(Value::String(text.into()));
    }
    if matches!(
        path.last().map(String::as_str),
        Some("next_id" | "modified")
    ) && let (Some(a), Some(b)) = (
        local.and_then(Value::as_i64),
        incoming.and_then(Value::as_i64),
    ) {
        return Some(a.max(b).into());
    }
    if let (Some(Value::Object(b)), Some(Value::Object(l)), Some(Value::Object(r))) =
        (base, local, incoming)
    {
        let keys: BTreeSet<_> = b.keys().chain(l.keys()).chain(r.keys()).collect();
        let mut result = Map::new();
        for key in keys {
            path.push(key.clone());
            if let Some(v) = merge(path, b.get(key), l.get(key), r.get(key), conflicts) {
                result.insert(key.clone(), v);
            }
            path.pop();
        }
        return Some(Value::Object(result));
    }
    conflicts.push(conflict(path, path.join(" / "), local, incoming));
    local.cloned()
}

fn conflict(
    path: &[String],
    label: String,
    local: Option<&Value>,
    incoming: Option<&Value>,
) -> MergeConflict {
    fn text(value: Option<&Value>) -> String {
        match value {
            None => "(absent)".into(),
            Some(Value::String(s)) => s.clone(),
            Some(v) => serde_json::to_string_pretty(v).unwrap(),
        }
    }
    let (a, b) = (text(local), text(incoming));
    let diff = TextDiff::from_lines(&a, &b)
        .unified_diff()
        .header("Local", "Incoming")
        .to_string();
    MergeConflict {
        label,
        diff,
        path: path.to_vec(),
        incoming: incoming.cloned(),
    }
}
