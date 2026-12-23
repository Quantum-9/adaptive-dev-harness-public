use super::family::{Children, Program, Release};
use super::writer::{Row, TestResult, claimed, database, held, hour_long_run, row};
use crate::reservation::tests::Fixture;
use crate::storage::HoldReason;
use crate::supervisor::{Helper, cleanup, run_with, start_helper};
use std::fs;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const GRACE: Duration = Duration::from_millis(200);
const PAUSE: Duration = Duration::from_millis(5);
const STUBBORN: [Program; 2] = [Program::Stubborn, Program::StubbornParent];

static TURN: Mutex<()> = Mutex::new(());
static STARTS: AtomicUsize = AtomicUsize::new(0);
static FIRST_REFUSED: AtomicUsize = AtomicUsize::new(0);
static REFUSED: AtomicUsize = AtomicUsize::new(0);

fn limited(helper: Helper) -> io::Result<()> {
    let start = STARTS.fetch_add(1, Ordering::SeqCst);
    let first = FIRST_REFUSED.load(Ordering::SeqCst);
    let refused = REFUSED.load(Ordering::SeqCst);
    if start.checked_sub(first).is_some_and(|turn| turn < refused) {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    start_helper(helper)
}

fn refuse(first: usize, count: usize) -> MutexGuard<'static, ()> {
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    STARTS.store(0, Ordering::SeqCst);
    FIRST_REFUSED.store(first, Ordering::SeqCst);
    REFUSED.store(count, Ordering::SeqCst);
    turn
}

#[derive(Clone, Copy, Debug)]
enum Entry {
    Cleanup,
    Run,
}

#[derive(Debug, PartialEq, Eq)]
struct Ended {
    family_gone: bool,
    row: Row,
    error: bool,
}

fn end_with(
    entry: Entry,
    program: Program,
    first: usize,
    count: usize,
) -> Result<(Ended, usize), Box<dyn std::error::Error>> {
    let _turn = refuse(first, count);
    let case = format!("start-{entry:?}-{program:?}-{first}-{count}");
    let fixture = Fixture::new(&case)?;
    let (reservation, store) = claimed(&fixture)?;
    drop(store);
    let _release = Release::of(&fixture.base);
    let run = hour_long_run(GRACE)?;
    let children = Children::start(&run, &fixture.base, program)?;
    let outcome = match entry {
        Entry::Cleanup => cleanup(
            &run,
            Some(reservation),
            HoldReason::Indeterminate,
            false,
            None,
            limited,
        ),
        Entry::Run => {
            run.claim(reservation)?;
            run_with(run, "inert task".into(), limited)
        }
    };
    let ended = Ended {
        family_gone: children.ended()?,
        row: row(&database(&fixture))?,
        error: outcome.is_err(),
    };
    Ok((ended, STARTS.load(Ordering::SeqCst)))
}

fn assert_each_refused_start_still_ends_the_run(entry: Entry, program: Program) -> TestResult {
    let mut wrong = Vec::new();
    let mut first = 0;
    loop {
        let (ended, starts) = end_with(entry, program, first, 1)?;
        let refused = starts > first;
        let expected = Ended {
            family_gone: true,
            row: held(),
            error: refused || ended.error,
        };
        if ended != expected {
            wrong.push((first, ended));
        }
        if !refused {
            break;
        }
        first += 1;
    }
    assert!(first > 0, "no helper was started");
    assert!(
        wrong.is_empty(),
        "rule: a refused start ends the family, holds and reports, of {first} starts: {wrong:?}"
    );
    Ok(())
}

#[test]
fn cleanup_ends_a_stubborn_child_when_any_helper_cannot_start() -> TestResult {
    assert_each_refused_start_still_ends_the_run(Entry::Cleanup, Program::Stubborn)
}

#[test]
fn cleanup_ends_a_stubborn_family_when_any_helper_cannot_start() -> TestResult {
    assert_each_refused_start_still_ends_the_run(Entry::Cleanup, Program::StubbornParent)
}

#[test]
fn a_run_ends_a_stubborn_child_when_any_helper_cannot_start() -> TestResult {
    assert_each_refused_start_still_ends_the_run(Entry::Run, Program::Stubborn)
}

#[test]
fn a_run_ends_a_stubborn_family_when_any_helper_cannot_start() -> TestResult {
    assert_each_refused_start_still_ends_the_run(Entry::Run, Program::StubbornParent)
}

#[test]
fn a_run_ends_its_family_when_no_helper_can_start() -> TestResult {
    for entry in [Entry::Cleanup, Entry::Run] {
        for program in STUBBORN {
            let (ended, _) = end_with(entry, program, 0, usize::MAX)?;
            assert_eq!(
                ended,
                Ended {
                    family_gone: true,
                    row: held(),
                    error: true,
                },
                "rule: {entry:?} without helpers ends the family, holds and reports, {program:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_stubborn_family_gets_one_stop_request_and_the_whole_grace() -> TestResult {
    const LONG: Duration = Duration::from_secs(1);
    for program in STUBBORN {
        super::in_scratch(&format!("one-stop-{program:?}"), |root| {
            let _release = Release::of(root);
            let run = hour_long_run(LONG)?;
            let children = Children::start(&run, root, program)?;
            let done = AtomicBool::new(false);
            let (outcome, seen) = std::thread::scope(|scope| {
                let watcher = scope.spawn(|| watch(&children, &done));
                let outcome = cleanup(
                    &run,
                    None,
                    HoldReason::Indeterminate,
                    false,
                    None,
                    start_helper,
                );
                std::thread::sleep(GRACE);
                done.store(true, Ordering::SeqCst);
                (outcome, watcher.join().expect("watcher"))
            });
            let (requests, end) = seen?;
            assert!(matches!(outcome, Ok(false)), "{outcome:?}");
            let [(request, alive)] = requests.as_slice() else {
                panic!("rule: one cooperative stop request, not {requests:?}");
            };
            assert!(alive, "rule: the request comes before the kill");
            let grace = end.map(|end| end.saturating_duration_since(*request));
            assert!(
                grace.is_some_and(|grace| grace >= LONG / 2),
                "rule: the kill waits for the grace window, not {grace:?}"
            );
            Ok::<(), Box<dyn std::error::Error>>(())
        })?;
    }
    Ok(())
}

type Seen = (Vec<(Instant, bool)>, Option<Instant>);

fn watch(children: &Children, done: &AtomicBool) -> io::Result<Seen> {
    let mut requests = Vec::new();
    let mut end = None;
    while !done.load(Ordering::SeqCst) {
        let alive = children.alive()?;
        if !alive && end.is_none() {
            end = Some(Instant::now());
        }
        if fs::read_to_string(&children.stop).is_ok_and(|text| text == "STOP\n")
            && fs::remove_file(&children.stop).is_ok()
        {
            requests.push((Instant::now(), alive));
        }
        std::thread::sleep(PAUSE);
    }
    Ok((requests, end))
}

#[test]
fn a_family_that_leaves_when_asked_is_never_killed() -> TestResult {
    super::in_scratch("cooperative", |root| {
        let _release = Release::of(root);
        let run = hour_long_run(Duration::from_secs(10))?;
        let children = Children::start(&run, root, Program::Cooperative)?;
        let outcome = cleanup(
            &run,
            None,
            HoldReason::Indeterminate,
            false,
            None,
            start_helper,
        );
        assert!(matches!(outcome, Ok(false)), "{outcome:?}");
        assert!(children.ended()?);
        assert_eq!(
            children.text()?.lines().last(),
            Some("left"),
            "rule: a family that ends within the grace window is not killed"
        );
        Ok(())
    })
}
