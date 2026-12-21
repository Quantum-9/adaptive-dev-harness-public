use std::path::Path;

use rusqlite::{Connection, Error, Result, TransactionBehavior, params};

const SCHEMA: &str = "CREATE TABLE attempts (
    id TEXT PRIMARY KEY NOT NULL,
    task TEXT NOT NULL,
    worktree TEXT NOT NULL,
    engine TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('ready', 'claimed', 'succeeded', 'failed'))
) STRICT";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    Granted,
    Unavailable,
}

#[cfg(test)]
pub(crate) enum HoldReason {
    WallTimeout,
    Indeterminate,
}

pub(crate) struct Store {
    connection: Connection,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let mut connection = Connection::open(path)?;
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

    #[cfg(test)]
    pub(crate) fn record_hold(&mut self, _attempt: &str, _reason: HoldReason) -> Result<bool> {
        self.connection.query_row("SELECT 0", [], |row| row.get(0))
    }

    pub(crate) fn finish(&mut self, attempt: &str, good: bool) -> Result<bool> {
        let state = if good { "succeeded" } else { "failed" };
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = transaction.execute(
            "UPDATE attempts SET state = ?2 WHERE id = ?1 AND state = 'claimed'",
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
        (0, 0) => {
            transaction.execute_batch(SCHEMA)?;
            transaction.pragma_update(None, "user_version", 1)?;
        }
        (1, 1) => {
            let schema: String = transaction.query_row(
                "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'attempts'",
                [],
                |row| row.get(0),
            )?;
            if schema != SCHEMA {
                return Err(Error::InvalidQuery);
            }
        }
        _ => return Err(Error::InvalidQuery),
    }
    transaction.commit()
}
