use super::{decision_after_error, in_scratch};
use crate::lifecycle::{Lifecycle, expired};
use crate::storage::{Claim, Store};
use crate::supervisor::{Clock, Decision, supervise, timeout};
use crate::timeout_policy::{Budget, Deadline, Event, Policy};
use std::io;
use std::sync::mpsc;
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const HOUR: Duration = Duration::from_secs(3600);
const MINUTE: Duration = Duration::from_secs(60);
const LIMITS: [Deadline; 3] = [Deadline::Wall, Deadline::Command, Deadline::Inactivity];

fn run_with(command: Duration, inactivity: Duration) -> io::Result<Lifecycle> {
    let policy = Policy {
        command,
        inactivity,
        wall: HOUR,
        grace: Duration::from_millis(1),
    };
    Lifecycle::with_policy(Instant::now(), policy)
}

fn failed_at(run: &Lifecycle, now: Instant, error: &io::Error) -> Decision {
    let mut state = run.state();
    state.clock = Clock::Controlled(now);
    state.failed(Some(error));
    state.observed(run.started)
}

#[test]
fn an_error_that_names_a_limit_long_before_it_is_indeterminate() {
    let decisions = LIMITS.map(|limit| decision_after_error(1, Some(&expired(limit))));
    assert_eq!(
        decisions,
        [Decision::Indeterminate; 3],
        "rule: a limit is a cause only once it is due"
    );
}

#[test]
fn an_engine_limit_that_is_due_is_the_cause_under_its_own_name() -> TestResult {
    let ambiguous = io::Error::other("lost");
    for (command, inactivity, limit) in [
        (MINUTE, HOUR, Deadline::Command),
        (HOUR, MINUTE, Deadline::Inactivity),
    ] {
        for error in [&ambiguous, &expired(limit)] {
            let run = run_with(command, inactivity)?;
            let mut budget = Budget::new(run.policy);
            assert_eq!(budget.event(Event::Started, Duration::ZERO)?, None);
            run.engine_limit(run.started, &budget)?;
            assert_eq!(
                failed_at(&run, run.started + MINUTE, error),
                Decision::Expired(limit),
                "rule: a due limit wins over {error:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_first_error_of_a_worker_stays_the_cause() -> TestResult {
    let ambiguous = io::Error::other("lost");
    let run = run_with(HOUR, HOUR)?;
    let wall = run.started + HOUR;
    for now in [run.started, wall] {
        assert_eq!(
            failed_at(&run, now, &ambiguous),
            Decision::Indeterminate,
            "rule: no later limit replaces the first cause"
        );
    }
    let late = run_with(HOUR, HOUR)?;
    let wall = late.started + HOUR;
    for now in [wall, wall + MINUTE] {
        assert_eq!(
            failed_at(&late, now, &ambiguous),
            Decision::Expired(Deadline::Wall),
            "rule: no later error replaces an expired limit"
        );
    }
    Ok(())
}

#[test]
fn supervision_reports_the_first_error_of_its_worker() -> TestResult {
    let run = run_with(HOUR, HOUR)?;
    let (send, receive) = mpsc::channel();
    for message in ["first", "second"] {
        send.send(Err(io::Error::other(message)))?;
    }
    let reported = supervise(&run, &receive)
        .and_then(Result::err)
        .map(|error| error.to_string());
    assert_eq!(reported.as_deref(), Some("first"));
    Ok(())
}

#[test]
fn each_limit_is_held_under_its_own_name() {
    let reasons = LIMITS.map(|limit| {
        in_scratch(&format!("{limit:?}"), |root| {
            let path = root.join("attempts.sqlite3");
            let mut store = Store::open(&path)?;
            assert!(store.authorize("attempt", "inert task", "worktree", "fake-engine")?);
            assert_eq!(store.claim("attempt")?, Claim::Granted);
            assert!(store.record_hold("attempt", timeout(limit))?);
            rusqlite::Connection::open(&path)?.query_row(
                "SELECT reason FROM attempt_observations WHERE id = 'attempt'",
                [],
                |row| row.get::<_, String>(0),
            )
        })
    });
    assert_eq!(
        reasons,
        ["wall-timeout", "command-timeout", "inactivity-timeout"].map(|name| Ok(name.to_owned()))
    );
}
