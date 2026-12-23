use super::storage::{Claim, Store};
use rusqlite::Connection;
use std::fs::{self, DirBuilder};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(any(windows, target_os = "linux"))]
#[path = "storage_authority_tests.rs"]
mod authority;
#[path = "storage_pairing_tests.rs"]
mod pairing;
#[path = "storage_recovery_tests.rs"]
mod recovery;
#[path = "storage_reopen_tests.rs"]
mod reopen;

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
    assert!(!matches!(store.finish("absent", true), Ok(true)));
    assert!(
        store.authorize("attempt", "inert task", "worktree-a", "fake-engine")?,
        "M0_STORAGE_AUTHORIZATION_MISSING"
    );
    assert_eq!(stored_state(&path, "attempt")?, "ready");
    assert!(!matches!(store.finish("attempt", true), Ok(true)));
    assert_eq!(store.claim("attempt")?, Claim::Granted);
    assert_eq!(stored_state(&path, "attempt")?, "claimed");
    drop(store);

    for _ in 0..2 {
        let mut reopened = Store::open(&path)?;
        assert_eq!(reopened.claim("attempt")?, Claim::Unavailable);
        drop(reopened.finish("attempt", true));
        assert_eq!(
            stored_state(&path, "attempt")?,
            "claimed",
            "rule: an ordinary completion never records success"
        );
    }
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

use std::time::{Duration, Instant};

const V4_EPOCH: &str = "epoch-v4";
const V4_ATTEMPT: &str = "offline-m0";
const V4_REVISION: &str = "seed-revision";
const V4_DEADLINE_NS: i64 = 10_000_000_000;

fn bound_claim(path: &Path) -> Result<Store, Box<dyn std::error::Error>> {
    let wall = Instant::now()
        .checked_add(Duration::from_secs(3600))
        .ok_or("wall bound overflow")?;
    let mut store = Store::open(path)?;
    store.bind(V4_EPOCH, V4_DEADLINE_NS, wall)?;
    assert!(store.authorize(V4_ATTEMPT, "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim(V4_ATTEMPT)?, Claim::Granted);
    Ok(store)
}

fn evidence(path: &Path) -> rusqlite::Result<Vec<String>> {
    let db = Connection::open(path)?;
    let mut rows = Vec::new();
    for table in [
        "sqlite_schema",
        "run_epoch",
        "attempts",
        "attempt_proposals",
        "attempt_attestations",
        "attempt_observations",
    ] {
        let mut statement = db.prepare(&format!("SELECT * FROM {table}"))?;
        let width = statement.column_count();
        let mut cursor = statement.query([])?;
        while let Some(row) = cursor.next()? {
            let values = (0..width)
                .map(|index| row.get_ref(index).map(|value| format!("{value:?}")))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows.push(format!("{table} {values:?}"));
        }
    }
    rows.sort();
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    rows.push(format!("user_version {version}"));
    Ok(rows)
}

#[test]
fn storage_v4_binds_one_durable_epoch_deadline() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    drop(bound_claim(&path)?);
    let reader = Connection::open(&path)?;
    let version: i64 = reader.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    assert_eq!(version, 4, "M0_STORAGE_V4_BINDING_MISSING");
    let journal: String = reader.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
    assert_eq!(journal, "wal");
    let bound = reader.query_row(
        "SELECT epoch, deadline_ns, (SELECT count(*) FROM run_epoch) FROM run_epoch",
        [],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        },
    )?;
    assert_eq!(bound, (V4_EPOCH.to_owned(), V4_DEADLINE_NS, 1));
    assert_eq!(stored_state(&path, V4_ATTEMPT)?, "claimed");
    Ok(())
}

#[test]
fn storage_v4_proposal_keeps_the_claim_and_blocks_ordinary_completion() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = bound_claim(&path)?;
    let _proposal = store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
    assert!(!matches!(store.finish(V4_ATTEMPT, true), Ok(true)));
    assert!(!matches!(store.claim(V4_ATTEMPT), Ok(Claim::Granted)));
    let reader = Connection::open(&path)?;
    let observed = reader.query_row(
        "SELECT a.state, p.epoch, p.revision, p.result,
            (SELECT count(*) FROM attempt_proposals),
            (SELECT count(*) FROM attempt_attestations),
            (SELECT count(*) FROM attempt_observations)
        FROM attempts AS a JOIN attempt_proposals AS p ON p.id = a.id WHERE a.id = ?1",
        [V4_ATTEMPT],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
            ))
        },
    )?;
    assert_eq!(
        observed,
        (
            "claimed".to_owned(),
            V4_EPOCH.to_owned(),
            V4_REVISION.to_owned(),
            "accepted".to_owned(),
            1,
            0,
            0
        )
    );
    Ok(())
}

const V4_PAIRED_ATTESTATION_QUERY: &str =
    "SELECT a.state, t.epoch, t.confirmed_ns, t.deadline_ns, e.deadline_ns, p.revision,
            (SELECT count(*) FROM attempt_proposals),
            (SELECT count(*) FROM attempt_attestations),
            (SELECT count(*) FROM attempt_observations)
        FROM attempts AS a
        JOIN attempt_proposals AS p ON p.id = a.id
        JOIN attempt_attestations AS t
            ON t.id = p.id AND t.epoch = p.epoch AND t.commit_id = p.commit_id
        JOIN run_epoch AS e ON e.epoch = t.epoch
        WHERE a.id = ?1";

#[test]
fn storage_v4_timely_attestation_pairs_with_its_proposal() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = bound_claim(&path)?;
    let proposal = store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
    store.attest(
        proposal,
        V4_ATTEMPT,
        V4_EPOCH,
        V4_DEADLINE_NS - 1,
        V4_DEADLINE_NS,
    )?;
    assert!(!matches!(store.claim(V4_ATTEMPT), Ok(Claim::Granted)));
    assert!(!matches!(store.finish(V4_ATTEMPT, false), Ok(true)));
    drop(store);
    let reader = Connection::open(&path)?;
    let observed = reader.query_row(V4_PAIRED_ATTESTATION_QUERY, [V4_ATTEMPT], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, i64>(6)?,
            row.get::<_, i64>(7)?,
            row.get::<_, i64>(8)?,
        ))
    })?;
    assert_eq!(
        observed,
        (
            "succeeded".to_owned(),
            V4_EPOCH.to_owned(),
            V4_DEADLINE_NS - 1,
            V4_DEADLINE_NS,
            V4_DEADLINE_NS,
            V4_REVISION.to_owned(),
            1,
            1,
            0
        )
    );
    let before = evidence(&path)?;
    let mut recovered = Store::open_existing(&path, V4_EPOCH)?;
    assert!(!matches!(recovered.claim(V4_ATTEMPT), Ok(Claim::Granted)));
    drop(recovered);
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn storage_v4_rejects_attestation_at_or_after_deadline_without_changes() -> TestResult {
    for confirmed in [V4_DEADLINE_NS, V4_DEADLINE_NS + 1] {
        let scratch = Scratch::new()?;
        let path = scratch.db_path();
        let mut store = bound_claim(&path)?;
        let proposal = store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
        let before = evidence(&path)?;
        assert!(
            store
                .attest(proposal, V4_ATTEMPT, V4_EPOCH, confirmed, V4_DEADLINE_NS)
                .is_err(),
            "M0_LATE_ATTESTATION_ACCEPTED at {confirmed}"
        );
        assert_eq!(evidence(&path)?, before);
        assert_eq!(stored_state(&path, V4_ATTEMPT)?, "claimed");
    }
    Ok(())
}

#[test]
fn storage_v4_recovery_refuses_unattested_success_unchanged() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let mut store = bound_claim(&path)?;
    let _proposal = store.propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)?;
    drop(store);
    drop(Store::open_existing(&path, V4_EPOCH)?);
    let tamper = Connection::open(&path)?;
    assert_eq!(
        tamper.execute(
            "UPDATE attempts SET state = 'succeeded' WHERE id = ?1",
            [V4_ATTEMPT]
        )?,
        1
    );
    drop(tamper);
    let before = evidence(&path)?;
    for _ in 0..2 {
        assert!(
            Store::open_existing(&path, V4_EPOCH).is_err(),
            "rule: a success without its attestation is the only reason to refuse this store"
        );
        assert_eq!(
            evidence(&path)?,
            before,
            "M0_INVALID_SUCCESS_RECOVERY_CHANGED"
        );
    }
    Connection::open(&path)?.execute("UPDATE attempts SET state = 'claimed'", [])?;
    drop(Store::open_existing(&path, V4_EPOCH)?);
    Ok(())
}

fn schema(path: &Path) -> rusqlite::Result<(i64, Vec<(String, String)>)> {
    let db = Connection::open(path)?;
    let version = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let tables = db
        .prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'table' ORDER BY name")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((version, tables))
}

fn copy_with_loose_table(source: &Path, copy: &Path, loose: Option<&str>) -> TestResult {
    let (version, tables) = schema(source)?;
    let db = Connection::open(copy)?;
    let journal: String = db.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    assert_eq!(journal, "wal");
    for (name, sql) in &tables {
        let sql = if loose == Some(name) {
            sql.strip_suffix(" STRICT").ok_or("table is not strict")?
        } else {
            sql
        };
        db.execute_batch(sql)?;
        if name == "run_epoch" {
            db.execute(
                "INSERT INTO run_epoch VALUES (1, ?1, ?2)",
                rusqlite::params![V4_EPOCH, V4_DEADLINE_NS],
            )?;
        }
    }
    db.pragma_update(None, "user_version", version)?;
    Ok(())
}

fn assert_loose_tables_refused(source: &Path, scratch: &Scratch, names: &[&str]) -> TestResult {
    let control = scratch.dir.join("control.sqlite3");
    copy_with_loose_table(source, &control, None)?;
    drop(Store::open(&control)?);
    drop(Store::open_existing(&control, V4_EPOCH)?);
    for name in names {
        let copy = scratch.dir.join(format!("loose-{name}.sqlite3"));
        copy_with_loose_table(source, &copy, Some(name))?;
        let before = schema(&copy)?;
        assert!(Store::open(&copy).is_err(), "opened a loose {name}");
        assert!(
            Store::open_existing(&copy, V4_EPOCH).is_err(),
            "recovered from a loose {name}"
        );
        assert_eq!(schema(&copy)?, before);
    }
    Ok(())
}

#[test]
fn storage_v3_refuses_a_table_that_differs_from_its_schema() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    drop(Store::open(&path)?);
    assert_loose_tables_refused(&path, &scratch, &["attempts", "attempt_observations"])
}

#[test]
fn storage_v4_refuses_a_table_that_differs_from_its_schema() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    drop(bound_claim(&path)?);
    let names = [
        "attempts",
        "attempt_observations",
        "run_epoch",
        "attempt_proposals",
        "attempt_attestations",
    ];
    assert_loose_tables_refused(&path, &scratch, &names)
}

#[test]
fn storage_refuses_a_database_that_cannot_keep_a_write_ahead_log() {
    assert!(Store::open(Path::new(":memory:")).is_err());
}

#[test]
fn storage_v4_recovery_refuses_a_database_without_write_ahead_log() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    drop(bound_claim(&path)?);
    drop(Store::open_existing(&path, V4_EPOCH)?);
    let journal: String =
        Connection::open(&path)?.query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))?;
    assert_eq!(journal, "delete");
    let before = evidence(&path)?;
    assert!(Store::open_existing(&path, V4_EPOCH).is_err());
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn storage_recovery_never_creates_a_store_in_an_empty_database() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let journal: String =
        Connection::open(&path)?.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    assert_eq!(journal, "wal");
    assert!(Store::open_existing(&path, V4_EPOCH).is_err());
    assert_eq!(schema(&path)?, (0, Vec::new()));
    Ok(())
}

#[test]
fn storage_v4_recovery_never_authorizes_or_claims() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    let wall = Instant::now()
        .checked_add(Duration::from_secs(3600))
        .ok_or("wall bound overflow")?;
    let mut store = Store::open(&path)?;
    store.bind(V4_EPOCH, V4_DEADLINE_NS, wall)?;
    assert!(store.authorize(V4_ATTEMPT, "inert task", "worktree", "fake-engine")?);
    drop(store);
    let before = evidence(&path)?;
    let mut recovered = Store::open_existing(&path, V4_EPOCH)?;
    assert!(!matches!(recovered.claim(V4_ATTEMPT), Ok(Claim::Granted)));
    assert!(!matches!(
        recovered.authorize("second", "inert task", "worktree", "fake-engine"),
        Ok(true)
    ));
    drop(recovered);
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn storage_v4_recovery_never_proposes_or_finishes_a_claim() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    drop(bound_claim(&path)?);
    let before = evidence(&path)?;
    let mut recovered = Store::open_existing(&path, V4_EPOCH)?;
    assert!(
        recovered
            .propose(V4_ATTEMPT, V4_EPOCH, V4_REVISION)
            .is_err()
    );
    assert!(!matches!(recovered.finish(V4_ATTEMPT, true), Ok(true)));
    assert!(!matches!(recovered.finish(V4_ATTEMPT, false), Ok(true)));
    drop(recovered);
    assert_eq!(evidence(&path)?, before);
    Ok(())
}

#[test]
fn storage_v4_reopen_cannot_bypass_the_attestation() -> TestResult {
    let scratch = Scratch::new()?;
    let path = scratch.db_path();
    drop(bound_claim(&path)?);
    let before = evidence(&path)?;
    let mut reopened = Store::open(&path)?;
    assert!(!matches!(reopened.finish(V4_ATTEMPT, true), Ok(true)));
    drop(reopened);
    assert_eq!(evidence(&path)?, before);
    Ok(())
}
