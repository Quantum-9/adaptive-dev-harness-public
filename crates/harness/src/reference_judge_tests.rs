use super::{on_success, verdict};
use crate::lifecycle::Lifecycle;
use crate::worktree::tests::unsealed;
use std::fs;
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::ExitStatus;

#[path = "reference_judge_ending_tests.rs"]
mod ending;
#[path = "reference_judge_place_tests.rs"]
mod place;

const FORMAT_REJECTION: &str = "pass deny\nFAIL fmt: last 40 lines\nDiff in src/lib.rs:1:\n";

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(case: &str) -> io::Result<Self> {
        let name = format!("adh-reference-judge-{case}-{}", std::process::id());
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
fn only_a_conclusive_judge_result_is_a_verdict() -> io::Result<()> {
    let scratch = Scratch::new("verdict")?;
    let log = scratch.dir.join("judge-output.log");
    for (code, output, expected) in [
        (0, "", Some(true)),
        (1, FORMAT_REJECTION, Some(false)),
        (1, "", None),
        (1, "FAIL fmt: last 40 lines\n", None),
    ] {
        fs::write(&log, output)?;
        let status = ExitStatus::from_raw(code << 8);
        assert_eq!(verdict(status, &log).ok(), expected, "{code} {output:?}");
    }
    Ok(())
}

#[test]
fn an_unsealed_reference_judge_gives_no_verdict() -> io::Result<()> {
    let scratch = Scratch::new("unsealed")?;
    let dir = &scratch.dir;
    let run = Lifecycle::begin()?;
    let target = unsealed(dir, "baseline-id", "candidate-id", &run);
    assert!(on_success(&target, dir, dir, dir, &run).is_err());
    Ok(())
}
