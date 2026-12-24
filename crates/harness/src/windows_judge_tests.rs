use super::{hold, judge_arguments, on_success, pin};
use crate::lifecycle::Lifecycle;
use crate::native_boundary::tests::junction;
use crate::reservation::tests::Fixture;
use crate::worktree::tests::unsealed;
use std::fs;
use std::path::Path;

#[path = "windows_judge_place_tests.rs"]
mod place;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_judge_pin_that_is_missing_or_empty_is_refused() -> TestResult {
    assert_eq!(pin(Some("sealed"))?, "sealed");
    assert!(pin(None).is_err());
    assert!(pin(Some("")).is_err());
    Ok(())
}

#[test]
fn a_build_without_judge_pins_gives_no_verdict() -> TestResult {
    let fixture = Fixture::new("judge-unsealed")?;
    let root = &fixture.root;
    let run = Lifecycle::begin()?;
    let target = unsealed(root, "baseline-id", "candidate-id", &run);
    assert!(
        on_success(&target, root, root, root, &run).is_err(),
        "rule: an unavailable Judge neither accepts nor rejects"
    );
    assert!(judge_arguments("judge.ps1", root, root, root).is_err());
    Ok(())
}

#[test]
fn a_held_judge_file_cannot_change() -> TestResult {
    let fixture = Fixture::new("judge-held")?;
    let script = fixture.root.join("judge.ps1");
    fs::write(&script, "sealed")?;
    let held = hold(&script)?;
    assert!(fs::write(&script, "other").is_err());
    assert!(fs::remove_file(&script).is_err());
    assert_eq!(fs::read(&script)?, b"sealed");
    drop(held);
    assert!(fs::write(&script, "other").is_ok());
    Ok(())
}

#[test]
fn only_a_canonical_local_judge_file_is_trusted() -> TestResult {
    let fixture = Fixture::new("judge-path")?;
    let script = fixture.root.join("judge.ps1");
    assert!(hold(&script).is_err());
    fs::write(&script, "sealed")?;
    assert!(hold(&script).is_ok());
    assert!(hold(&fixture.root).is_err(), "rule: the pin is a file");
    assert!(hold(Path::new("Cargo.toml")).is_err());

    let alias = fixture.base.join("alias");
    junction(&alias, &fixture.root)?;
    let refused = hold(&alias.join("judge.ps1")).is_err();
    fs::remove_dir(&alias)?;
    assert!(refused, "rule: a path through a junction is not canonical");
    Ok(())
}
