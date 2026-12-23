use super::{
    Scratch, TestResult, V4_ATTEMPT, V4_DEADLINE_NS, V4_EPOCH, V4_REVISION, bound_claim, evidence,
};
use crate::storage::Store;
use rusqlite::Connection;
use std::path::Path;

const LEGACY_ATTEMPTS: &str = "CREATE TABLE attempts (
    id TEXT PRIMARY KEY NOT NULL,
    task TEXT NOT NULL,
    worktree TEXT NOT NULL,
    engine TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('ready', 'claimed', 'succeeded', 'failed'))
) STRICT";

const LEGACY_OBSERVATIONS: &str = "CREATE TABLE attempt_observations (
    id TEXT PRIMARY KEY NOT NULL REFERENCES attempts(id),
    reason TEXT NOT NULL CHECK (reason IN ('wall-timeout', 'indeterminate'))
) STRICT";

const LEGACY: [(i64, bool); 5] = [(1, false), (2, false), (2, true), (3, false), (3, true)];

type Rows = (Vec<String>, Vec<String>);

fn legacy(path: &Path, version: i64, state: &str, held: bool) -> TestResult {
    if version == 3 {
        drop(Store::open(path)?);
    }
    let db = Connection::open(path)?;
    let journal: String = db.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    assert_eq!(journal, "wal");
    if version < 3 {
        db.execute_batch(LEGACY_ATTEMPTS)?;
    }
    if version == 2 {
        db.execute_batch(LEGACY_OBSERVATIONS)?;
    }
    db.pragma_update(None, "user_version", version)?;
    db.execute(
        "INSERT INTO attempts VALUES (?1, 'inert task', 'worktree', 'fake-engine', ?2)",
        [V4_ATTEMPT, state],
    )?;
    if held {
        db.execute(
            "INSERT INTO attempt_observations VALUES (?1, 'wall-timeout')",
            [V4_ATTEMPT],
        )?;
    }
    Ok(())
}

fn legacy_rows(path: &Path) -> rusqlite::Result<Rows> {
    let db = Connection::open(path)?;
    let read = |sql: &str| -> rusqlite::Result<Vec<String>> {
        db.prepare(sql)?.query_map([], |row| row.get(0))?.collect()
    };
    let attempts = read("SELECT concat_ws('|', id, task, worktree, engine, state) FROM attempts")?;
    let observed = read("SELECT name FROM sqlite_schema WHERE name = 'attempt_observations'")?;
    let observations = if observed.is_empty() {
        Vec::new()
    } else {
        read("SELECT concat_ws('|', id, reason) FROM attempt_observations")?
    };
    Ok((attempts, observations))
}

fn assert_only_a_bare_success_is_refused(
    open: impl Fn(&Path) -> rusqlite::Result<Store>,
) -> TestResult {
    let mut accepted = Vec::new();
    for (version, held) in LEGACY {
        let scratch = Scratch::new()?;
        let claimed = scratch.dir.join("claimed.sqlite3");
        legacy(&claimed, version, "claimed", held)?;
        drop(open(&claimed)?);

        let path = scratch.db_path();
        legacy(&path, version, "succeeded", held)?;
        let before = legacy_rows(&path)?;
        if open(&path).is_ok() {
            accepted.push((version, held));
        }
        assert_eq!(
            legacy_rows(&path)?,
            before,
            "rule: a bare success stays unchanged, version {version}, held {held}"
        );
    }
    assert_eq!(
        accepted,
        [],
        "rule: a bare success fences its epoch, as (version, held)"
    );
    Ok(())
}

#[test]
fn opening_an_old_store_refuses_a_bare_success() -> TestResult {
    assert_only_a_bare_success_is_refused(Store::open)
}

#[test]
fn recovery_of_an_old_store_refuses_a_bare_success() -> TestResult {
    assert_only_a_bare_success_is_refused(|path| Store::open_existing(path, V4_EPOCH))
}

fn attested(path: &Path) -> TestResult {
    let mut store = bound_claim(path)?;
    let proposal = store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
    store.attest(
        proposal,
        V4_ATTEMPT,
        V4_EPOCH,
        V4_DEADLINE_NS - 1,
        V4_DEADLINE_NS,
    )?;
    Ok(())
}

fn assert_recovery_refuses(change: &str, epoch: &str) -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    attested(&path)?;
    drop(Store::open_existing(&path, V4_EPOCH)?);
    Connection::open(&path)?.execute_batch(&format!(
        "PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON; {change}"
    ))?;
    let before = evidence(&path)?;
    for _ in 0..2 {
        assert!(
            Store::open_existing(&path, epoch).is_err(),
            "rule: recovery accepts only an exact, unheld pair, after {change:?} as {epoch}"
        );
        assert_eq!(evidence(&path)?, before);
    }
    Ok(())
}

#[test]
fn recovery_refuses_an_attested_success_of_another_epoch() -> TestResult {
    assert_recovery_refuses("", "other-epoch")?;
    assert_recovery_refuses("UPDATE run_epoch SET epoch = 'other-epoch'", "other-epoch")
}

#[test]
fn recovery_refuses_an_attested_success_with_a_hold() -> TestResult {
    assert_recovery_refuses(
        "INSERT INTO attempt_observations VALUES ('offline-m0', 'indeterminate')",
        V4_EPOCH,
    )
}

#[test]
fn recovery_refuses_a_success_whose_evidence_does_not_match() -> TestResult {
    for change in [
        "DELETE FROM attempt_proposals",
        "DELETE FROM attempt_attestations",
        "UPDATE run_epoch SET deadline_ns = deadline_ns + 1",
        "UPDATE attempt_attestations SET confirmed_ns = deadline_ns",
    ] {
        assert_recovery_refuses(change, V4_EPOCH)?;
    }
    Ok(())
}
