use super::{grade, record_grade_input};
use crate::lifecycle::Lifecycle;
use crate::worktree::tests::unsealed;
use std::fs;
use std::io;
use std::path::PathBuf;

#[path = "controller_publish_tests.rs"]
mod publish;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(case: &str) -> io::Result<Self> {
        let name = format!("adh-controller-{case}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir)?;
        Ok(Self { dir })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

#[test]
fn the_baseline_and_candidate_are_recorded_for_grading() -> TestResult {
    let scratch = Scratch::new("receipt")?;
    let target = unsealed(
        &scratch.dir,
        "baseline-id",
        "candidate-id",
        &Lifecycle::begin()?,
    );
    record_grade_input(&target, &scratch.dir)?;
    let receipt = fs::read_to_string(scratch.dir.join("judge-input.receipt"))?;
    for identity in ["baseline-id", "candidate-id"] {
        assert_eq!(receipt.matches(identity).count(), 1, "{receipt:?}");
    }
    Ok(())
}

#[test]
fn a_build_without_a_sealed_judge_never_accepts() -> TestResult {
    let scratch = Scratch::new("unsealed")?;
    let dir = &scratch.dir;
    let run = Lifecycle::begin()?;
    let target = unsealed(dir, "baseline-id", "candidate-id", &run);
    assert!(grade(&target, dir, dir, dir, &run).is_err());
    assert!(crate::inner_judge::accepts(&target, dir, dir, dir, &run).is_err());
    Ok(())
}
