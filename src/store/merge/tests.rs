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
