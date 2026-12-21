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
    assert_eq!(version, 1, "M0_STORAGE_SCHEMA_VERSION_MISSING");
    let journal: String = inspector.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
    assert_eq!(journal, "wal");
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
