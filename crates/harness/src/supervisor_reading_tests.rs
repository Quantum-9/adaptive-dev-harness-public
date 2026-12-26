use super::transcript::{EVENTS, Exit, Watched, compiled, watched};
use crate::fixture_stream::tests::during_reads;
use crate::lifecycle::{Lifecycle, reason};
use crate::supervisor::{Clock, Decision};
use crate::timeout_policy::{Deadline, Policy};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const HOUR: Duration = Duration::from_secs(3600);
const MINUTE: Duration = Duration::from_secs(60);
const JUST_UNDER_A_MINUTE: Duration = Duration::new(59, 999_999_999);
const READS_BEFORE_THE_MOVED_LIMIT: u32 = 20;
const MOST_READS: u32 = 200;
const STAYS: Exit = Exit {
    after_seconds: 40,
    code: 0,
};

#[derive(Clone, Copy, Debug)]
enum Look {
    LimitThenWall,
    Wall,
    WallInTheNextRead,
}

const LOOKS: [Look; 3] = [Look::LimitThenWall, Look::Wall, Look::WallInTheNextRead];

struct Seen {
    named: Option<Deadline>,
    decision: Decision,
    reads: u32,
}

fn run_with([command, inactivity]: [Duration; 2]) -> io::Result<Lifecycle> {
    let policy = Policy {
        command,
        inactivity,
        wall: HOUR,
        grace: Duration::from_millis(1),
    };
    Lifecycle::with_policy(Instant::now(), policy)
}

fn append(dir: &Path, text: &str) -> io::Result<()> {
    OpenOptions::new()
        .append(true)
        .open(dir.join(EVENTS))?
        .write_all(text.as_bytes())
}

fn set_clock(run: &Lifecycle, now: Instant) {
    run.state().clock = Clock::Controlled(now);
}

fn look(run: &Lifecycle, now: Instant) {
    set_clock(run, now);
    drop(run.remaining());
}

fn monitored(
    engine: &Path,
    case: &str,
    run: &Lifecycle,
    mut reading: impl FnMut(&Lifecycle, &Path, u32) -> io::Result<()> + 'static,
) -> io::Result<Seen> {
    let dir = engine.with_file_name(case);
    fs::create_dir(&dir)?;
    fs::write(dir.join("transcript"), "")?;
    let reads = Arc::new(AtomicU32::new(0));
    let (counter, observed, folder) = (Arc::clone(&reads), run.clone(), dir.clone());
    during_reads(move || {
        let read = counter.fetch_add(1, Ordering::Relaxed) + 1;
        if read > MOST_READS {
            return Err(io::Error::other("the run goes on after its limits"));
        }
        reading(&observed, &folder, read)
    });
    let Watched {
        outcome, decision, ..
    } = watched(run, engine, case, &dir, STAYS)?;
    Ok(Seen {
        named: outcome.err().as_ref().and_then(reason),
        decision,
        reads: reads.load(Ordering::Relaxed),
    })
}

fn assert_the_cause_after_a_stalled_read(
    case: &str,
    limits: [Duration; 2],
    known: &'static str,
    expected: Deadline,
) -> TestResult {
    super::in_scratch(case, |root| {
        let engine = compiled(root)?;
        let mut wrong = Vec::new();
        for late in ["", "EVENT\n"] {
            for looks in LOOKS {
                let run = run_with(limits)?;
                let wall = run.wall();
                let name = format!("{case}-{looks:?}-{}", late.len());
                let seen = monitored(&engine, &name, &run, move |run, dir, read| {
                    match (read, looks) {
                        (1, _) => append(dir, known)?,
                        (2, Look::LimitThenWall) => {
                            append(dir, late)?;
                            look(run, Instant::now() + MINUTE);
                            look(run, wall);
                        }
                        (2, Look::Wall) => {
                            append(dir, late)?;
                            look(run, wall);
                        }
                        (2, Look::WallInTheNextRead) => {
                            append(dir, late)?;
                            set_clock(run, wall);
                        }
                        _ => look(run, wall),
                    }
                    Ok(())
                })?;
                assert!(seen.reads >= 2, "fixture: no read was under way");
                let found = (seen.named, seen.decision);
                if found != (Some(expected), Decision::Expired(expected)) {
                    wrong.push((looks, late, found));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "rule: the limit that passed first is the cause, also during a read: \
             not {expected:?} but {wrong:#?}"
        );
        Ok(())
    })
}

#[test]
fn silence_that_reaches_its_limit_during_a_read_is_an_inactivity_timeout() -> TestResult {
    let limits = [2 * HOUR, MINUTE];
    assert_the_cause_after_a_stalled_read("read-silent", limits, "", Deadline::Inactivity)
}

#[test]
fn silence_after_an_event_reaches_its_limit_during_a_read() -> TestResult {
    let limits = [2 * HOUR, MINUTE];
    assert_the_cause_after_a_stalled_read("read-event", limits, "EVENT\n", Deadline::Inactivity)
}

#[test]
fn a_command_that_reaches_its_limit_during_a_read_is_a_command_timeout() -> TestResult {
    let limits = [MINUTE, 2 * HOUR];
    assert_the_cause_after_a_stalled_read("read-command", limits, "CMD+\n", Deadline::Command)
}

#[test]
fn control_the_wall_alone_during_a_read_is_a_wall_timeout() -> TestResult {
    let limits = [2 * HOUR, 2 * HOUR];
    assert_the_cause_after_a_stalled_read("read-wall", limits, "CMD+\n", Deadline::Wall)
}

fn watched_by_a_supervisor(engine: &Path, case: &str, text: &'static str) -> io::Result<Seen> {
    let run = run_with([2 * HOUR, MINUTE])?;
    let mut first = Instant::now();
    let over = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !over.load(Ordering::Relaxed) {
                drop(run.remaining());
                thread::yield_now();
            }
        });
        let seen = monitored(engine, case, &run, move |run, dir, read| {
            match read {
                1 => first = Instant::now(),
                2 => append(dir, text)?,
                3 => set_clock(run, first + JUST_UNDER_A_MINUTE),
                READS_BEFORE_THE_MOVED_LIMIT => set_clock(run, Instant::now() + MINUTE),
                _ => {}
            }
            Ok(())
        });
        over.store(true, Ordering::Relaxed);
        seen
    })
}

#[test]
fn control_an_event_in_time_moves_the_inactivity_limit() -> TestResult {
    super::in_scratch("read-moved", |root| {
        let engine = compiled(root)?;
        for (case, text, moved) in [("read-still", "", false), ("read-active", "EVENT\n", true)] {
            let seen = watched_by_a_supervisor(&engine, case, text)?;
            assert_eq!(
                (seen.decision, seen.reads >= READS_BEFORE_THE_MOVED_LIMIT),
                (Decision::Expired(Deadline::Inactivity), moved),
                "rule: only an event in time moves the limit, and silence after it \
                 expires: {text:?}, {} reads",
                seen.reads
            );
        }
        Ok(())
    })
}
