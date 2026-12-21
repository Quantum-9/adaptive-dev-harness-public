use crate::storage::{Claim, HoldReason, Store};
use crate::worktree;
use harness_os::Outcome;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

const ATTEMPT: &str = "offline-m0";

pub(crate) fn run(task: &OsStr) -> io::Result<bool> {
    let (Some(engine_pin), Some(git_pin)) = (
        option_env!("ADH_BUILD_ENGINE_PIN"),
        option_env!("ADH_M0_BUILD_GIT"),
    ) else {
        return Ok(false);
    };
    let engine = Path::new(engine_pin);
    let root = validate_boundary(engine)?;
    let seed = root.join("repo");
    let home = root.join("home");
    let temp = root.join("tmp");
    reserve(root)?;
    let target = worktree::prepare(root, &seed, Path::new(git_pin), &home, &temp)?;
    let task_text = task.to_str().ok_or_else(|| invalid("task is not UTF-8"))?;
    let workspace = target
        .path
        .to_str()
        .ok_or_else(|| invalid("worktree is not UTF-8"))?;
    let binding = format!("{workspace}@{}", target.revision);
    let db = root.join("attempts.sqlite3");
    fs::symlink_metadata(&db)
        .err()
        .filter(|error| error.kind() == io::ErrorKind::NotFound)
        .ok_or_else(|| invalid("attempt database is not fresh"))?;
    let mut store = Store::open(&db).map_err(io::Error::other)?;
    if !store
        .authorize(ATTEMPT, task_text, &binding, engine_pin)
        .map_err(io::Error::other)?
        || store.claim(ATTEMPT).map_err(io::Error::other)? != Claim::Granted
    {
        return Ok(false);
    }
    match harness_os::run_fixture(
        engine,
        task,
        &target.path,
        &home,
        &temp,
        Duration::from_secs(8),
    ) {
        Ok(Outcome::Exited(code)) => {
            if !store.finish(ATTEMPT, code == 0).map_err(io::Error::other)? {
                return Err(invalid("terminal attempt update refused"));
            }
            Ok(code == 0)
        }
        Ok(Outcome::TimedOut) => {
            hold(&mut store, HoldReason::WallTimeout)?;
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "fixture timed out; reconcile",
            ))
        }
        Err(error) => {
            hold(&mut store, HoldReason::Indeterminate)?;
            Err(error)
        }
    }
}

fn hold(store: &mut Store, reason: HoldReason) -> io::Result<()> {
    if !store
        .record_hold(ATTEMPT, reason)
        .map_err(io::Error::other)?
    {
        return Err(invalid("attempt hold was not recorded; reconcile"));
    }
    Ok(())
}

#[cfg(unix)]
fn validate_boundary(engine: &Path) -> io::Result<&Path> {
    use std::os::unix::fs::MetadataExt;
    let bin = engine
        .parent()
        .ok_or_else(|| invalid("missing Engine directory"))?;
    let root = bin
        .parent()
        .ok_or_else(|| invalid("missing fixture root"))?;
    if !engine.is_absolute()
        || engine.canonicalize()? != engine
        || engine.file_name() != Some(OsStr::new("m0-fake-engine"))
        || bin.file_name() != Some(OsStr::new("bin"))
        || root.file_name() != Some(OsStr::new("positive"))
        || std::env::current_dir()?.canonicalize()? != root.join("repo")
    {
        return Err(invalid("not the pinned private fixture"));
    }
    let owner = fs::symlink_metadata(root)?.uid();
    for dir in [
        root,
        bin,
        &root.join("home"),
        &root.join("tmp"),
        &root.join("repo"),
    ] {
        let metadata = fs::symlink_metadata(dir)?;
        if !metadata.is_dir()
            || metadata.mode() & 0o777 != 0o700
            || metadata.uid() != owner
            || dir.canonicalize()? != dir
        {
            return Err(invalid(
                "fixture directories must be private, owned and stable",
            ));
        }
    }
    let executable = fs::symlink_metadata(engine)?;
    if !executable.is_file()
        || executable.uid() != owner
        || executable.nlink() != 1
        || executable.mode() & 0o777 != 0o700
    {
        return Err(invalid("fixture executable is not private and regular"));
    }
    Ok(root)
}

#[cfg(not(unix))]
fn validate_boundary(_engine: &Path) -> io::Result<&Path> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "private native fixture admission unavailable",
    ))
}

fn reserve(root: &Path) -> io::Result<()> {
    let mut marker = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("attempt.reserved"))?;
    marker.write_all(b"offline-m0\n")?;
    marker.sync_all()?;
    File::open(root)?.sync_all()
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
