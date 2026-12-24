use super::transcript::{Exit, Report, observe};
use crate::lifecycle::reason;
use crate::supervisor::Decision;
use crate::timeout_policy::{Deadline, Policy};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const EVENTS: usize = 100_000;
const SECOND: Duration = Duration::from_secs(1);
const LIMIT: Duration = Duration::from_secs(2);
const WALL: Duration = Duration::from_secs(8);
const LINGERS: Exit = Exit {
    after_seconds: 4,
    code: 0,
};
const STAYS: Exit = Exit {
    after_seconds: 40,
    code: 0,
};
const GRACE: Duration = Duration::from_millis(200);
const MARGIN: Duration = Duration::from_secs(3);

fn policy(command: Duration, inactivity: Duration) -> Policy {
    Policy {
        command,
        inactivity,
        wall: WALL,
        grace: GRACE,
    }
}

fn finishes_in_time(case: &str, events: usize) -> TestResult {
    let text = format!("CMD+\n{}CMD-\n", "EVENT\n".repeat(events));
    let Report {
        outcome,
        decision,
        wrote_for,
        ..
    } = super::in_scratch(case, |root| {
        observe(policy(LIMIT, WALL), root, &text, LINGERS)
    })?;
    assert!(wrote_for < SECOND, "fixture: the command itself was slow");
    assert!(
        outcome.is_ok() && decision == Decision::Pending,
        "rule: a command that finished after {wrote_for:?} is no timeout: \
         {outcome:?} with {decision:?}"
    );
    Ok(())
}

fn ends_when_silent(case: &str, events: usize) -> TestResult {
    let text = "EVENT\n".repeat(events);
    let Report {
        outcome,
        decision,
        silent_for,
        ..
    } = super::in_scratch(case, |root| {
        observe(policy(WALL, SECOND), root, &text, STAYS)
    })?;
    assert!(
        silent_for < SECOND + GRACE + MARGIN,
        "rule: a silent Engine ends at its limit, whatever it wrote before: \
         it was silent for {silent_for:?}, {outcome:?} with {decision:?}"
    );
    assert_eq!(
        (outcome.as_ref().err().and_then(reason), decision),
        (
            Some(Deadline::Inactivity),
            Decision::Expired(Deadline::Inactivity)
        ),
        "rule: silence is an inactivity timeout"
    );
    Ok(())
}

#[test]
fn a_burst_that_ends_its_command_in_time_is_no_command_timeout() -> TestResult {
    finishes_in_time("burst-command", EVENTS)
}

#[test]
fn control_a_short_command_in_time_is_no_command_timeout() -> TestResult {
    finishes_in_time("short-command", 3)
}

#[test]
fn an_engine_that_is_silent_after_a_burst_ends_at_its_inactivity_limit() -> TestResult {
    ends_when_silent("burst-silence", EVENTS)
}

#[test]
fn control_an_engine_that_is_silent_after_one_event_ends_at_its_inactivity_limit() -> TestResult {
    ends_when_silent("short-silence", 1)
}
