use crate::worktree::{self, Worktree};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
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
    let folder = if target.witness.is_none() {
        Some(worktree::judge_folder(target, git)?)
    } else {
        None
    };
    let log = temp.join("inner-judge-output.log");
    let (target, home, temp) = folder.as_ref().map_or((target, home, temp), |folder| {
        (&folder.copy, folder.home.as_path(), folder.temp.as_path())
    });
    #[cfg(any(windows, target_os = "linux"))]
    let stage = lifecycle.stage(Duration::from_secs(15))?;
    let mut output = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(log)?;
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

fn arguments(cwd: &Path, temp: &Path) -> io::Result<Vec<OsString>> {
    let mut arguments = vec!["--config-path".into(), settings(cwd, temp)?.into()];
    arguments.extend(ARGUMENTS.map(OsString::from));
    Ok(arguments)
}

fn settings(cwd: &Path, temp: &Path) -> io::Result<PathBuf> {
    if let Some(index) = index(cwd)? {
        if !index.starts_with(b"DIRC\0\0\0\x02") || !tracks(&index, "src/lib.rs")? {
            return Err(io::Error::other("graded folder has no plain Git index"));
        }
        for name in [
            "src/.rustfmt.toml",
            "src/rustfmt.toml",
            ".rustfmt.toml",
            "rustfmt.toml",
        ] {
            if tracks(&index, name)? {
                return Ok(cwd.join(name));
            }
        }
    }
    let defaults = temp.join("inner-judge-defaults.toml");
    match fs::remove_file(&defaults) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        Ok(()) | Err(_) => (),
    }
    File::create_new(&defaults)?;
    Ok(defaults)
}

fn index(cwd: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut directory = cwd.join(".git");
    if directory.is_file() {
        let link = fs::read_to_string(&directory)?;
        let link = link.trim_end().strip_prefix("gitdir: ");
        directory = cwd.join(link.ok_or(io::ErrorKind::InvalidData)?);
    }
    if !directory.try_exists()? {
        return Ok(None);
    }
    fs::read(directory.join("index")).map(Some)
}

fn tracks(index: &[u8], name: &str) -> io::Result<bool> {
    // EXTERNAL: https://git-scm.com/docs/index-format
    let length = u8::try_from(name.len()).map_err(io::Error::other)?;
    let entry = [&[length], name.as_bytes(), &[0]].concat();
    Ok(index
        .windows(entry.len())
        .any(|bytes| bytes == entry || cfg!(windows) && bytes.eq_ignore_ascii_case(&entry)))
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
        .args(arguments(cwd, temp)?)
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
    crate::native_launch::run_judge_process(
        formatter,
        &arguments(cwd, temp)?,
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
