use crate::containment::{Ending, Request, Run};
use crate::fixture_stream::{FixtureStream, monitor};
use crate::lifecycle::Lifecycle;
use crate::reservation::Reservation;
use crate::storage::{Claim, Store};
use crate::supervisor::Decision;
use crate::worktree;
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::sync::Arc;

pub(super) const ATTEMPT: &str = "offline-m0";

pub(super) fn execute(task: &OsStr, lifecycle: &Lifecycle) -> io::Result<bool> {
    let (Some(engine_pin), Some(git_pin)) = (
        option_env!("ADH_BUILD_ENGINE_PIN"),
        option_env!("ADH_M0_BUILD_GIT"),
    ) else {
        return Ok(false);
    };
    let engine = Path::new(engine_pin);
    let git = Path::new(git_pin);
    #[cfg(target_os = "linux")]
    preflight(engine, lifecycle)?;
    let (reservation, fresh) = Reservation::acquire(engine, git, lifecycle)?;
    if !fresh {
        reservation.recover(crate::storage::HoldReason::Indeterminate)?;
        return Ok(false);
    }
    let reservation = Arc::new(reservation);
    #[cfg(windows)]
    let lifecycle = &lifecycle.pinned(&reservation);
    lifecycle.remaining()?;
    let root = reservation.db.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let home = root.join("home");
    let temp = root.join("tmp");
    #[cfg(windows)]
    let _git = reservation.boundary.confirm_git(git)?;
    let target = worktree::prepare(root, &root.join("repo"), git, &home, &temp, lifecycle)?;
    #[cfg(windows)]
    let _worktree = reservation.boundary.confirm_worktree(&target.path)?;
    let mut store = claim_attempt(&reservation, task, &target, engine_pin, lifecycle)?;
    store.observe(lifecycle, root)?;
    #[cfg(windows)]
    let _engine = reservation.boundary.confirm_engine(engine)?;
    lifecycle.remaining()?;
    match run_engine(engine, task, root, &reservation, lifecycle)? {
        Ending::Exited(0) => (),
        Ending::Exited(code) => {
            return lifecycle
                .record_failure(Decision::EngineExit(code), || store.finish(ATTEMPT, false));
        }
        Ending::Killed(_) | Ending::Stopped => return Err(invalid("Engine end is unconfirmed")),
    }
    let replay;
    let grading_target = if option_env!("ADH_M0_BUILD_CANDIDATE_FILE").is_some() {
        replay = worktree::replay_candidate(&target, git, &home, &temp)?;
        record_grade_input(&replay, &temp)?;
        &replay
    } else {
        &target
    };
    let accepted = grade(grading_target, git, &home, &temp, lifecycle)?;
    if !accepted {
        return lifecycle.record_failure(Decision::JudgeRejected, || {
            store.reject_judge(ATTEMPT).map(|()| true)
        });
    }
    lifecycle.remaining()?;
    let revision = &grading_target.revision;
    publish(&mut store, &reservation.epoch, revision, lifecycle)
}

#[cfg(target_os = "linux")]
fn preflight(engine: &Path, lifecycle: &Lifecycle) -> io::Result<()> {
    let root = engine
        .ancestors()
        .nth(2)
        .ok_or(io::ErrorKind::InvalidInput)?;
    if root.join("attempt.reserved").symlink_metadata().is_ok() {
        return Ok(());
    }
    crate::sandbox::preflight(Path::new(crate::sandbox::BWRAP), lifecycle.wall())
}

fn run_engine(
    engine: &Path,
    task: &OsStr,
    root: &Path,
    reservation: &Arc<Reservation>,
    lifecycle: &Lifecycle,
) -> io::Result<Ending> {
    let stream = FixtureStream::create(&root.join("engine.events"), lifecycle)?;
    let stop = root.join("engine.stop");
    let request = Request {
        program: engine,
        arguments: &[task.to_owned()],
        folder: root,
        stop: &stop,
    };
    let run = lifecycle.launch(None, |limit| {
        Run::start(&request, Arc::clone(reservation), limit)
    })?;
    monitor(stream, run, lifecycle)
}

fn publish(
    store: &mut Store,
    epoch: &str,
    revision: &str,
    lifecycle: &Lifecycle,
) -> io::Result<bool> {
    let deadline = lifecycle.deadline_ns()?;
    lifecycle.remaining()?;
    let proposal = store
        .propose(ATTEMPT, epoch, revision)
        .map_err(io::Error::other)?;
    let confirmed = lifecycle.confirm()?;
    lifecycle.barrier("decided")?;
    store
        .attest(proposal, ATTEMPT, epoch, confirmed, deadline)
        .map_err(io::Error::other)?;
    lifecycle.barrier("attested")?;
    Ok(true)
}

fn claim_attempt(
    reservation: &Arc<Reservation>,
    task: &OsStr,
    target: &worktree::Worktree,
    engine_pin: &str,
    lifecycle: &Lifecycle,
) -> io::Result<Store> {
    let task_text = task.to_str().ok_or_else(|| invalid("task is not UTF-8"))?;
    let workspace = target
        .path
        .to_str()
        .ok_or_else(|| invalid("worktree is not UTF-8"))?;
    let binding = format!("{workspace}@{}", target.revision);
    lifecycle.remaining()?;
    let mut store = reservation.open_fresh_store()?;
    store
        .bind(
            &reservation.epoch,
            lifecycle.deadline_ns()?,
            lifecycle.wall(),
        )
        .map_err(io::Error::other)?;
    lifecycle.remaining()?;
    if !store
        .authorize(ATTEMPT, task_text, &binding, engine_pin)
        .map_err(io::Error::other)?
    {
        return Err(invalid("authorization refused"));
    }
    lifecycle.claim(Arc::clone(reservation))?;
    if store.claim(ATTEMPT).map_err(io::Error::other)? != Claim::Granted {
        return Err(invalid("claim refused"));
    }
    lifecycle.remaining()?;
    Ok(store)
}

fn record_grade_input(target: &worktree::Worktree, temp: &Path) -> io::Result<()> {
    use std::io::Write as _;
    let mut receipt = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp.join("judge-input.receipt"))?;
    writeln!(
        receipt,
        "base={}\ncandidate={}",
        target.base_revision, target.revision
    )?;
    receipt.sync_all()
}

fn grade(
    target: &worktree::Worktree,
    git: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &Lifecycle,
) -> io::Result<bool> {
    lifecycle.remaining()?;
    #[cfg(target_os = "linux")]
    if option_env!("ADH_M0_BUILD_TRUSTED_JUST").is_some() {
        return crate::reference_judge::on_success(target, git, home, temp, lifecycle);
    }
    #[cfg(windows)]
    if option_env!("ADH_M0_BUILD_WINDOWS_JUDGE_SCRIPT").is_some() {
        return crate::windows_judge::on_success(target, git, home, temp, lifecycle);
    }
    crate::inner_judge::accepts(target, git, home, temp, lifecycle)
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;
