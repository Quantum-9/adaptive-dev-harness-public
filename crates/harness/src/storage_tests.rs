use super::storage::{Claim, Store};
use rusqlite::Connection;
use std::fs::{self, DirBuilder};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let parent = std::env::temp_dir().canonicalize()?;
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = DirBuilder::new();
            builder.mode(0o700);
            builder
        };
        #[cfg(not(unix))]
        let builder = DirBuilder::new();
        for _ in 0..32 {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!("adh-store-test-{}-{number}", std::process::id()));
            match builder.create(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create fresh storage test scratch",
        ))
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

fn stored_state(path: &Path, id: &str) -> rusqlite::Result<String> {
    let db = Connection::open(path)?;
    db.query_row("SELECT state FROM attempts WHERE id = ?1", [id], |row| {
        row.get(0)
    })
}

#[test]
fn storage_claim_is_durable_and_never_regranted_on_reopen() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    assert_eq!(store.claim("absent")?, Claim::Unavailable);
    assert!(!store.finish("absent", true)?);
    assert!(
        store.authorize("attempt", "inert task", "worktree-a", "fake-engine")?,
        "M0_STORAGE_AUTHORIZATION_MISSING"
    );
    assert_eq!(stored_state(&path, "attempt")?, "ready");
    assert!(!store.finish("attempt", true)?);
    assert_eq!(store.claim("attempt")?, Claim::Granted);
    assert_eq!(stored_state(&path, "attempt")?, "claimed");
    drop(store);

    let mut reopened = Store::open(&path)?;
    assert_eq!(reopened.claim("attempt")?, Claim::Unavailable);
    assert_eq!(stored_state(&path, "attempt")?, "claimed");
    assert!(reopened.finish("attempt", true)?);
    assert!(!reopened.finish("attempt", false)?);
    drop(reopened);

    let mut terminal = Store::open(&path)?;
    assert_eq!(terminal.claim("attempt")?, Claim::Unavailable);
    assert_eq!(stored_state(&path, "attempt")?, "succeeded");
    Ok(())
}

#[test]
fn storage_refuses_conflicting_identity_without_replacing_metadata() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    assert!(
        store.authorize("same", "inert task", "worktree-a", "fake-engine")?,
        "M0_STORAGE_AUTHORIZATION_MISSING"
    );
    for (task, worktree, engine) in [
        ("other task", "worktree-a", "fake-engine"),
        ("inert task", "worktree-b", "fake-engine"),
        ("inert task", "worktree-a", "other-engine"),
    ] {
        assert!(!store.authorize("same", task, worktree, engine)?);
    }
    let inspector = Connection::open(&path)?;
    let actual = inspector.query_row(
        "SELECT task, worktree, engine, state FROM attempts WHERE id = 'same'",
        [],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        },
    )?;
    assert_eq!(
        actual,
        (
            "inert task".to_owned(),
            "worktree-a".to_owned(),
            "fake-engine".to_owned(),
            "ready".to_owned(),
        )
    );
    assert_eq!(store.claim("same")?, Claim::Granted);
    assert!(store.finish("same", false)?);
    assert_eq!(stored_state(&path, "same")?, "failed");
    Ok(())
}

#[test]
fn storage_initializes_versioned_wal_schema() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let _store = Store::open(&path)?;
    let inspector = Connection::open(&path)?;
    let version: i64 = inspector.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    assert_eq!(version, 3, "M0_STORAGE_SCHEMA_VERSION_MISSING");
    let journal: String = inspector.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
    assert_eq!(journal, "wal");
    Ok(())
}

use super::storage::HoldReason;

#[test]
fn storage_persists_the_first_timeout_hold_and_blocks_ordinary_completion() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    assert!(store.authorize("timed", "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim("timed")?, Claim::Granted);
    assert!(
        store.record_hold("timed", HoldReason::WallTimeout)?,
        "M0_DURABLE_HOLD_MISSING"
    );
    assert!(!store.record_hold("timed", HoldReason::Indeterminate)?);
    assert!(!store.finish("timed", true)?);
    drop(store);

    let mut reopened = Store::open(&path)?;
    assert_eq!(reopened.claim("timed")?, Claim::Unavailable);
    assert!(!reopened.finish("timed", false)?);
    assert!(!reopened.record_hold("timed", HoldReason::WallTimeout)?);
    let reader = Connection::open(&path)?;
    let observed = reader.query_row(
        "SELECT attempts.state, o.reason, (SELECT count(*) FROM attempt_observations)
        FROM attempts JOIN attempt_observations AS o ON o.id = attempts.id WHERE attempts.id = 'timed'",
        [],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)),
    )?;
    assert_eq!(
        observed,
        ("claimed".to_owned(), "wall-timeout".to_owned(), 1)
    );
    Ok(())
}

#[test]
fn storage_holds_only_claimed_attempts_and_preserves_an_indeterminate_result() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    assert!(!store.record_hold("unknown", HoldReason::Indeterminate)?);
    assert!(store.authorize("ready", "inert task", "worktree", "fake-engine")?);
    assert!(!store.record_hold("ready", HoldReason::Indeterminate)?);
    assert!(store.authorize("terminal", "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim("terminal")?, Claim::Granted);
    assert!(store.finish("terminal", false)?);
    assert!(!store.record_hold("terminal", HoldReason::Indeterminate)?);
    assert!(store.authorize("uncertain", "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim("uncertain")?, Claim::Granted);
    assert!(
        store.record_hold("uncertain", HoldReason::Indeterminate)?,
        "M0_DURABLE_HOLD_MISSING"
    );
    assert!(!store.record_hold("uncertain", HoldReason::WallTimeout)?);
    drop(store);
    let reader = Connection::open(&path)?;
    let observed = reader.query_row(
        "SELECT id, reason, (SELECT count(*) FROM attempt_observations) FROM attempt_observations",
        [],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        },
    )?;
    assert_eq!(
        observed,
        ("uncertain".to_owned(), "indeterminate".to_owned(), 1)
    );
    Ok(())
}

#[test]
fn storage_migrates_legacy_claims_to_v2_without_reissuing_them() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let legacy = Connection::open(&path)?;
    legacy.execute_batch(
        "CREATE TABLE attempts (
    id TEXT PRIMARY KEY NOT NULL,
    task TEXT NOT NULL,
    worktree TEXT NOT NULL,
    engine TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('ready', 'claimed', 'succeeded', 'failed'))
) STRICT;
        INSERT INTO attempts VALUES ('legacy', 'inert task', 'legacy-tree', 'fake-engine', 'claimed');
        PRAGMA user_version = 1;",
    )?;
    drop(legacy);

    let mut store = Store::open(&path)?;
    let reader = Connection::open(&path)?;
    let version: i64 = reader.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    assert_eq!(version, 3, "M0_SCHEMA_V3_MIGRATION_MISSING");
    assert_eq!(store.claim("legacy")?, Claim::Unavailable);
    let observed = reader.query_row(
        "SELECT state, task, worktree, engine FROM attempts WHERE id = 'legacy'",
        [],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        },
    )?;
    assert_eq!(
        observed,
        (
            "claimed".to_owned(),
            "inert task".to_owned(),
            "legacy-tree".to_owned(),
            "fake-engine".to_owned()
        )
    );
    let observations: i64 =
        reader.query_row("SELECT count(*) FROM attempt_observations", [], |row| {
            row.get(0)
        })?;
    assert_eq!(observations, 0, "migration must not invent an observation");
    Ok(())
}

#[test]
fn storage_does_not_migrate_an_unsupported_version() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let future = Connection::open(&path)?;
    future.pragma_update(None, "user_version", 123)?;
    drop(future);
    assert!(Store::open(&path).is_err());
    let reader = Connection::open(&path)?;
    let version: i64 = reader.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    assert_eq!(version, 123);
    let objects: i64 =
        reader.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?;
    assert_eq!(objects, 0);
    Ok(())
}

#[test]
fn storage_holds_distinct_policy_reasons_and_rejects_judge_atomically() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = Store::open(&path)?;
    for (id, reason) in [
        ("command", HoldReason::CommandTimeout),
        ("idle", HoldReason::InactivityTimeout),
    ] {
        assert!(store.authorize(id, "inert task", "tree", "engine")?);
        assert_eq!(store.claim(id)?, Claim::Granted);
        assert!(store.record_hold(id, reason)?);
        assert!(!store.finish(id, true)?);
        assert_eq!(stored_state(&path, id)?, "claimed");
    }
    assert!(store.authorize("judge", "inert task", "tree", "engine")?);
    assert!(store.reject_judge("judge").is_err());
    assert_eq!(store.claim("judge")?, Claim::Granted);
    store.reject_judge("judge")?;
    assert_eq!(stored_state(&path, "judge")?, "failed");
    assert!(store.reject_judge("judge").is_err());
    assert!(!store.finish("judge", true)?);
    let connection = Connection::open(&path)?;
    for (id, reason) in [
        ("command", "command-timeout"),
        ("idle", "inactivity-timeout"),
        ("judge", "judge-rejection"),
    ] {
        let observed: String = connection.query_row(
            "SELECT reason FROM attempt_observations WHERE id=?1",
            [id],
            |row| row.get(0),
        )?;
        assert_eq!(observed, reason);
    }
    Ok(())
}

#[test]
fn storage_preserves_existing_v2_observations_and_never_reissues_the_claim() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let original = Connection::open(&path)?;
    original.execute_batch(
        "CREATE TABLE attempts (
    id TEXT PRIMARY KEY NOT NULL,
    task TEXT NOT NULL,
    worktree TEXT NOT NULL,
    engine TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('ready', 'claimed', 'succeeded', 'failed'))
) STRICT;
CREATE TABLE attempt_observations (
    id TEXT PRIMARY KEY NOT NULL REFERENCES attempts(id),
    reason TEXT NOT NULL CHECK (reason IN ('wall-timeout', 'indeterminate'))
) STRICT;
INSERT INTO attempts VALUES ('prior','task','tree','engine','claimed');
INSERT INTO attempt_observations VALUES ('prior','wall-timeout');
PRAGMA user_version=2;",
    )?;
    drop(original);
    let mut store = Store::open(&path)?;
    assert_eq!(store.claim("prior")?, Claim::Unavailable);
    assert!(!store.finish("prior", true)?);
    assert!(!store.record_hold("prior", HoldReason::InactivityTimeout)?);
    let reader = Connection::open(&path)?;
    let reason: String = reader.query_row(
        "SELECT reason FROM attempt_observations WHERE id='prior'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(reason, "wall-timeout");
    Ok(())
}
