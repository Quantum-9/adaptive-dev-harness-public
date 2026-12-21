use crate::worktree::{self, Worktree};
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

pub(super) fn accepts(target: &Worktree, git: &Path, home: &Path, temp: &Path) -> io::Result<bool> {
    let formatter = Path::new(
        option_env!("ADH_M0_BUILD_INNER_RUSTFMT")
            .ok_or_else(|| io::Error::other("trusted Judge is not sealed for this fixture"))?,
    );
    let metadata = fs::symlink_metadata(formatter)?;
    if !formatter.is_absolute() || !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(io::Error::other(
            "inner fixture's Rustfmt pin is not ordinary and absolute",
        ));
    }
    worktree::verify_frozen(target, git, home, temp)?;
    let passed = run(formatter, &target.path, home, temp)?;
    worktree::verify_frozen(target, git, home, temp)?;
    Ok(passed)
}

#[cfg(target_os = "linux")]
fn run(formatter: &Path, cwd: &Path, home: &Path, temp: &Path) -> io::Result<bool> {
    use harness_os::LinuxProcess;
    use std::{
        process::{Command, Stdio},
        thread,
        time::Instant,
    };
    let mut command = Command::new(formatter);
    command
        .current_dir(cwd)
        .env_clear()
        .env("HOME", home)
        .env("TMPDIR", temp)
        .args(["--check", "--edition", "2024", "src/lib.rs"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = LinuxProcess::spawn(&mut command)?;
    let start = Instant::now();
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
        if start.elapsed() >= Duration::from_secs(15) {
            child.terminate()?;
            crate::linux_launch::reap_bounded(child)?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "inner Judge did not exit",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.terminate()?;
    Ok(child.reap()?.success())
}

#[cfg(windows)]
fn run(formatter: &Path, cwd: &Path, home: &Path, temp: &Path) -> io::Result<bool> {
    crate::native_launch::run_judge_leaf(formatter, cwd, home, temp, Duration::from_secs(15))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn run(_formatter: &Path, _cwd: &Path, _home: &Path, _temp: &Path) -> io::Result<bool> {
    let _ceiling = Duration::from_secs(15);
    Err(io::ErrorKind::Unsupported.into())
}
