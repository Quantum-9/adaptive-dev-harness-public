use crate::storage::{Claim, HoldReason, Store};
use crate::worktree;
use harness_os::Outcome;
use std::ffi::OsStr;
use std::fs;
#[cfg(not(windows))]
use std::fs::{File, OpenOptions};
use std::io;
#[cfg(not(windows))]
use std::io::Write;
use std::path::Path;
const ATTEMPT: &str = "offline-m0";

pub(crate) fn run(task: &OsStr) -> io::Result<bool> {
    let (Some(engine_pin), Some(git_pin)) = (
        option_env!("ADH_BUILD_ENGINE_PIN"),
        option_env!("ADH_M0_BUILD_GIT"),
    ) else {
        return Ok(false);
    };
    let engine = Path::new(engine_pin);
    let git = Path::new(git_pin);
    #[cfg(windows)]
    let boundary = crate::native_boundary::NativeBoundary::verify(engine, git)?;
    #[cfg(windows)]
    let root = boundary.root.as_path();
    #[cfg(not(windows))]
    let root = validate_boundary(engine)?;
    let seed = root.join("repo");
    let home = root.join("home");
    let temp = root.join("tmp");
    let db = root.join("attempts.sqlite3");
    #[cfg(windows)]
    let Some(_epoch) = reserve_windows(root, &db)? else {
        return Ok(false);
    };
    #[cfg(not(windows))]
    reserve(root)?;
    #[cfg(windows)]
    let _git = boundary.confirm_git(git)?;
    let target = worktree::prepare(root, &seed, git, &home, &temp)?;
    #[cfg(windows)]
    let _worktree = boundary.confirm_worktree(&target.path)?;
    let task_text = task.to_str().ok_or_else(|| invalid("task is not UTF-8"))?;
    let workspace = target
        .path
        .to_str()
        .ok_or_else(|| invalid("worktree is not UTF-8"))?;
    let binding = format!("{workspace}@{}", target.revision);
    let mut store = open_fresh_store(&db)?;
    if !store
        .authorize(ATTEMPT, task_text, &binding, engine_pin)
        .map_err(io::Error::other)?
        || store.claim(ATTEMPT).map_err(io::Error::other)? != Claim::Granted
    {
        return Ok(false);
    }
    #[cfg(windows)]
    let _engine = boundary.confirm_engine(engine)?;
    run_and_grade(&mut store, task, engine, git, &target, &home, &temp)
}

fn run_and_grade(
    store: &mut Store,
    task: &OsStr,
    engine: &Path,
    git: &Path,
    target: &worktree::Worktree,
    home: &Path,
    temp: &Path,
) -> io::Result<bool> {
    #[cfg(any(windows, target_os = "linux"))]
    let mut deadline = None;
    #[cfg(windows)]
    let outcome =
        crate::native_launch::run_policy(engine, task, &target.path, home, temp, &mut deadline);
    #[cfg(target_os = "linux")]
    let outcome =
        crate::linux_launch::run_policy(engine, task, &target.path, home, temp, &mut deadline);
    #[cfg(not(any(windows, target_os = "linux")))]
    let outcome: io::Result<Outcome> = {
        let _inputs = (task, engine);
        Err(io::ErrorKind::Unsupported.into())
    };
    #[cfg(any(windows, target_os = "linux"))]
    if let (Ok(Outcome::TimedOut), Some(deadline)) = (&outcome, deadline) {
        use crate::timeout_policy::Deadline;
        let hold_reason = match deadline {
            Deadline::Command => HoldReason::CommandTimeout,
            Deadline::Inactivity => HoldReason::InactivityTimeout,
            Deadline::Wall => HoldReason::WallTimeout,
        };
        hold(store, hold_reason)?;
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "sealed fixture timeout; reconcile",
        ));
    }
    if !matches!(outcome, Ok(Outcome::Exited(0))) {
        return finish(store, outcome);
    }
    match grade(target, git, home, temp) {
        Ok(true) => finish(store, Ok(Outcome::Exited(0))),
        Ok(false) => {
            store.reject_judge(ATTEMPT).map_err(io::Error::other)?;
            Ok(false)
        }
        Err(error) => finish(store, Err(error)),
    }
}

fn grade(target: &worktree::Worktree, git: &Path, home: &Path, temp: &Path) -> io::Result<bool> {
    #[cfg(target_os = "linux")]
    if option_env!("ADH_M0_BUILD_TRUSTED_JUST").is_some() {
        return crate::reference_judge::on_success(target, git, home, temp);
    }
    #[cfg(windows)]
    if option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_SCRIPT").is_some() {
        return crate::windows_judge::on_success(target, git, home, temp);
    }
    crate::inner_judge::accepts(target, git, home, temp)
}

#[cfg(windows)]
fn reserve_windows(root: &Path, db: &Path) -> io::Result<Option<crate::native_epoch::NativeEpoch>> {
    let id = option_env!("ADH_M0_BUILD_NATIVE_EPOCH")
        .ok_or_else(|| invalid("missing trusted epoch pin"))?;
    let mut epoch = crate::native_epoch::NativeEpoch::open(root, id)?;
    if epoch.spend()? {
        return Ok(Some(epoch));
    }
    if let Ok(mut store) = Store::open_existing(db) {
        let _recorded = store
            .record_hold(ATTEMPT, HoldReason::Indeterminate)
            .map_err(io::Error::other)?;
    }
    Ok(None)
}

fn open_fresh_store(db: &Path) -> io::Result<Store> {
    fs::symlink_metadata(db)
        .err()
        .filter(|error| error.kind() == io::ErrorKind::NotFound)
        .ok_or_else(|| invalid("attempt database is not fresh"))?;
    Store::open(db).map_err(io::Error::other)
}

fn finish(store: &mut Store, outcome: io::Result<Outcome>) -> io::Result<bool> {
    match outcome {
        Ok(Outcome::Exited(code)) => {
            if !store.finish(ATTEMPT, code == 0).map_err(io::Error::other)? {
                return Err(invalid("terminal attempt update refused"));
            }
            Ok(code == 0)
        }
        Ok(Outcome::TimedOut) => {
            hold(store, HoldReason::WallTimeout)?;
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "fixture timed out; reconcile",
            ))
        }
        Err(error) => {
            hold(store, HoldReason::Indeterminate)?;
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

#[cfg(not(any(unix, windows)))]
fn validate_boundary(_engine: &Path) -> io::Result<&Path> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "private native fixture admission unavailable",
    ))
}

#[cfg(not(windows))]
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
