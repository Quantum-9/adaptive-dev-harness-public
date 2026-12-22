use crate::worktree::{self, Worktree};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::io::{Read, Seek};
use std::path::Path;
use std::process::ExitStatus;
use std::time::Duration;

#[cfg(any(windows, target_os = "linux"))]
const ARGUMENTS: [&str; 4] = ["--check", "--edition", "2024", "src/lib.rs"];

pub(super) fn accepts(
    target: &Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    #[cfg(any(windows, target_os = "linux"))] lifecycle: &crate::lifecycle::Lifecycle,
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
    #[cfg(any(windows, target_os = "linux"))]
    let stage = lifecycle.stage(Duration::from_secs(15))?;
    let mut output = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(temp.join("inner-judge-output.log"))?;
    let status = run(
        formatter,
        &target.path,
        home,
        temp,
        output.try_clone()?,
        #[cfg(any(windows, target_os = "linux"))]
        &stage,
    )?;
    worktree::verify_frozen(target, git, home, temp)?;
    #[cfg(any(windows, target_os = "linux"))]
    stage.check()?;
    verdict(status, &mut output)
}

fn verdict(status: ExitStatus, output: &mut File) -> io::Result<bool> {
    if status.success() {
        return Ok(true);
    }
    if status.code() == Some(1) {
        const DIFF_HEADER: &[u8] = b"Diff in ";
        output.rewind()?;
        let mut prefix = Vec::new();
        output
            .take(DIFF_HEADER.len() as u64)
            .read_to_end(&mut prefix)?;
        if prefix == DIFF_HEADER {
            return Ok(false);
        }
    }
    Err(io::Error::other(
        "inner Judge did not return a conclusive verdict",
    ))
}

#[cfg(target_os = "linux")]
fn run(
    formatter: &Path,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    output: File,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<ExitStatus> {
    use std::process::Stdio;
    let mut command = crate::linux_grade::command(formatter, temp);
    command
        .current_dir(cwd)
        .env_clear()
        .env("HOME", home)
        .env("TMPDIR", temp)
        .args(ARGUMENTS)
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::null());
    crate::linux_grade::wait(command, stage, temp)
}

#[cfg(windows)]
fn run(
    formatter: &Path,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    output: File,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<ExitStatus> {
    use std::os::windows::process::ExitStatusExt;
    let arguments = ARGUMENTS.map(std::ffi::OsString::from);
    crate::native_launch::run_judge_process(
        formatter,
        &arguments,
        cwd,
        home,
        temp,
        Some(output.into()),
        stage,
    )
    .map(ExitStatus::from_raw)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn run(
    _formatter: &Path,
    _cwd: &Path,
    _home: &Path,
    _temp: &Path,
    _output: File,
) -> io::Result<ExitStatus> {
    let _ceiling = Duration::from_secs(15);
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
#[path = "inner_judge_tests.rs"]
mod tests;
