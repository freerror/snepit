use super::fields::Fields;
use crate::model::{Collection, Snippet};
use anyhow::Result;

#[test]
fn nonoverlapping_edits_in_one_body_merge_cleanly() -> Result<()> {
    // Production reviews have already opened a repository (initializes libgit2).
    let _git = git2::Config::new()?;
    let mut base = Collection::default();
    let id = base.add_snippet(Snippet {
        title: "one".into(),
        body: "a\nb\nc\n".into(),
        ..Default::default()
    });
    let mut local = base.clone();
    let mut incoming = base.clone();
    local.snippets.get_mut(&id).unwrap().body = "A\nb\nc\n".into();
    incoming.snippets.get_mut(&id).unwrap().body = "a\nb\nC\n".into();
    let f = Fields::new(Some(&base), &local, &incoming)?;
    assert_eq!(
        f.remaining(),
        0,
        "{:?}",
        f.current().map(|c| (&c.label, &c.diff))
    );
    assert_eq!(f.collection()?.snippets[&id].body, "A\nb\nC\n");
    Ok(())
}

#[test]
fn incoming_choice_can_remove_or_reinstate_a_field() -> Result<()> {
    let mut base = Collection::default();
    let id = base.add_snippet(Snippet {
        title: "Original".into(),
        ..Default::default()
    });
    let mut deleted = base.clone();
    deleted.snippets.remove(&id);
    let mut edited = base.clone();
    edited.snippets.get_mut(&id).unwrap().title = "Edited".into();
    for (local, incoming) in [(&deleted, &edited), (&edited, &deleted)] {
        let mut fields = Fields::new(Some(&base), local, incoming)?;
        assert_eq!(fields.remaining(), 1);
        fields.choose(true);
        assert_eq!(&fields.collection()?, incoming);
    }
    Ok(())
}

#[test]
fn independent_allocations_need_item_choices_without_losing_other_edits() -> Result<()> {
    let base = Collection::default();
    let mut local = base.clone();
    let mut incoming = base.clone();
    local.scratch = "keep my scratch".into();
    for title in ["Local A", "Local B"] {
        local.add_snippet(Snippet {
            title: title.into(),
            ..Default::default()
        });
    }
    for title in ["Other A", "Other B"] {
        incoming.add_snippet(Snippet {
            title: title.into(),
            ..Default::default()
        });
    }
    let mut f = Fields::new(Some(&base), &local, &incoming)?;
    assert_eq!(f.remaining(), 2);
    f.choose(true);
    f.choose(false);
    let c = f.collection()?;
    assert_eq!(c.snippets[&1].title, "Other A");
    assert_eq!(c.snippets[&2].title, "Local B");
    assert_eq!(c.scratch, local.scratch);

    // A missing overlapping ID is not an independent leaf choice.
    incoming.snippets.remove(&1);
    incoming.contexts.reverse();
    let mut f = Fields::new(Some(&base), &local, &incoming)?;
    assert_eq!(f.remaining(), 1);
    let conflict = f.current().unwrap();
    assert!(conflict.label.contains("overlapping"));
    assert!(
        conflict
            .diff
            .lines()
            .any(|s| s.starts_with('+') && s.contains("\"name\""))
    );
    f.choose(true);
    assert_eq!(f.collection()?, incoming);
    Ok(())
}
