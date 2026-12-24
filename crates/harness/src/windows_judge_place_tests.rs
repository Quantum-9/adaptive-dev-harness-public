use crate::reservation::Reservation;
use crate::reservation::tests::git;
use crate::windows_judge::{Pins, judge};
use crate::worktree::Worktree;
use crate::worktree::tests::Seed;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

#[path = "outer_judge_tests.rs"]
mod outer;

const PROGRAM: &str = "pwsh.exe";

fn reserve(mut seed: Seed) -> io::Result<(Seed, Arc<Reservation>)> {
    let reservation = Arc::new(seed.fixture.reserve()?);
    seed.run = seed.run.pinned(&reservation);
    Ok((seed, reservation))
}

fn arguments(script: &str, workspace: &Path, git: &Path, temp: &Path) -> io::Result<Vec<OsString>> {
    if !Path::new(script).is_file() || !git.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(vec![
        "--workspace".into(),
        workspace.into(),
        "--temp".into(),
        temp.into(),
    ])
}

fn judged(seed: &Seed, target: &Worktree, trusted: &Path, program: &Path) -> io::Result<bool> {
    let script = trusted.join("judge.ps1");
    fs::write(&script, "")?;
    let pins = Pins {
        pwsh: program.to_str().ok_or(io::ErrorKind::InvalidData)?,
        script: script.to_str().ok_or(io::ErrorKind::InvalidData)?,
        revision: &target.base_revision,
        arguments,
    };
    judge(&pins, target, &git()?, &seed.home, &seed.temp, &seed.run)
}
