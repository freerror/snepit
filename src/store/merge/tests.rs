use super::*;
use crate::model::{Project, Snippet};
use zeroize::Zeroizing;

fn key() -> Zeroizing<String> {
    Zeroizing::new("test-only shared vault passphrase".into())
}

struct Pair {
    _temp: tempfile::TempDir,
    local: Vault,
    other: Vault,
    source: PathBuf,
}
impl Pair {
    fn new() -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("local.git");
        let source = temp.path().join("source.git");
        let mut local = Vault::init(&path, key())?;
        local.update(|c| {
            c.add_snippet(Snippet {
                title: "Base".into(),
                ..Default::default()
            });
            Ok(())
        })?;
        // Clone only reachable Git objects, not any transient session files.
        let clone = git2::build::RepoBuilder::new()
            .bare(true)
            .branch("vault")
            .clone(path.to_str().unwrap(), &source)?;
        drop(clone);
        let other = Vault::open(&source, key())?;
        Ok(Self {
            _temp: temp,
            local,
            other,
            source,
        })
    }
}

#[test]
fn fast_forward_preserves_exact_tip_and_history() -> Result<()> {
    let mut p = Pair::new()?;
    p.other.update(|c| {
        c.snippets.get_mut(&1).unwrap().body = "incoming".into();
        Ok(())
    })?;
    let review = p.local.prepare_merge(&p.source)?;
    assert!(matches!(review.mode, Mode::FastForward));
    let _ = p.local.history(1)?;
    p.local.apply_merge(&review)?;
    assert_eq!(p.local.head, p.other.head);
    assert_eq!(p.local.history(1)?.len(), 2);
    assert!(matches!(
        p.local.prepare_merge(&p.source)?.mode,
        Mode::Current
    ));
    Ok(())
}

#[test]
fn fast_forward_to_a_merge_keeps_the_longer_second_parent_history() -> Result<()> {
    let mut p = Pair::new()?;
    let mut expected = HashSet::from([p.local.head.unwrap()]);
    for i in 1..=7 {
        p.other.update(|c| {
            c.snippets.get_mut(&1).unwrap().body = format!("incoming {i}");
            Ok(())
        })?;
        expected.insert(p.other.head.unwrap());
    }
    let long = p.other.history(1)?;
    assert_eq!(long.len(), 8);
    p.local.update(|c| {
        c.snippets.get_mut(&1).unwrap().title = "local title".into();
        Ok(())
    })?;
    expected.insert(p.local.head.unwrap());
    assert_eq!(p.local.history(1)?.len(), 2);
    let review = p.local.prepare_merge(&p.source)?;
    p.local.apply_merge(&review)?;
    expected.insert(p.local.head.unwrap());
    let review = p.other.prepare_merge(p.local.repo.path())?;
    p.other.apply_merge(&review)?;

    let check = |v: &Vault| -> Result<Vec<Oid>> {
        let ids: Vec<_> = v.history(1)?.iter().map(|r| r.commit).collect();
        assert_eq!(ids.len(), expected.len());
        assert_eq!(ids.iter().copied().collect::<HashSet<_>>(), expected);
        assert_eq!(ids.first().copied(), v.head);
        Ok(ids)
    };
    let ids = check(&p.other)?;
    assert_eq!(check(&p.local)?, ids);
    drop(p.other);
    let reopened = Vault::open(&p.source, key())?;
    assert_eq!(check(&reopened)?, ids);
    let revision = reopened
        .history(1)?
        .into_iter()
        .find(|r| r.commit == long[3].commit)
        .unwrap();
    assert_eq!(reopened.version(&revision)?.body, "incoming 4");

    // Older releases may already have cached an incomplete index at this exact tip.
    let legacy = serde_json::json!({"head": reopened.head.unwrap().to_string(), "snippets": {}});
    let bytes = sql::seal(&p.source, &key(), &legacy)?;
    drop(reopened);
    fs::write(p.source.join("snepit-history.db"), bytes)?;
    assert_eq!(check(&Vault::open(&p.source, key())?)?, ids);
    Ok(())
}

#[test]
fn side_branch_edits_do_not_mask_a_mainline_deletion() -> Result<()> {
    let mut p = Pair::new()?;
    p.local.delete_snippets(&[1])?;
    p.other.update(|c| {
        c.snippets.get_mut(&1).unwrap().title = "side title".into();
        Ok(())
    })?;
    let mut review = p.local.prepare_merge(&p.source)?;
    review.choose(false);
    p.local.apply_merge(&review)?;
    assert_eq!(p.local.history(1)?.len(), 3);
    let deleted = p
        .local
        .cached_deleted_snippets()
        .unwrap()
        .collect::<Vec<_>>();
    assert_eq!(deleted, [(1, "Base")]);
    assert_eq!(p.local.prepare_snippet_recovery(1)?.title(), "Base");
    Ok(())
}

#[test]
fn independent_captures_with_the_same_id_keep_only_the_selected_history() -> Result<()> {
    let mut p = Pair::new()?;
    for (vault, title) in [(&mut p.local, "Local"), (&mut p.other, "Incoming")] {
        vault.update(|c| {
            for _ in 0..2 {
                c.add_snippet(Snippet {
                    title: title.into(),
                    ..Default::default()
                });
            }
            Ok(())
        })?;
    }
    let mut review = p.local.prepare_merge(&p.source)?;
    assert_eq!(review.remaining(), 2);
    review.choose(false);
    review.choose(true);
    p.local.apply_merge(&review)?;
    for (id, title, count) in [(2, "Local", 1), (3, "Incoming", 2)] {
        let history = p.local.history(id)?;
        assert_eq!(history.len(), count);
        for rev in history {
            assert_eq!(p.local.version(&rev)?.title, title);
        }
    }
    Ok(())
}

#[test]
fn side_only_deletion_remains_recoverable_after_fast_forward() -> Result<()> {
    let mut p = Pair::new()?;
    p.local.update(|c| {
        c.scratch = "diverged".into();
        Ok(())
    })?;
    p.other.update(|c| {
        c.add_snippet(Snippet {
            title: "Deleted on branch".into(),
            body: "original".into(),
            ..Default::default()
        });
        Ok(())
    })?;
    p.other.delete_snippets(&[2])?;
    assert_eq!(
        p.other.prepare_snippet_recovery(2)?.title(),
        "Deleted on branch"
    );
    let review = p.local.prepare_merge(&p.source)?;
    p.local.apply_merge(&review)?;
    let review = p.other.prepare_merge(p.local.repo.path())?;
    p.other.apply_merge(&review)?;
    drop(p.other);
    let mut reopened = Vault::open(&p.source, key())?;
    let recovery = reopened.prepare_snippet_recovery(2)?;
    assert_eq!(recovery.title(), "Deleted on branch");
    reopened.apply_snippet_recovery(&recovery)?;
    assert_eq!(reopened.collection().snippets[&2].body, "original");
    Ok(())
}

#[test]
fn whole_incoming_choice_keeps_deleted_history_over_local_project() -> Result<()> {
    let mut p = Pair::new()?;
    p.local.update(|c| {
        c.add_project(Project {
            title: "unrelated".into(),
            ..Default::default()
        });
        c.add_snippet(Snippet {
            title: "local only".into(),
            body: "local content".into(),
            ..Default::default()
        });
        Ok(())
    })?;
    p.other.update(|c| {
        c.add_snippet(Snippet {
            title: "incoming".into(),
            ..Default::default()
        });
        Ok(())
    })?;
    p.other.update(|c| {
        c.snippets.get_mut(&2).unwrap().body = "last version".into();
        Ok(())
    })?;
    p.other.delete_snippets(&[2])?;
    let hashes =
        |v: &Vault| -> Result<Vec<_>> { Ok(v.history(2)?.iter().map(|r| r.hash()).collect()) };
    let expected = hashes(&p.other)?;
    let mut review = p.local.prepare_merge(&p.source)?;
    assert_eq!(review.remaining(), 1);
    review.choose(true);
    p.local.apply_merge(&review)?;
    let review = p.other.prepare_merge(p.local.repo.path())?;
    p.other.apply_merge(&review)?;
    drop(p.other);
    let mut reopened = Vault::open(&p.source, key())?;
    assert_eq!(hashes(&reopened)?, expected);
    reopened.recover_snippet(2)?;
    assert_eq!(reopened.collection().snippets[&2].body, "last version");
    assert_eq!(reopened.history(3)?[0].action, "Deleted");
    reopened.recover_snippet(3)?;
    assert_eq!(reopened.collection().snippets[&3].body, "local content");
    Ok(())
}

#[test]
fn conflict_review_is_deferred_encrypted_then_joins_both_histories() -> Result<()> {
    let mut p = Pair::new()?;
    p.local.update(|c| {
        let s = c.snippets.get_mut(&1).unwrap();
        s.title = "Local title".into();
        s.body = "private local version".into();
        s.notes = "local note".into();
        Ok(())
    })?;
    p.other.update(|c| {
        let s = c.snippets.get_mut(&1).unwrap();
        s.body = "private incoming version".into();
        s.notes = "incoming note".into();
        s.language = Some("Rust".into());
        Ok(())
    })?;
    let (local, incoming) = (p.local.head.unwrap(), p.other.head.unwrap());
    let mut review = p.local.prepare_merge(&p.source)?;
    assert_eq!(review.remaining(), 2);
    let diff = &review.current().unwrap().diff;
    assert!(diff.contains("-private local version") && diff.contains("+private incoming version"));
    assert!(p.local.apply_merge(&review).is_err());
    review.choose(true);
    p.local.defer_merge(&review)?;
    let path = p.local.repo.path().to_owned();
    drop(p.local);
    p.local = Vault::open(&path, key())?;
    assert_eq!(p.local.head, Some(local));
    let mut review = p.local.prepare_merge(&p.source)?;
    assert_eq!(review.remaining(), 1);
    review.choose(false);
    p.local.apply_merge(&review)?;
    let s = &p.local.collection().snippets[&1];
    assert_eq!(
        (
            &s.title[..],
            &s.body[..],
            &s.notes[..],
            s.language.as_deref()
        ),
        (
            "Local title",
            "private incoming version",
            "local note",
            Some("Rust")
        )
    );
    let commit = p.local.repo.find_commit(p.local.head.unwrap())?;
    assert_eq!(commit.parent_ids().collect::<Vec<_>>(), [local, incoming]);
    drop(commit);
    assert_eq!(branch_tip(&p.other.repo)?, Some(incoming));
    let reverse = p.other.prepare_merge(&path)?;
    assert!(matches!(reverse.mode, Mode::FastForward));
    p.other.apply_merge(&reverse)?;
    assert_eq!(p.other.collection(), p.local.collection());
    Ok(())
}

#[test]
fn cancel_or_racing_source_never_publishes() -> Result<()> {
    let mut p = Pair::new()?;
    let before = p.local.head;
    p.other.update(|c| {
        c.scratch = "a".into();
        Ok(())
    })?;
    drop(p.local.prepare_merge(&p.source)?);
    let review = p.local.prepare_merge(&p.source)?;
    p.other.update(|c| {
        c.scratch = "b".into();
        Ok(())
    })?;
    assert!(
        p.local
            .apply_merge(&review)
            .unwrap_err()
            .to_string()
            .contains("Source vault changed")
    );
    assert_eq!(branch_tip(&p.local.repo)?, before);
    let review = p.local.prepare_merge(&p.source)?;
    p.local.update(|c| {
        c.scratch = "c".into();
        Ok(())
    })?;
    assert!(p.local.apply_merge(&review).is_err());
    assert_eq!(p.local.collection().scratch, "c");
    Ok(())
}

#[test]
fn structural_conflict_never_silently_creates_a_project_cycle() -> Result<()> {
    let mut p = Pair::new()?;
    p.local.update(|c| {
        for name in ["A", "B"] {
            c.add_project(Project {
                title: name.into(),
                ..Default::default()
            });
        }
        Ok(())
    })?;
    let review = p.other.prepare_merge(p.local.repo.path())?;
    p.other.apply_merge(&review)?;
    p.local.update(|c| {
        c.projects.get_mut(&2).unwrap().parent = Some(3);
        Ok(())
    })?;
    p.other.update(|c| {
        c.projects.get_mut(&3).unwrap().parent = Some(2);
        Ok(())
    })?;
    let mut review = p.local.prepare_merge(&p.source)?;
    assert!(review.current().unwrap().label.contains("cycle"));
    review.choose(true);
    p.local.apply_merge(&review)?;
    assert_eq!(p.local.collection().project_path(3), "A / B");
    Ok(())
}
