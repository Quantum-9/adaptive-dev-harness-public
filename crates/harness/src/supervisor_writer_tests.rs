use crate::controller::ATTEMPT;
use crate::lifecycle::Lifecycle;
use crate::reservation::Reservation;
use crate::reservation::tests::Fixture;
use crate::storage::{Claim, HoldReason, Store};
use crate::supervisor::{Clock, Decision, cleanup, start_helper};
use crate::timeout_policy::Policy;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(super) type TestResult = Result<(), Box<dyn std::error::Error>>;
pub(super) type Row = (String, Option<String>);

const HOUR: Duration = Duration::from_secs(3600);
const LATE: Duration = Duration::from_millis(500);
const BOUND: Duration = Duration::from_secs(20);

pub(super) fn hour_long_run(grace: Duration) -> io::Result<Lifecycle> {
    let policy = Policy {
        command: HOUR,
        inactivity: HOUR,
        wall: HOUR,
        grace,
    };
    Lifecycle::with_policy(Instant::now(), policy)
}

pub(super) fn database(fixture: &Fixture) -> PathBuf {
    fixture.root.join("attempts.sqlite3")
}

#[cfg(windows)]
fn reserve(fixture: &Fixture) -> io::Result<Reservation> {
    fixture.reserve()
}

#[cfg(target_os = "linux")]
fn reserve(fixture: &Fixture) -> io::Result<Reservation> {
    let run = Lifecycle::begin()?;
    crate::reservation::tests::within(&fixture.root.join("repo"), || {
        Reservation::acquire(&fixture.engine, &fixture.engine, &run)
    })
    .map(|(reservation, _)| reservation)
}

pub(super) fn claimed(
    fixture: &Fixture,
) -> Result<(Arc<Reservation>, Store), Box<dyn std::error::Error>> {
    let reservation = reserve(fixture)?;
    let mut store = reservation.open_fresh_store()?;
    assert!(store.authorize(ATTEMPT, "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim(ATTEMPT)?, Claim::Granted);
    Ok((Arc::new(reservation), store))
}

pub(super) fn row(path: &Path) -> rusqlite::Result<Row> {
    rusqlite::Connection::open(path)?.query_row(
        "SELECT a.state, o.reason FROM attempts a LEFT JOIN attempt_observations o USING (id)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

pub(super) fn held() -> Row {
    ("claimed".to_owned(), Some("indeterminate".to_owned()))
}

fn unheld() -> Row {
    ("claimed".to_owned(), None)
}

#[test]
fn a_failure_write_that_changed_no_row_is_uncertain() -> TestResult {
    for cause in [Decision::EngineExit(7), Decision::JudgeRejected] {
        let run = hour_long_run(Duration::ZERO)?;
        run.state().clock = Clock::Controlled(run.started);
        let recorded = run.record_failure(cause, || Ok(false));
        assert!(
            recorded.is_err(),
            "rule: a write that changed no row recorded nothing, {cause:?}: {recorded:?}"
        );
        assert_eq!(
            run.state().observed(run.started),
            cause,
            "rule: an uncertain write never replaces the cause"
        );
    }
    Ok(())
}

#[test]
fn an_engine_failure_that_reached_no_claim_is_uncertain() -> TestResult {
    super::in_scratch("no-claim", |root| {
        let path = root.join("attempts.sqlite3");
        let run = hour_long_run(Duration::ZERO)?;
        let mut store = Store::open(&path)?;
        assert!(store.authorize(ATTEMPT, "inert task", "worktree", "fake-engine")?);
        let recorded = run.record_failure(Decision::EngineExit(7), || store.finish(ATTEMPT, false));
        assert_eq!(row(&path)?, ("ready".to_owned(), None));
        assert!(
            recorded.is_err(),
            "rule: a failure that the store refused is not recorded: {recorded:?}"
        );
        Ok(())
    })
}

#[test]
fn cleanup_keeps_the_failure_of_a_late_writer() -> TestResult {
    let fixture = Fixture::new("late-writer")?;
    let (reservation, mut store) = claimed(&fixture)?;
    let run = hour_long_run(Duration::ZERO)?;
    let (send, pending) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(LATE);
        let written = store.finish(ATTEMPT, false);
        drop(store);
        send.send(Ok(false)).expect("cleanup waits for the writer");
        written
    });
    let outcome = cleanup(
        &run,
        Some(reservation),
        HoldReason::Indeterminate,
        false,
        Some(pending),
        start_helper,
    );
    let written = writer.join().expect("late writer");
    assert_eq!(
        row(&database(&fixture))?,
        ("failed".to_owned(), None),
        "rule: no hold races the write of a failure"
    );
    assert_eq!(written, Ok(true));
    assert!(!matches!(outcome, Ok(true)));
    Ok(())
}

#[test]
fn cleanup_holds_only_after_an_uncertain_late_writer_returned() -> TestResult {
    let fixture = Fixture::new("uncertain-writer")?;
    let (reservation, store) = claimed(&fixture)?;
    let path = database(&fixture);
    let run = hour_long_run(Duration::ZERO)?;
    let (send, pending) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(LATE);
        let seen = row(&path);
        drop(store);
        send.send(Err(io::Error::other("unknown write")))
            .expect("cleanup waits for the writer");
        seen
    });
    let outcome = cleanup(
        &run,
        Some(reservation),
        HoldReason::Indeterminate,
        false,
        Some(pending),
        start_helper,
    );
    assert_eq!(
        writer.join().expect("late writer"),
        Ok(unheld()),
        "rule: no hold starts while a write is outstanding"
    );
    assert_eq!(row(&database(&fixture))?, held());
    assert!(!matches!(outcome, Ok(true)));
    Ok(())
}

#[test]
fn cleanup_never_holds_over_a_writer_that_does_not_return() -> TestResult {
    let fixture = Fixture::new("stalled-writer")?;
    let (reservation, store) = claimed(&fixture)?;
    let run = hour_long_run(Duration::ZERO)?;
    let (stalled, pending) = mpsc::channel();
    let before = Instant::now();
    let outcome = cleanup(
        &run,
        Some(reservation),
        HoldReason::Indeterminate,
        false,
        Some(pending),
        start_helper,
    );
    assert!(before.elapsed() < BOUND, "rule: cleanup is bounded");
    assert_eq!(
        row(&database(&fixture))?,
        unheld(),
        "rule: an outstanding writer is not quiescent, so no hold is added"
    );
    assert!(outcome.is_err());
    drop((stalled, store));
    Ok(())
}
