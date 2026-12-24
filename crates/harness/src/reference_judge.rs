use crate::worktree::{self, JudgeFolder, Worktree};
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

struct Pins<'a> {
    just: &'a str,
    snapshot: &'a str,
    revision: &'a str,
    tools: &'a str,
    cargo_home: &'a str,
    rustup_home: &'a str,
}

pub(super) fn on_success(
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<bool> {
    let (Some(just), Some(snapshot), Some(revision), Some(tools), Some(cargo_home)) = (
        option_env!("ADH_M0_BUILD_TRUSTED_JUST"),
        option_env!("ADH_M0_BUILD_TRUSTED_SNAPSHOT"),
        option_env!("ADH_M0_BUILD_TRUSTED_JUDGE_REVISION"),
        option_env!("ADH_M0_BUILD_TRUSTED_TOOLS"),
        option_env!("ADH_M0_BUILD_TRUSTED_CARGO_HOME"),
    ) else {
        return Err(io::Error::other("sealed Judge prototype is not configured"));
    };
    let rustup_home = option_env!("ADH_M0_BUILD_TRUSTED_RUSTUP_HOME")
        .ok_or_else(|| io::Error::other("missing trusted Rustup root"))?;
    let pins = Pins {
        just,
        snapshot,
        revision,
        tools,
        cargo_home,
        rustup_home,
    };
    judge(&pins, target, git, home, temp, lifecycle)
}

fn judge(
    pins: &Pins<'_>,
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<bool> {
    if target.base_revision != pins.revision {
        return Err(io::Error::other("trusted offline reference changed"));
    }
    for input in [pins.just, pins.snapshot] {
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
    let JudgeFolder {
        copy,
        home: judge_home,
        temp: judge_temp,
    } = worktree::judge_folder(target, git)?;
    let log = temp.join("judge-output.log");
    let output = OpenOptions::new().create_new(true).write(true).open(&log)?;
    let error = output.try_clone()?;
    let stage = lifecycle.stage(Duration::from_secs(600))?;
    let mut command = crate::linux_grade::reference_command(
        Path::new(pins.just),
        &copy.path,
        &judge_home,
        &judge_temp,
        Path::new(pins.cargo_home),
        Path::new(pins.rustup_home),
        Path::new(pins.snapshot),
    )?;
    command
        .current_dir(&copy.path)
        .env_clear()
        .env("PATH", pins.tools)
        .env("HOME", &judge_home)
        .env("USERPROFILE", &judge_home)
        .env("CARGO_HOME", pins.cargo_home)
        .env("RUSTUP_HOME", pins.rustup_home)
        .env("CARGO_NET_OFFLINE", "true")
        .env("TMPDIR", &judge_temp)
        .env("LC_ALL", "C")
        .args([OsStr::new("check-offline"), OsStr::new(pins.snapshot)])
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::from(error));
    let status = crate::linux_grade::wait(command, &stage, &judge_temp)?;
    worktree::verify_frozen(&copy, git, &judge_home, &judge_temp)?;
    stage.check()?;
    verdict(status, &log)
}

fn verdict(status: ExitStatus, log: &Path) -> io::Result<bool> {
    if status.success() {
        return Ok(true);
    }
    if status.code() == Some(1) && fs::metadata(log)?.len() <= 1_048_576 {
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
