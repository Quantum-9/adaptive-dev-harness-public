use super::{
    Scratch, TestResult, V4_ATTEMPT, V4_DEADLINE_NS, V4_EPOCH, V4_REVISION, bound_claim, evidence,
    stored_state,
};
use crate::storage::{Claim, Store};
use std::path::Path;
use std::time::{Duration, Instant};

const HOUR: Duration = Duration::from_secs(3600);

fn succeed_after_reopening(path: &Path, epoch: &str) -> rusqlite::Result<()> {
    let mut store = Store::open(path)?;
    drop(store.bind(epoch, V4_DEADLINE_NS, Instant::now() + HOUR));
    let proposal = store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
    store.attest(
        proposal,
        V4_ATTEMPT,
        V4_EPOCH,
        V4_DEADLINE_NS - 1,
        V4_DEADLINE_NS,
    )
}

fn assert_reopening_gives_no_success(epoch: &str) -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    drop(bound_claim(&path)?);
    let before = evidence(&path)?;
    let outcome = succeed_after_reopening(&path, epoch);
    assert_eq!(
        stored_state(&path, V4_ATTEMPT)?,
        "claimed",
        "rule: a reopened store never finishes a claim, bound again to {epoch}"
    );
    assert!(outcome.is_err());
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn a_failed_bind_to_another_epoch_gives_a_reopened_store_no_authority() -> TestResult {
    assert_reopening_gives_no_success("other-epoch")
}

#[test]
fn a_second_bind_to_its_own_epoch_gives_a_reopened_store_no_authority() -> TestResult {
    assert_reopening_gives_no_success(V4_EPOCH)
}

fn ready(path: &Path) -> TestResult {
    let mut store = Store::open(path)?;
    store.bind(V4_EPOCH, V4_DEADLINE_NS, Instant::now() + HOUR)?;
    assert!(store.authorize(V4_ATTEMPT, "inert task", "worktree", "fake-engine")?);
    Ok(())
}

#[test]
fn a_reopened_epoch_never_grants_a_ready_attempt() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    ready(&path)?;
    let before = evidence(&path)?;
    let granted = Store::open(&path).and_then(|mut store| store.claim(V4_ATTEMPT));
    assert!(
        !matches!(granted, Ok(Claim::Granted)),
        "rule: a reopened epoch never claims"
    );
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn a_reopened_epoch_never_authorizes_a_second_attempt() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    ready(&path)?;
    let before = evidence(&path)?;
    let authorized = Store::open(&path)
        .and_then(|mut store| store.authorize("second", "inert task", "worktree", "fake-engine"));
    assert!(
        !matches!(authorized, Ok(true)),
        "rule: a reopened epoch never authorizes"
    );
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn a_reopened_epoch_never_records_a_claim_as_failed() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    drop(bound_claim(&path)?);
    let before = evidence(&path)?;
    let finished = Store::open(&path).and_then(|mut store| store.finish(V4_ATTEMPT, false));
    assert!(
        !matches!(finished, Ok(true)),
        "rule: a claim without a known cause is held, never failed on reopen"
    );
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn a_failed_attempt_stays_failed_after_reopening() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    assert!(store.authorize("ended", "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim("ended")?, Claim::Granted);
    assert!(store.finish("ended", false)?);
    assert!(!store.finish("ended", false)?);
    drop(store);
    assert_eq!(Store::open(&path)?.claim("ended")?, Claim::Unavailable);
    assert_eq!(
        stored_state(&path, "ended")?,
        "failed",
        "rule: a terminal attempt is never ready again"
    );
    Ok(())
}
