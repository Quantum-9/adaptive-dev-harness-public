use super::{enabled, pause};
use crate::lifecycle::Lifecycle;
use crate::supervisor::{Clock, Decision};
use crate::timeout_policy::{Deadline, Policy};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const EXIT_ALLOWANCE: Duration = Duration::from_secs(18);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(case: &str) -> io::Result<Self> {
        let name = format!("adh-observation-{case}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir)?;
        Ok(Self { dir })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

fn ten_second_run() -> io::Result<Lifecycle> {
    let limit = Duration::from_secs(10);
    let policy = Policy {
        command: limit,
        inactivity: limit,
        wall: limit,
        grace: Duration::from_millis(500),
    };
    let run = Lifecycle::with_policy(Instant::now(), policy)?;
    run.state().clock = Clock::Controlled(run.started);
    Ok(run)
}

#[test]
fn an_ordinary_build_has_no_probe() -> TestResult {
    let scratch = Scratch::new("ordinary")?;
    assert!(!enabled(&scratch.dir)?);
    Ok(())
}

#[test]
fn a_marker_line_holds_elapsed_wall_and_decision() -> TestResult {
    let run = ten_second_run()?;
    let line = |ns| {
        let now = run.started + Duration::from_nanos(ns);
        run.state().line(run.started, now)
    };
    assert_eq!(line(7), "7 10000000000 Pending");
    run.state().clock = Clock::Controlled(run.started + Duration::from_nanos(8));
    run.confirm()?;
    assert_eq!(line(9), "9 10000000000 Timely(8)");

    let late = ten_second_run()?;
    let wall = late.wall();
    late.state().clock = Clock::Controlled(wall);
    assert!(late.remaining().is_err());
    assert_eq!(
        late.state().line(late.started, wall),
        "10000000000 10000000000 Expired(Wall)"
    );
    Ok(())
}

#[test]
fn a_barrier_opens_only_on_its_release() -> TestResult {
    let scratch = Scratch::new("barrier")?;
    let later = Instant::now().checked_add(Duration::from_secs(3600));
    pause(&scratch.dir, "decided", later)?;
    fs::write(scratch.dir.join("pause-decided"), "")?;
    fs::write(scratch.dir.join("release-attested"), "")?;
    let expired = pause(&scratch.dir, "decided", Some(Instant::now()));
    assert!(expired.is_err(), "rule: a barrier fails closed");
    fs::write(scratch.dir.join("release-decided"), "")?;
    pause(&scratch.dir, "decided", later)?;
    pause(&scratch.dir, "decided", None)?;
    Ok(())
}

#[test]
fn a_barrier_without_release_ends_within_the_exit_allowance() -> TestResult {
    let scratch = Scratch::new("bounded-barrier")?;
    fs::write(scratch.dir.join("pause-decided"), "")?;
    let dir = scratch.dir.clone();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || send.send(pause(&dir, "decided", None).is_err()));
    assert_eq!(
        receive.recv_timeout(EXIT_ALLOWANCE),
        Ok(true),
        "rule: a barrier wait is bounded and fails closed"
    );
    Ok(())
}

#[test]
fn a_failure_is_latched_before_its_write_and_always_refuses() -> TestResult {
    for cause in [Decision::EngineExit(7), Decision::JudgeRejected] {
        let run = ten_second_run()?;
        let mut at_write = None;
        let accepted = run.record_failure(cause, || {
            at_write = Some(run.state().observed(run.started));
            Ok(true)
        })?;
        assert_eq!(
            at_write,
            Some(cause),
            "rule: the cause is latched before its write"
        );
        assert!(!accepted, "rule: a recorded failure refuses");
    }
    Ok(())
}

#[test]
fn an_uncertain_failure_write_is_an_error_that_keeps_the_cause() -> TestResult {
    let run = ten_second_run()?;
    let outcome = run.record_failure(Decision::JudgeRejected, || {
        Err(rusqlite::Error::InvalidQuery)
    });
    assert!(outcome.is_err());
    assert_eq!(
        run.state().observed(run.started),
        Decision::JudgeRejected,
        "rule: an uncertain write never replaces the cause"
    );
    Ok(())
}

#[test]
fn only_a_failure_that_wins_before_the_deadline_is_written() -> TestResult {
    let zero = ten_second_run()?;
    let late = ten_second_run()?;
    late.state().clock = Clock::Controlled(late.wall());
    for (run, cause, expected) in [
        (&zero, Decision::EngineExit(0), Decision::Pending),
        (
            &late,
            Decision::EngineExit(7),
            Decision::Expired(Deadline::Wall),
        ),
        (
            &late,
            Decision::JudgeRejected,
            Decision::Expired(Deadline::Wall),
        ),
    ] {
        let mut written = false;
        let outcome = run.record_failure(cause, || {
            written = true;
            Ok(true)
        });
        assert!(outcome.is_err());
        assert!(!written, "rule: {cause:?} is not written");
        assert_eq!(run.state().observed(run.started), expected);
    }
    Ok(())
}
