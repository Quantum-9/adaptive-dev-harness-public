use super::{
    Scratch, TestResult, V4_ATTEMPT, V4_DEADLINE_NS, V4_EPOCH, V4_REVISION, bound_claim, evidence,
    stored_state,
};
use crate::storage::{Claim, HoldReason, Store};
use std::path::Path;
use std::time::{Duration, Instant};

const HOUR: Duration = Duration::from_secs(3600);

#[test]
fn an_ordinary_completion_never_records_success() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    assert!(store.authorize(V4_ATTEMPT, "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim(V4_ATTEMPT)?, Claim::Granted);
    let finished = store.finish(V4_ATTEMPT, true);
    assert_eq!(
        stored_state(&path, V4_ATTEMPT)?,
        "claimed",
        "rule: success needs a proposal, a timely reading and an attestation"
    );
    assert!(!matches!(finished, Ok(true)));
    Ok(())
}

#[test]
fn a_bound_store_never_completes_a_claim_without_a_proposal() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = bound_claim(&path)?;
    let before = evidence(&path)?;
    assert!(!matches!(store.finish(V4_ATTEMPT, true), Ok(true)));
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn a_held_claim_gets_no_proposal() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = bound_claim(&path)?;
    assert!(store.record_hold(V4_ATTEMPT, HoldReason::Indeterminate)?);
    let before = evidence(&path)?;
    assert!(
        store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION).is_err(),
        "rule: only an unheld claim gets a proposal"
    );
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn a_hold_after_the_proposal_stops_the_attestation() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = bound_claim(&path)?;
    let proposal = store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
    assert!(store.record_hold(V4_ATTEMPT, HoldReason::Indeterminate)?);
    let before = evidence(&path)?;
    let attested = store.attest(
        proposal,
        V4_ATTEMPT,
        V4_EPOCH,
        V4_DEADLINE_NS - 1,
        V4_DEADLINE_NS,
    );
    assert!(
        attested.is_err(),
        "rule: an attestation never overrides a hold"
    );
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn only_a_claimed_attempt_gets_a_proposal() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    store.bind(V4_EPOCH, V4_DEADLINE_NS, Instant::now() + HOUR)?;
    for id in ["ready", "failed", "claimed"] {
        assert!(store.authorize(id, "inert task", "worktree", "fake-engine")?);
    }
    for id in ["failed", "claimed"] {
        assert_eq!(store.claim(id)?, Claim::Granted);
    }
    assert!(store.finish("failed", false)?);
    let before = evidence(&path)?;
    for id in ["absent", "ready", "failed"] {
        assert!(
            store.propose(id, V4_EPOCH, V4_REVISION).is_err(),
            "rule: a proposal needs a claim, not {id}"
        );
        assert_eq!(evidence(&path)?, before);
    }
    store.propose("claimed", V4_EPOCH, V4_REVISION)?;
    Ok(())
}

#[test]
fn an_unbound_store_never_attests() -> TestResult {
    let scratch = Scratch::new()?;
    let proposal = bound_claim(&scratch.db_path())?.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
    let other = scratch.dir.join("unbound.sqlite3");
    let mut unbound = Store::open(&other)?;
    assert!(unbound.authorize(V4_ATTEMPT, "inert task", "worktree", "fake-engine")?);
    assert_eq!(unbound.claim(V4_ATTEMPT)?, Claim::Granted);
    let attested = unbound.attest(
        proposal,
        V4_ATTEMPT,
        V4_EPOCH,
        V4_DEADLINE_NS - 1,
        V4_DEADLINE_NS,
    );
    assert!(attested.is_err(), "rule: an attestation needs its epoch");
    assert_eq!(stored_state(&other, V4_ATTEMPT)?, "claimed");
    Ok(())
}

fn attests(path: &Path, epoch: &str, deadline: i64) -> Result<bool, Box<dyn std::error::Error>> {
    let mut store = bound_claim(path)?;
    let proposal = store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
    let before = evidence(path)?;
    let attested = store
        .attest(proposal, V4_ATTEMPT, epoch, V4_DEADLINE_NS - 2, deadline)
        .is_ok();
    assert_eq!(evidence(path)? != before, attested);
    Ok(attested)
}

#[test]
fn an_attestation_names_the_epoch_and_its_sealed_deadline() -> TestResult {
    for (epoch, deadline, accepted) in [
        (V4_EPOCH, V4_DEADLINE_NS, true),
        ("other-epoch", V4_DEADLINE_NS, false),
        (V4_EPOCH, V4_DEADLINE_NS - 1, false),
        (V4_EPOCH, V4_DEADLINE_NS + 1, false),
    ] {
        let scratch = Scratch::new()?;
        assert_eq!(
            attests(&scratch.db_path(), epoch, deadline)?,
            accepted,
            "rule: an attestation is bound to its exact epoch, {epoch} at {deadline}"
        );
    }
    Ok(())
}

#[test]
fn a_proposal_is_committed_only_before_the_deadline() -> TestResult {
    for (budget, accepted) in [(HOUR, true), (Duration::from_secs(2), false)] {
        let scratch = Scratch::new()?;
        let path = scratch.db_path();
        let deadline = Instant::now() + budget;
        let mut store = Store::open(&path)?;
        store.bind(V4_EPOCH, V4_DEADLINE_NS, deadline)?;
        assert!(store.authorize(V4_ATTEMPT, "inert task", "worktree", "fake-engine")?);
        assert_eq!(store.claim(V4_ATTEMPT)?, Claim::Granted);
        let before = evidence(&path)?;
        if !accepted {
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        }
        assert_eq!(
            store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION).is_ok(),
            accepted,
            "rule: a claim made in time gets no proposal after the deadline"
        );
        assert_eq!(evidence(&path)? != before, accepted);
    }
    Ok(())
}

#[test]
fn a_bound_store_is_never_bound_again() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = bound_claim(&path)?;
    let before = evidence(&path)?;
    for (epoch, deadline) in [
        (V4_EPOCH, V4_DEADLINE_NS),
        (V4_EPOCH, V4_DEADLINE_NS + 1),
        ("other-epoch", V4_DEADLINE_NS),
    ] {
        assert!(
            store.bind(epoch, deadline, Instant::now() + HOUR).is_err(),
            "rule: one run has one epoch and one deadline"
        );
        assert_eq!(evidence(&path)?, before);
    }
    Ok(())
}
