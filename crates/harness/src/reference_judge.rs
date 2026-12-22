use crate::worktree::{self, Worktree};
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

pub(super) fn on_success(
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<bool> {
    let (Some(just), Some(snapshot), Some(revision), Some(tool_path), Some(cargo_home)) = (
        option_env!("ADH_M0_BUILD_TRUSTED_JUST"),
        option_env!("ADH_M0_BUILD_TRUSTED_SNAPSHOT"),
        option_env!("ADH_M0_BUILD_TRUSTED_JUDGE_REVISION"),
        option_env!("ADH_M0_BUILD_TRUSTED_TOOLS"),
        option_env!("ADH_M0_BUILD_TRUSTED_CARGO_HOME"),
    ) else {
        return Err(io::Error::other("sealed Judge prototype is not configured"));
    };
    if target.base_revision != revision {
        return Err(io::Error::other("trusted offline reference changed"));
    }
    for input in [just, snapshot] {
        let path = Path::new(input);
        if !path.is_absolute()
            || path.canonicalize()? != path
            || !fs::symlink_metadata(path)?.is_file()
        {
            return Err(io::Error::other(
                "trusted Judge input is not an ordinary absolute file",
            ));
        }
    }
    worktree::verify_frozen(target, git, home, temp)?;
    let log = temp.join("judge-output.log");
    let output = OpenOptions::new().create_new(true).write(true).open(&log)?;
    let error = output.try_clone()?;
    let stage = lifecycle.stage(Duration::from_secs(600))?;
    let rustup = option_env!("ADH_M0_BUILD_TRUSTED_RUSTUP_HOME")
        .ok_or_else(|| io::Error::other("missing trusted Rustup root"))?;
    let mut command = crate::linux_grade::reference_command(
        Path::new(just),
        &target.path,
        home,
        temp,
        Path::new(cargo_home),
        Path::new(rustup),
        Path::new(snapshot),
    )?;
    command
        .current_dir(&target.path)
        .env_clear()
        .env("PATH", tool_path)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("CARGO_HOME", cargo_home)
        .env("RUSTUP_HOME", rustup)
        .env("CARGO_NET_OFFLINE", "true")
        .env("TMPDIR", temp)
        .env("LC_ALL", "C")
        .args([OsStr::new("check-offline"), OsStr::new(snapshot)])
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::from(error));
    let status = crate::linux_grade::wait(command, &stage, temp)?;
    worktree::verify_frozen(target, git, home, temp)?;
    stage.check()?;
    verdict(status, &log)
}

fn verdict(status: ExitStatus, log: &Path) -> io::Result<bool> {
    if status.success() {
        return Ok(true);
    }
    if fs::metadata(log)?.len() <= 1_048_576 {
        let output = fs::read_to_string(log)?;
        if output.lines().any(|line| line.starts_with("FAIL fmt:"))
            && output.lines().any(|line| line.starts_with("Diff in "))
        {
            return Ok(false);
        }
    }
    Err(io::Error::other(
        "reference Judge did not return a conclusive verdict",
    ))
}

#[cfg(test)]
#[path = "reference_judge_tests.rs"]
mod tests;
