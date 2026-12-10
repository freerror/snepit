use crate::model::Collection;
use anyhow::{Result, ensure};
use serde_json::{Map, Value};
use similar::TextDiff;
use std::{
    collections::{BTreeSet, VecDeque},
    sync::OnceLock,
};

pub struct MergeConflict {
    pub label: String,
    pub diff: String,
}

pub(super) struct Fields {
    order: [Vec<String>; 2],
    pub(super) whole_incoming: Option<bool>,
    local: Value,
    incoming: Value,
    candidate: Value,
    conflicts: VecDeque<(Vec<String>, String)>,
    displayed: OnceLock<MergeConflict>,
    next_id: u64,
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
        base: Option<&Collection>,
        local: &Collection,
        incoming: &Collection,
    ) -> Result<Self> {
        let order = [local, incoming].map(|side| {
            side.contexts
                .iter()
                .map(|c| c.name.trim().to_lowercase())
                .collect()
        });
        let (ours, theirs) = (encode(local)?, encode(incoming)?);
        let mut fields = Self {
            order,
            whole_incoming: None,
            next_id: ours["next_id"]
                .as_u64()
                .unwrap()
                .max(theirs["next_id"].as_u64().unwrap()),
            local: ours,
            incoming: theirs,
            candidate: Value::Null,
            conflicts: VecDeque::new(),
            displayed: OnceLock::new(),
        };
        match base {
            None => fields.whole_vault("Multiple common merge bases; choose one complete state"),
            Some(base) if base.needs_allocation_choice(local, incoming) => fields.whole_vault(
                "Both copies allocated overlapping item IDs; choose one complete state to preserve references",
            ),
            Some(base) => {
                fields.candidate = merge(
                    &mut Vec::new(),
                    Some(&encode(base)?),
                    Some(&fields.local),
                    Some(&fields.incoming),
                    &mut fields.conflicts,
                ).unwrap();
            }
        }
        Ok(fields)
    }

    /// The new common ancestor for a partial sync contains only agreed changes.
    /// Keep disputed fields at their previous base values on this ancestor, never
    /// either side's choice. This makes later edits/reverts to agreed fields visible.
    #[cfg(feature = "sync-client")]
    pub(super) fn agreed(mut self, base: &Collection) -> Result<Collection> {
        if self
            .conflicts
            .front()
            .is_some_and(|(path, _)| path.is_empty())
        {
            return Ok(base.clone());
        }
        let original = encode(base)?;
        for (path, _) in &self.conflicts {
            copy_field(&mut self.candidate, &original, path);
        }
        decode(self.candidate, &self.order, self.next_id)
    }

    /// The candidate already keeps the local value at each conflict. If that
    /// combination is invalid, sync must keep the entire local state instead.
    #[cfg(feature = "sync-client")]
    pub(super) fn keeping_local(self) -> Result<(Collection, bool)> {
        match decode(self.candidate, &self.order, self.next_id) {
            Ok(c) => Ok((c, !self.conflicts.is_empty())),
            Err(_) => Ok((decode(self.local, &self.order, self.next_id)?, true)),
        }
    }

    fn whole_vault(&mut self, reason: &str) {
        self.conflicts = VecDeque::from([(Vec::new(), reason.into())]);
        self.displayed.take();
        self.candidate.clone_from(&self.local);
    }

    pub(super) fn remaining(&self) -> usize {
        self.conflicts.len()
    }
    pub(super) fn current(&self) -> Option<&MergeConflict> {
        let (path, label) = self.conflicts.front()?;
        Some(self.displayed.get_or_init(|| MergeConflict {
            label: label.clone(),
            diff: diff(self, path),
        }))
    }

    pub(super) fn label(&self) -> Option<&str> {
        self.conflicts.front().map(|(_, label)| label.as_str())
    }

    pub(super) fn choose(&mut self, incoming: bool) -> Option<String> {
        let (path, label) = self.conflicts.pop_front()?;
        self.displayed.take();
        if path.is_empty() {
            self.whole_incoming = Some(incoming);
        }
        if incoming {
            if path.is_empty() {
                self.order.swap(0, 1);
            }
            copy_field(&mut self.candidate, &self.incoming, &path);
        }
        Some(label)
    }

    pub(super) fn collection(&self) -> Result<Collection> {
        decode(self.candidate.clone(), &self.order, self.next_id)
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

fn restore_order<'a>(v: &mut Value, order: impl Iterator<Item = &'a String>) {
    let map = v["contexts"].as_object_mut().unwrap();
    let mut contexts: Vec<_> = order.filter_map(|key| map.remove(key)).collect();
    contexts.extend(std::mem::take(map).into_values());
    v["contexts"] = Value::Array(contexts);
}

fn decode(mut v: Value, order: &[Vec<String>; 2], next_id: u64) -> Result<Collection> {
    // Even a complete-side choice must not reuse IDs from the other history.
    v["next_id"] = next_id.into();
    restore_order(&mut v, order.iter().flatten());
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

/// An absent source field means deletion; an empty path selects the whole vault.
fn copy_field(mut dst: &mut Value, mut src: &Value, path: &[String]) {
    let Some((key, parents)) = path.split_last() else {
        dst.clone_from(src);
        return;
    };
    for parent in parents {
        dst = &mut dst[parent];
        src = &src[parent];
    }
    if let Some(value) = src.get(key) {
        dst[key].clone_from(value);
    } else {
        dst.as_object_mut().unwrap().remove(key);
    }
}

fn merge(
    path: &mut Vec<String>,
    base: Option<&Value>,
    local: Option<&Value>,
    incoming: Option<&Value>,
    conflicts: &mut VecDeque<(Vec<String>, String)>,
) -> Option<Value> {
    if local == incoming || incoming == base {
        return local.cloned();
    }
    if local == base {
        return incoming.cloned();
    }
    fn input(s: &str) -> git2::MergeFileInput<'_> {
        let mut file = git2::MergeFileInput::new();
        file.path("field").content(s.as_bytes());
        file
    }
    if matches!(
        path.last().map(String::as_str),
        Some("body" | "notes" | "scratch")
    ) && let (Some(Value::String(b)), Some(Value::String(l)), Some(Value::String(r))) =
        (base, local, incoming)
        && let Ok(text) = git2::merge_file(&input(b), &input(l), &input(r), None)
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
    conflicts.push_back((path.clone(), path.join(" / ")));
    local.cloned()
}

fn diff(fields: &Fields, path: &[String]) -> String {
    let text = |root: &Value, order: &[String]| -> String {
        if path.is_empty() {
            let mut state = root.clone();
            restore_order(&mut state, order.iter());
            return serde_json::to_string_pretty(&state).unwrap();
        }
        match path.iter().try_fold(root, |node, key| node.get(key)) {
            None => "(absent)".into(),
            Some(Value::String(s)) => s.clone(),
            Some(v) => serde_json::to_string_pretty(v).unwrap(),
        }
    };
    TextDiff::from_lines(
        &text(&fields.local, &fields.order[0]),
        &text(&fields.incoming, &fields.order[1]),
    )
    .unified_diff()
    .header("Local", "Incoming")
    .to_string()
}
