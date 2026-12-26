use super::{Lifecycle, reason};
use crate::storage::{Claim, Store};
use crate::supervisor::{Clock, Decision, Process};
use crate::timeout_policy::{Budget, Deadline, Event, Policy};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ATTEMPT: &str = "offline-m0";
const EPOCH: &str = "epoch";
const HOUR: Duration = Duration::from_secs(3600);
const MINUTE: Duration = Duration::from_secs(60);
const INSTANT: Duration = Duration::from_nanos(1);

fn policy(command: Duration, inactivity: Duration, wall: Duration) -> Policy {
    Policy {
        command,
        inactivity,
        wall,
        grace: Duration::from_millis(1),
    }
}

fn hour_long_run() -> io::Result<Lifecycle> {
    Lifecycle::with_policy(Instant::now(), policy(HOUR, HOUR, HOUR))
}

fn just_before(moment: Instant) -> Instant {
    moment.checked_sub(INSTANT).expect("earlier instant")
}

fn at(run: &Lifecycle, now: Instant) -> Result<Duration, Option<Deadline>> {
    run.state().clock = Clock::Controlled(now);
    run.remaining().map_err(|error| reason(&error))
}

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(case: &str) -> io::Result<Self> {
        let name = format!("adh-lifecycle-{case}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir)?;
        Ok(Self { dir })
    }

    fn db_path(&self) -> PathBuf {
        self.dir.join("attempts.sqlite3")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

fn claimed_store(path: &Path, clock: Clock, wall: Instant) -> rusqlite::Result<Store> {
    let mut store = Store::open(path)?;
    store.clock = clock;
    store.bind(EPOCH, 1, wall)?;
    assert!(store.authorize(ATTEMPT, "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim(ATTEMPT)?, Claim::Granted);
    Ok(store)
}

fn row(path: &Path) -> rusqlite::Result<(String, Option<String>)> {
    rusqlite::Connection::open(path)?.query_row(
        "SELECT a.state, o.reason FROM attempts a LEFT JOIN attempt_observations o USING (id)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

#[test]
fn a_run_has_time_left_only_strictly_before_the_wall() -> TestResult {
    let run = hour_long_run()?;
    let wall = run.started + HOUR;
    assert_eq!(at(&run, run.started), Ok(HOUR));
    assert_eq!(at(&run, just_before(wall)), Ok(INSTANT));
    assert_eq!(
        at(&run, wall),
        Err(Some(Deadline::Wall)),
        "rule: a run expires at the wall deadline itself"
    );
    Ok(())
}

#[test]
fn confirmation_waits_for_an_outstanding_launch() -> TestResult {
    let run = hour_long_run()?;
    run.state().launching = true;
    assert!(
        run.confirm().is_err(),
        "rule: no success is decided while a launch is outstanding"
    );
    run.state().launching = false;
    assert!(run.confirm().is_ok());
    Ok(())
}

fn spawns(run: &Lifecycle) -> bool {
    let mut spawned = false;
    let refused = run.launch(None, |_| {
        spawned = true;
        Err::<Process, _>(io::ErrorKind::NotFound.into())
    });
    assert!(refused.is_err());
    spawned
}

#[test]
fn a_launch_is_requested_only_with_time_left_and_no_other_launch() -> TestResult {
    assert!(spawns(&hour_long_run()?));

    let busy = hour_long_run()?;
    busy.state().launching = true;
    assert!(
        !spawns(&busy),
        "rule: a second launch is never requested while one is outstanding"
    );

    let late = Lifecycle::with_policy(Instant::now(), policy(HOUR, HOUR, Duration::ZERO))?;
    assert!(
        !spawns(&late),
        "rule: no launch is requested at or after the deadline"
    );
    Ok(())
}

#[test]
fn a_silent_engine_expires_at_its_inactivity_limit() -> TestResult {
    let run = Lifecycle::with_policy(Instant::now(), policy(HOUR, MINUTE, HOUR))?;
    run.engine_limit(run.started, &Budget::new(run.policy))?;
    let limit = run.started + MINUTE;
    assert_eq!(at(&run, just_before(limit)), Ok(INSTANT));
    assert_eq!(
        at(&run, limit),
        Err(Some(Deadline::Inactivity)),
        "rule: a silent engine expires at the inactivity limit"
    );
    Ok(())
}

#[test]
fn an_engine_command_expires_at_its_command_limit() -> TestResult {
    let run = Lifecycle::with_policy(Instant::now(), policy(MINUTE, HOUR, HOUR))?;
    let mut budget = Budget::new(run.policy);
    assert_eq!(budget.event(Event::Started, Duration::ZERO)?, None);
    run.engine_limit(run.started, &budget)?;
    assert_eq!(
        at(&run, run.started + MINUTE),
        Err(Some(Deadline::Command)),
        "rule: an engine command expires at the command limit"
    );
    Ok(())
}

#[test]
fn an_engine_limit_never_replaces_an_earlier_or_equal_wall() -> TestResult {
    for inactivity in [HOUR, 2 * HOUR] {
        let run = Lifecycle::with_policy(Instant::now(), policy(2 * HOUR, inactivity, HOUR))?;
        run.engine_limit(run.started, &Budget::new(run.policy))?;
        assert_eq!(
            at(&run, run.started + HOUR),
            Err(Some(Deadline::Wall)),
            "rule: the wall wins a tie and is never extended"
        );
    }
    Ok(())
}

#[test]
fn the_wall_wins_a_tie_with_an_engine_that_started_later() -> TestResult {
    let run = Lifecycle::with_policy(Instant::now(), policy(HOUR, 59 * MINUTE, HOUR))?;
    run.engine_limit(run.started + MINUTE, &Budget::new(run.policy))?;
    assert_eq!(
        at(&run, run.started + HOUR),
        Err(Some(Deadline::Wall)),
        "rule: the wall wins a tie"
    );
    Ok(())
}

#[test]
fn a_finished_engine_leaves_only_the_wall_limit() -> TestResult {
    let run = Lifecycle::with_policy(Instant::now(), policy(HOUR, MINUTE, HOUR))?;
    run.engine_limit(run.started, &Budget::new(run.policy))?;
    run.engine_done()?;
    assert_eq!(
        at(&run, run.started + MINUTE),
        Ok(59 * MINUTE),
        "rule: inactivity ends with the engine"
    );
    assert_eq!(at(&run, run.started + HOUR), Err(Some(Deadline::Wall)));
    Ok(())
}

#[test]
fn an_owned_command_expires_at_the_command_limit() -> TestResult {
    let run = Lifecycle::with_policy(Instant::now(), policy(MINUTE, HOUR, HOUR))?;
    let before = Instant::now();
    let stage = run.stage(Duration::MAX)?;
    let after = Instant::now();
    assert!(at(&run, just_before(before + MINUTE)).is_ok());
    assert!(stage.check().is_ok());
    run.state().clock = Clock::Controlled(after + MINUTE);
    assert_eq!(
        stage.check().map_err(|error| reason(&error)),
        Err(Some(Deadline::Command)),
        "rule: an owned command expires at the command limit"
    );
    drop(stage);
    assert_eq!(
        at(&run, after + MINUTE),
        Err(Some(Deadline::Command)),
        "rule: the first cause stays after the command ends"
    );
    Ok(())
}

#[test]
fn an_owned_command_never_extends_the_wall() -> TestResult {
    let run = Lifecycle::with_policy(Instant::now(), policy(HOUR, HOUR, MINUTE))?;
    let _stage = run.stage(Duration::MAX)?;
    assert_eq!(
        at(&run, run.started + MINUTE),
        Err(Some(Deadline::Wall)),
        "rule: a command budget never extends the wall"
    );
    Ok(())
}

#[test]
fn a_finished_command_no_longer_limits_the_run() -> TestResult {
    let run = Lifecycle::with_policy(Instant::now(), policy(MINUTE, HOUR, HOUR))?;
    drop(run.stage(Duration::MAX)?);
    assert_eq!(
        at(&run, just_before(run.started + HOUR)),
        Ok(INSTANT),
        "rule: a finished command does not expire"
    );
    Ok(())
}

#[test]
fn a_longer_command_inside_another_never_extends_the_outer_limit() -> TestResult {
    for finished in [false, true] {
        let run = hour_long_run()?;
        let _outer = run.stage(MINUTE)?;
        let after = Instant::now();
        let inner = run.stage(30 * MINUTE)?;
        let inner = if finished { None } else { Some(inner) };
        assert_eq!(
            at(&run, after + MINUTE),
            Err(Some(Deadline::Command)),
            "rule: the outer limit stands, inner command finished: {finished}"
        );
        drop(inner);
    }
    Ok(())
}

#[test]
fn the_store_refuses_work_at_the_deadline() -> TestResult {
    let scratch = Scratch::new("store-deadline")?;
    let deadline = Instant::now() + HOUR;
    let timely = scratch.dir.join("timely.sqlite3");
    drop(claimed_store(
        &timely,
        Clock::Controlled(just_before(deadline)),
        deadline,
    )?);
    assert_eq!(row(&timely)?, ("claimed".to_owned(), None));

    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    store.clock = Clock::Controlled(deadline);
    assert!(
        store.bind(EPOCH, 1, deadline).is_err(),
        "rule: the store does no work at the deadline itself"
    );
    let version: i64 =
        rusqlite::Connection::open(&path)?
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
    assert_eq!(version, 3);
    Ok(())
}

fn write_failure(store: &mut Store, cause: Decision) -> rusqlite::Result<bool> {
    if cause == Decision::JudgeRejected {
        store.reject_judge(ATTEMPT).map(|()| true)
    } else {
        store.finish(ATTEMPT, false)
    }
}

fn failures() -> [(Decision, (String, Option<String>)); 2] {
    [
        (Decision::EngineExit(7), ("failed".to_owned(), None)),
        (
            Decision::JudgeRejected,
            ("failed".to_owned(), Some("judge-rejection".to_owned())),
        ),
    ]
}

#[test]
fn a_latched_failure_is_recorded_only_within_its_evidence_bound() -> TestResult {
    let scratch = Scratch::new("evidence-bound")?;
    for (index, (cause, recorded)) in failures().into_iter().enumerate() {
        for late in [false, true] {
            let path = scratch.dir.join(format!("{index}-{late}.sqlite3"));
            let run = hour_long_run()?;
            let outcome = run.record_failure(cause, || {
                let end = run.failure_deadline().expect("evidence bound");
                let now = if late { end + MINUTE } else { just_before(end) };
                let mut store = claimed_store(&path, Clock::Controlled(now), run.wall())?;
                store.observe(&run, &scratch.dir).expect("observed run");
                write_failure(&mut store, cause)
            });
            if late {
                assert!(outcome.is_err(), "rule: recording a failure is bounded");
                assert_eq!(row(&path)?, ("claimed".to_owned(), None));
            } else {
                assert!(!outcome?);
                assert_eq!(row(&path)?, recorded);
            }
        }
    }
    Ok(())
}

fn row_after_a_delayed_write(name: &str, cause: Decision) -> io::Result<(String, Option<String>)> {
    let scratch = Scratch::new(name)?;
    let path = scratch.db_path();
    let wall = Duration::from_secs(2);
    let run = Lifecycle::with_policy(Instant::now(), policy(HOUR, HOUR, wall))?;
    let mut store = claimed_store(&path, Clock::System, run.wall()).map_err(io::Error::other)?;
    store.observe(&run, &scratch.dir)?;
    let accepted = run.record_failure(cause, || {
        std::thread::sleep(run.wall().saturating_duration_since(Instant::now()));
        assert!(Instant::now() >= run.wall());
        write_failure(&mut store, cause)
    })?;
    assert!(!accepted, "rule: a recorded failure is never a success");
    row(&path).map_err(io::Error::other)
}

#[test]
fn an_engine_failure_latched_before_the_wall_is_recorded_after_it() -> TestResult {
    assert_eq!(
        row_after_a_delayed_write("delayed-engine", Decision::EngineExit(7))?,
        ("failed".to_owned(), None),
        "rule: a delayed write keeps the first cause"
    );
    Ok(())
}

#[test]
fn a_judge_rejection_latched_before_the_wall_is_recorded_after_it() -> TestResult {
    assert_eq!(
        row_after_a_delayed_write("delayed-judge", Decision::JudgeRejected)?,
        ("failed".to_owned(), Some("judge-rejection".to_owned())),
        "rule: a delayed write keeps the first cause"
    );
    Ok(())
}
