use crate::worktree::{self, Worktree};
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

pub(super) fn accepts(
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<bool> {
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
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let stage = lifecycle.stage(Duration::from_secs(15))?;
    let passed = run(
        formatter,
        &target.path,
        home,
        temp,
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        &stage,
    )?;
    worktree::verify_frozen(target, git, home, temp)?;
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    stage.check()?;
    Ok(passed)
}

#[cfg(target_os = "linux")]
fn run(
    formatter: &Path,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<bool> {
    use std::process::Stdio;
    let mut command = crate::linux_grade::command(formatter, temp);
    command
        .current_dir(cwd)
        .env_clear()
        .env("HOME", home)
        .env("TMPDIR", temp)
        .args(["--check", "--edition", "2024", "src/lib.rs"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::linux_grade::wait(command, stage, temp).map(|status| status.success())
}

#[cfg(windows)]
fn run(
    formatter: &Path,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<bool> {
    crate::native_launch::run_judge_leaf(formatter, cwd, home, temp, stage)
}

#[cfg(target_os = "macos")]
fn run(
    formatter: &Path,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<bool> {
    crate::mac_launch::run_judge_leaf(formatter, cwd, home, temp, stage)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn run(_formatter: &Path, _cwd: &Path, _home: &Path, _temp: &Path) -> io::Result<bool> {
    let _ceiling = Duration::from_secs(15);
    Err(io::ErrorKind::Unsupported.into())
}
