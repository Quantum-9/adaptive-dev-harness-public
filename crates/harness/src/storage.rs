use std::path::Path;

use rusqlite::{Connection, Error, Result, Transaction, TransactionBehavior, params};

const SCHEMA: &str = "CREATE TABLE attempts (
    id TEXT PRIMARY KEY NOT NULL,
    task TEXT NOT NULL,
    worktree TEXT NOT NULL,
    engine TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('ready', 'claimed', 'succeeded', 'failed'))
) STRICT";

const OBSERVATIONS_SCHEMA: &str = "CREATE TABLE attempt_observations (
    id TEXT PRIMARY KEY NOT NULL REFERENCES attempts(id),
    reason TEXT NOT NULL CHECK (reason IN ('wall-timeout', 'indeterminate'))
) STRICT";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    Granted,
    Unavailable,
}

#[derive(Clone, Copy)]
pub(crate) enum HoldReason {
    #[cfg(test)]
    CommandTimeout,
    #[cfg(test)]
    InactivityTimeout,
    WallTimeout,
    Indeterminate,
}

impl HoldReason {
    fn as_str(self) -> &'static str {
        match self {
            #[cfg(test)]
            Self::CommandTimeout => "command-timeout",
            #[cfg(test)]
            Self::InactivityTimeout => "inactivity-timeout",
            Self::WallTimeout => "wall-timeout",
            Self::Indeterminate => "indeterminate",
        }
    }
}

pub(crate) struct Store {
    connection: Connection,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        Self::configure(Connection::open(path)?)
    }

    #[cfg(windows)]
    pub(crate) fn open_existing(path: &Path) -> Result<Self> {
        Self::configure(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?)
    }

    fn configure(mut connection: Connection) -> Result<Self> {
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        migrate(&mut connection)?;
        let mode: String =
            connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        let durability: i64 =
            connection.pragma_query_value(None, "synchronous", |row| row.get(0))?;
        if mode != "wal" || durability != 2 {
            return Err(Error::InvalidQuery);
        }
        Ok(Self { connection })
    }

    pub(crate) fn authorize(
        &mut self,
        attempt: &str,
        task: &str,
        worktree: &str,
        engine: &str,
    ) -> Result<bool> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = transaction.execute(
            "INSERT INTO attempts (id, task, worktree, engine, state)
             VALUES (?1, ?2, ?3, ?4, 'ready') ON CONFLICT(id) DO NOTHING",
            params![attempt, task, worktree, engine],
        )?;
        transaction.commit()?;
        Ok(changed == 1)
    }

    pub(crate) fn claim(&mut self, attempt: &str) -> Result<Claim> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = transaction.execute(
            "UPDATE attempts SET state = 'claimed' WHERE id = ?1 AND state = 'ready'",
            [attempt],
        )?;
        transaction.commit()?;
        Ok(if changed == 1 {
            Claim::Granted
        } else {
            Claim::Unavailable
        })
    }

    pub(crate) fn record_hold(&mut self, attempt: &str, reason: HoldReason) -> Result<bool> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = transaction.execute(
            "INSERT INTO attempt_observations (id, reason)
             SELECT id, ?2 FROM attempts WHERE id = ?1 AND state = 'claimed'
             ON CONFLICT(id) DO NOTHING",
            params![attempt, reason.as_str()],
        )?;
        transaction.commit()?;
        Ok(changed == 1)
    }

    #[cfg(test)]
    pub(crate) fn reject_judge(&mut self, attempt: &str) -> Result<()> {
        let _ = (self, attempt);
        Err(Error::InvalidQuery)
    }

    pub(crate) fn finish(&mut self, attempt: &str, good: bool) -> Result<bool> {
        let state = if good { "succeeded" } else { "failed" };
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = transaction.execute(
            "UPDATE attempts SET state = ?2 WHERE id = ?1 AND state = 'claimed'
             AND NOT EXISTS (SELECT 1 FROM attempt_observations WHERE id = ?1)",
            params![attempt, state],
        )?;
        transaction.commit()?;
        Ok(changed == 1)
    }
}

fn migrate(connection: &mut Connection) -> Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let objects: i64 = transaction.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
        [],
        |row| row.get(0),
    )?;
    match (version, objects) {
        (0, 0) => transaction.execute_batch(SCHEMA)?,
        (1, 1) => require_schema(&transaction, "attempts", SCHEMA)?,
        (2, 2) => {
            require_schema(&transaction, "attempts", SCHEMA)?;
            require_schema(&transaction, "attempt_observations", OBSERVATIONS_SCHEMA)?;
            return transaction.commit();
        }
        _ => return Err(Error::InvalidQuery),
    }
    transaction.execute_batch(OBSERVATIONS_SCHEMA)?;
    transaction.pragma_update(None, "user_version", 2)?;
    transaction.commit()
}

fn require_schema(transaction: &Transaction<'_>, table: &str, expected: &str) -> Result<()> {
    let actual: String = transaction.query_row(
        "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1",
        [table],
        |row| row.get(0),
    )?;
    if actual != expected {
        return Err(Error::InvalidQuery);
    }
    Ok(())
}
