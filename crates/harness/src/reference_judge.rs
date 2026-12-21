use crate::worktree::{self, Worktree};
use harness_os::LinuxProcess;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn on_success(
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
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
    if target.revision != revision {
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
    let mut command = Command::new(just);
    command
        .current_dir(&target.path)
        .env_clear()
        .env("PATH", tool_path)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("CARGO_HOME", cargo_home)
        .env(
            "RUSTUP_HOME",
            option_env!("ADH_M0_BUILD_TRUSTED_RUSTUP_HOME")
                .ok_or_else(|| io::Error::other("missing trusted Rustup root"))?,
        )
        .env("CARGO_NET_OFFLINE", "true")
        .env("TMPDIR", temp)
        .env("LC_ALL", "C")
        .args([OsStr::new("check-offline"), OsStr::new(snapshot)])
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::from(error));
    let status = wait(LinuxProcess::spawn(&mut command)?)?;
    worktree::verify_frozen(target, git, home, temp)?;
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

fn wait(child: LinuxProcess) -> io::Result<ExitStatus> {
    let clock = Instant::now();
    loop {
        match child.exited() {
            Ok(true) => break,
            Ok(false) => {}
            Err(error) => {
                child.terminate()?;
                crate::linux_launch::reap_bounded(child)?;
                return Err(error);
            }
        }
        if clock.elapsed() >= Duration::from_secs(600) {
            child.terminate()?;
            crate::linux_launch::reap_bounded(child)?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "isolated reference Judge timed out",
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
    child.terminate()?;
    child.reap()
}
