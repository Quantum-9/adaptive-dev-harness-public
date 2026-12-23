use super::{Scratch, TestResult};
use crate::controller::{ATTEMPT, publish};
use crate::lifecycle::Lifecycle;
use crate::storage::{Claim, Store};
use crate::supervisor::Clock;
use crate::timeout_policy::Policy;
use rusqlite::Connection;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

const EPOCH: &str = "epoch";
const HOUR: Duration = Duration::from_secs(3600);
const INSTANT: Duration = Duration::from_nanos(1);
const LOCKED: Duration = Duration::from_millis(500);

#[derive(Debug, PartialEq, Eq)]
struct Published {
    accepted: bool,
    state: String,
    proposals: i64,
    confirmed: Option<i64>,
}

fn published(accepted: bool, path: &Path) -> rusqlite::Result<Published> {
    Connection::open(path)?.query_row(
        "SELECT state, (SELECT count(*) FROM attempt_proposals),
            (SELECT max(confirmed_ns) FROM attempt_attestations) FROM attempts",
        [],
        |row| {
            Ok(Published {
                accepted,
                state: row.get(0)?,
                proposals: row.get(1)?,
                confirmed: row.get(2)?,
            })
        },
    )
}

fn publish_across_a_lock(
    case: &str,
    committed: Duration,
) -> Result<Published, Box<dyn std::error::Error>> {
    let scratch = Scratch::new(case)?;
    let path = scratch.dir.join("attempts.sqlite3");
    let policy = Policy {
        command: HOUR,
        inactivity: HOUR,
        wall: HOUR,
        grace: INSTANT,
    };
    let run = Lifecycle::with_policy(Instant::now(), policy)?;
    run.state().clock = Clock::Controlled(run.started);
    let mut store = Store::open(&path)?;
    store.bind(EPOCH, run.deadline_ns()?, run.wall())?;
    assert!(store.authorize(ATTEMPT, "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim(ATTEMPT)?, Claim::Granted);
    let writer = Connection::open(&path)?;
    writer.execute_batch("BEGIN IMMEDIATE")?;
    let later = run.clone();
    let release = std::thread::spawn(move || -> io::Result<()> {
        std::thread::sleep(LOCKED);
        later.state().clock = Clock::Controlled(later.started + committed);
        writer.execute_batch("ROLLBACK").map_err(io::Error::other)
    });
    let accepted = matches!(publish(&mut store, EPOCH, "revision", &run), Ok(true));
    release.join().expect("lock holder")?;
    drop(store);
    Ok(published(accepted, &path)?)
}

#[test]
fn a_success_carries_the_time_read_after_its_proposal_was_committed() -> TestResult {
    let last = HOUR.saturating_sub(INSTANT);
    assert_eq!(
        publish_across_a_lock("publish-timely", last)?,
        Published {
            accepted: true,
            state: "succeeded".to_owned(),
            proposals: 1,
            confirmed: Some(i64::try_from(last.as_nanos())?),
        },
        "rule: no sample from before the commit counts"
    );
    Ok(())
}

#[test]
fn a_proposal_committed_at_the_deadline_is_never_a_success() -> TestResult {
    for (case, committed) in [("publish-at", HOUR), ("publish-after", HOUR + INSTANT)] {
        assert_eq!(
            publish_across_a_lock(case, committed)?,
            Published {
                accepted: false,
                state: "claimed".to_owned(),
                proposals: 1,
                confirmed: None,
            },
            "rule: a commit acknowledged at or after the deadline loses"
        );
    }
    Ok(())
}
