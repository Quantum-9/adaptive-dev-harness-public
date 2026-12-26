use super::{
    Scratch, TestResult, V4_ATTEMPT, V4_DEADLINE_NS, V4_EPOCH, V4_REVISION, bound_claim, evidence,
    stored_state,
};
use crate::storage::{Claim, Store};
use crate::supervisor::Clock;
use std::path::Path;
use std::time::{Duration, Instant};

const HOUR: Duration = Duration::from_secs(3600);
const INSTANT: Duration = Duration::from_nanos(1);

#[test]
fn a_proposal_is_refused_at_the_deadline_and_accepted_one_nanosecond_before() -> TestResult {
    let last = Instant::now() + HOUR;
    let deadline = last + INSTANT;
    for (now, accepted) in [(last, true), (deadline, false), (deadline + INSTANT, false)] {
        let scratch = Scratch::new()?;
        let path = scratch.db_path();
        let mut store = Store::open(&path)?;
        store.bind(V4_EPOCH, V4_DEADLINE_NS, deadline)?;
        assert!(store.authorize(V4_ATTEMPT, "inert task", "worktree", "fake-engine")?);
        assert_eq!(store.claim(V4_ATTEMPT)?, Claim::Granted);
        let before = evidence(&path)?;
        store.clock = Clock::Controlled(now);
        assert_eq!(
            store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION).is_ok(),
            accepted,
            "rule: expiry includes equality, at {now:?} for {deadline:?}"
        );
        assert_eq!(evidence(&path)? != before, accepted);
    }
    Ok(())
}

fn bound_and_ready(path: &Path) -> rusqlite::Result<Store> {
    let mut store = Store::open(path)?;
    store.bind(V4_EPOCH, V4_DEADLINE_NS, Instant::now() + HOUR)?;
    assert!(store.authorize(V4_ATTEMPT, "inert task", "worktree", "fake-engine")?);
    Ok(store)
}

#[test]
fn a_handle_opened_before_the_bind_of_another_never_authorizes() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut earlier = Store::open(&path)?;
    let mut owner = bound_and_ready(&path)?;
    let before = evidence(&path)?;
    let authorized = earlier.authorize("second", "inert task", "worktree", "fake-engine");
    assert_eq!(
        evidence(&path)?,
        before,
        "rule: only the run that owns the epoch authorizes"
    );
    assert!(!matches!(authorized, Ok(true)));
    assert!(owner.authorize("second", "inert task", "worktree", "fake-engine")?);
    Ok(())
}

#[test]
fn a_handle_opened_before_the_bind_of_another_never_claims() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut earlier = Store::open(&path)?;
    let mut owner = bound_and_ready(&path)?;
    let claimed = earlier.claim(V4_ATTEMPT);
    assert_eq!(
        stored_state(&path, V4_ATTEMPT)?,
        "ready",
        "rule: only the run that owns the epoch claims"
    );
    assert!(!matches!(claimed, Ok(Claim::Granted)));
    assert_eq!(owner.claim(V4_ATTEMPT)?, Claim::Granted);
    Ok(())
}

#[test]
fn a_handle_opened_before_the_bind_of_another_never_finishes() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut earlier = Store::open(&path)?;
    let mut owner = bound_claim(&path)?;
    let before = evidence(&path)?;
    let finished = earlier.finish(V4_ATTEMPT, false);
    assert_eq!(
        evidence(&path)?,
        before,
        "rule: only the run that made the claim records its failure"
    );
    assert!(!matches!(finished, Ok(true)));
    assert!(earlier.reject_judge(V4_ATTEMPT).is_err());
    assert_eq!(evidence(&path)?, before);
    assert!(owner.finish(V4_ATTEMPT, false)?);
    Ok(())
}
