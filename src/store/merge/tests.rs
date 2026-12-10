use super::*;
use crate::model::{Draft, Id, Project, Snippet};
use crate::store::tests::offline_captures;
use crate::template::CopyMode;
use zeroize::Zeroizing;

fn key() -> Zeroizing<String> {
    Zeroizing::new("test-only shared vault passphrase".into())
}

struct Pair {
    _temp: tempfile::TempDir,
    local: Vault,
    other: Vault,
    source: PathBuf,
    base: Id,
}
impl Pair {
    fn new() -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("local.git");
        let source = temp.path().join("source.git");
        let mut local = Vault::init(&path, key())?;
        let base = local.update(|c| {
            Ok(c.add_snippet(Snippet {
                title: "Base".into(),
                ..Default::default()
            }))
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
            base,
        })
    }
}

#[test]
fn fast_forward_preserves_exact_tip_and_history() -> Result<()> {
    let mut p = Pair::new()?;
    p.other.update(|c| {
        c.snippets.get_mut(&p.base).unwrap().body = "incoming".into();
        Ok(())
    })?;
    let review = p.local.prepare_merge(&p.source)?;
    assert!(matches!(review.mode, Mode::FastForward));
    let _ = p.local.history(p.base)?;
    p.local.apply_merge(&review)?;
    assert_eq!(p.local.head, p.other.head);
    assert_eq!(p.local.history(p.base)?.len(), 2);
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
            c.snippets.get_mut(&p.base).unwrap().body = format!("incoming {i}");
            Ok(())
        })?;
        expected.insert(p.other.head.unwrap());
    }
    let long = p.other.history(p.base)?;
    assert_eq!(long.len(), 8);
    p.local.update(|c| {
        c.snippets.get_mut(&p.base).unwrap().title = "local title".into();
        Ok(())
    })?;
    expected.insert(p.local.head.unwrap());
    // Save a checkpoint on the local branch *after* the fork point.
    let path = p.local.repo.path().to_path_buf();
    drop(p.local);
    p.local = Vault::open(&path, key())?;
    assert_eq!(p.local.history(p.base)?.len(), 2);
    let review = p.local.prepare_merge(&p.source)?;
    p.local.apply_merge(&review)?;
    expected.insert(p.local.head.unwrap());
    let review = p.other.prepare_merge(p.local.repo.path())?;
    p.other.apply_merge(&review)?;

    let check = |v: &Vault| -> Result<Vec<Oid>> {
        let ids: Vec<_> = v.history(p.base)?.iter().map(|r| r.commit).collect();
        assert_eq!(ids.len(), expected.len());
        assert_eq!(ids.iter().copied().collect::<HashSet<_>>(), expected);
        assert_eq!(ids.first().copied(), v.head);
        Ok(ids)
    };
    let ids = check(&p.other)?;
    let reads = &crate::store::tests::SNAPSHOT_READS;
    reads.set(0);
    assert_eq!(check(&p.local)?, ids);
    assert_eq!(
        reads.get(),
        8,
        "only seven side commits and the merge need decoding"
    );
    drop(p.other);
    let reopened = Vault::open(&p.source, key())?;
    let visits = &crate::store::tests::HISTORY_VISITS;
    visits.set(0);
    assert_eq!(check(&reopened)?, ids);
    assert_eq!(visits.get(), 0, "exact checkpoint must not walk Git");
    let revision = reopened
        .history(p.base)?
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
    p.local.delete_snippets(&[p.base])?;
    p.other.update(|c| {
        c.snippets.get_mut(&p.base).unwrap().title = "side title".into();
        Ok(())
    })?;
    let mut review = p.local.prepare_merge(&p.source)?;
    review.choose(false);
    p.local.apply_merge(&review)?;
    assert_eq!(p.local.history(p.base)?.len(), 3);
    let deleted = p
        .local
        .cached_deleted_snippets()
        .unwrap()
        .collect::<Vec<_>>();
    assert_eq!(deleted, [(p.base, "Base")]);
    assert_eq!(p.local.prepare_snippet_recovery(p.base)?.title(), "Base");
    Ok(())
}

#[test]
fn accepting_edit_of_a_deleted_uuid_records_restoration_not_capture() -> Result<()> {
    let mut p = Pair::new()?;
    p.local.delete_snippets(&[p.base])?;
    p.other.update(|c| {
        c.snippets.get_mut(&p.base).unwrap().title = "edited".into();
        Ok(())
    })?;
    let mut review = p.local.prepare_merge(&p.source)?;
    assert_eq!(review.remaining(), 1);
    review.choose(true);
    p.local.apply_merge(&review)?;
    let history = p.local.history(p.base)?;
    assert_eq!(history[0].action, "Restored version");
    assert_eq!(
        history
            .iter()
            .filter(|rev| rev.action == "Captured")
            .count(),
        1
    );
    Ok(())
}

#[test]
fn identical_offline_captures_keep_their_ids_and_references_after_file_merge() -> Result<()> {
    let mut p = Pair::new()?;
    let (left, ours) = offline_captures(&mut p.local)?;
    let (right, theirs) = offline_captures(&mut p.other)?;
    let incoming_capture = p.other.head.unwrap();
    p.local.update(|c| {
        let item = c.snippets.get_mut(&p.base).unwrap();
        item.expand_on_copy = true;
        item.body = format!("{{% include \"{}\" %}}", ours[0]);
        Ok(())
    })?;
    p.other.update(|c| {
        c.draft = Some(Draft::Snippet(
            Some(theirs[0]),
            c.snippets[&theirs[0]].clone(),
        ));
        c.snippets.get_mut(&p.base).unwrap().notes = "pre-split".into();
        Ok(())
    })?;
    let review = p.local.prepare_merge(&p.source)?;
    assert_eq!(review.remaining(), 0);
    p.local.apply_merge(&review)?;
    let review = p.other.prepare_merge(p.local.repo.path())?;
    p.other.apply_merge(&review)?;
    drop(p.other);
    let mut v = Vault::open(&p.source, key())?;
    assert_eq!(v.collection(), p.local.collection());
    assert_eq!(v.collection().snippets.len(), 7);
    assert_eq!(v.collection().projects.len(), 2);
    for id in theirs {
        let history = v.history(id)?;
        assert_eq!(history.len(), 2);
        assert_eq!(
            (history[0].action, Some(history[0].commit)),
            ("Synced", v.head)
        );
        assert_eq!(
            (history[1].action, history[1].commit),
            ("Captured", incoming_capture)
        );
    }
    for (project, ids) in [(left, ours), (right, theirs)] {
        for id in ids {
            assert_eq!(v.collection().snippets[&id].project, Some(project));
            assert_eq!(v.collection().snippets[&id].body, "Same text");
        }
    }
    assert!(
        matches!(&v.collection().draft, Some(Draft::Snippet(Some(id), item)) if *id == theirs[0] && item.project == Some(right))
    );
    v.move_snippets(&[ours[0]], Some(right))?;
    v.delete_snippets(&[ours[0]])?;
    v.recover_snippet(ours[0])?;
    assert_eq!(v.collection().snippets[&ours[0]].project, Some(right));
    v.update(|c| {
        c.snippets.get_mut(&ours[0]).unwrap().body = "recovered".into();
        Ok(())
    })?;
    let base = &v.collection().snippets[&p.base];
    assert_eq!(base.notes, "pre-split");
    assert_eq!(
        CopyMode::Template(p.base).render(v.collection(), &base.body)?,
        "recovered"
    );
    Ok(())
}

#[test]
fn side_only_deletion_remains_recoverable_after_fast_forward() -> Result<()> {
    let mut p = Pair::new()?;
    p.local.update(|c| {
        c.scratch = "diverged".into();
        Ok(())
    })?;
    let deleted = p.other.update(|c| {
        Ok(c.add_snippet(Snippet {
            title: "Deleted on branch".into(),
            body: "original".into(),
            ..Default::default()
        }))
    })?;
    p.other.delete_snippets(&[deleted])?;
    assert_eq!(
        p.other.prepare_snippet_recovery(deleted)?.title(),
        "Deleted on branch"
    );
    let review = p.local.prepare_merge(&p.source)?;
    p.local.apply_merge(&review)?;
    let review = p.other.prepare_merge(p.local.repo.path())?;
    p.other.apply_merge(&review)?;
    drop(p.other);
    let mut reopened = Vault::open(&p.source, key())?;
    let recovery = reopened.prepare_snippet_recovery(deleted)?;
    assert_eq!(recovery.title(), "Deleted on branch");
    reopened.apply_snippet_recovery(&recovery)?;
    assert_eq!(reopened.collection().snippets[&deleted].body, "original");
    Ok(())
}

#[test]
fn conflict_review_is_deferred_encrypted_then_joins_both_histories() -> Result<()> {
    let mut p = Pair::new()?;
    p.local.update(|c| {
        let s = c.snippets.get_mut(&p.base).unwrap();
        s.title = "Local title".into();
        s.body = "private local version".into();
        s.notes = "local note".into();
        Ok(())
    })?;
    p.other.update(|c| {
        let s = c.snippets.get_mut(&p.base).unwrap();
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
    let s = &p.local.collection().snippets[&p.base];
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
    let [a, b] = p.local.update(|c| {
        Ok(["A", "B"].map(|name| {
            c.add_project(Project {
                title: name.into(),
                ..Default::default()
            })
        }))
    })?;
    let review = p.other.prepare_merge(p.local.repo.path())?;
    p.other.apply_merge(&review)?;
    p.local.update(|c| {
        c.projects.get_mut(&a).unwrap().parent = Some(b);
        Ok(())
    })?;
    p.other.update(|c| {
        c.projects.get_mut(&b).unwrap().parent = Some(a);
        Ok(())
    })?;
    let mut review = p.local.prepare_merge(&p.source)?;
    assert!(review.current().unwrap().label.contains("cycle"));
    review.choose(true);
    p.local.apply_merge(&review)?;
    assert_eq!(p.local.collection().project_path(b), "A / B");
    Ok(())
}
