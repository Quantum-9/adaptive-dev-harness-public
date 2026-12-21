use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, Error, Result, TransactionBehavior, params};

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

const POLICY_OBSERVATIONS_SCHEMA: &str = "CREATE TABLE attempt_observations (
    id TEXT PRIMARY KEY NOT NULL REFERENCES attempts(id),
    reason TEXT NOT NULL CHECK (reason IN ('wall-timeout', 'indeterminate', 'command-timeout', 'inactivity-timeout', 'judge-rejection'))
) STRICT";

const EPOCH: &str = "CREATE TABLE run_epoch (
    slot INTEGER PRIMARY KEY CHECK (slot = 1),
    epoch TEXT NOT NULL UNIQUE,
    deadline_ns INTEGER NOT NULL CHECK (deadline_ns > 0)
) STRICT";
const PROPOSALS: &str = "CREATE TABLE attempt_proposals (
    id TEXT PRIMARY KEY NOT NULL REFERENCES attempts(id),
    epoch TEXT NOT NULL REFERENCES run_epoch(epoch),
    commit_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    result TEXT NOT NULL CHECK (result = 'accepted'),
    UNIQUE(epoch, id, commit_id)
) STRICT";
const ATTESTATIONS: &str = "CREATE TABLE attempt_attestations (
    id TEXT PRIMARY KEY NOT NULL,
    epoch TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    confirmed_ns INTEGER NOT NULL CHECK (confirmed_ns >= 0),
    deadline_ns INTEGER NOT NULL CHECK (confirmed_ns < deadline_ns),
    FOREIGN KEY(epoch, id, commit_id) REFERENCES attempt_proposals(epoch, id, commit_id)
) STRICT";

pub(crate) struct Proposal {
    commit_id: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    Granted,
    Unavailable,
}

#[derive(Clone, Copy)]
pub(crate) enum HoldReason {
    WallTimeout,
    Indeterminate,
    CommandTimeout,
    InactivityTimeout,
}

impl HoldReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::WallTimeout => "wall-timeout",
            Self::Indeterminate => "indeterminate",
            Self::CommandTimeout => "command-timeout",
            Self::InactivityTimeout => "inactivity-timeout",
        }
    }
}

pub(crate) struct Store {
    connection: Connection,
    wall: Option<Instant>,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        Self::configure(Connection::open(path)?)
    }

    pub(crate) fn open_existing(path: &Path, epoch: &str) -> Result<Self> {
        use rusqlite::OpenFlags;
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        connection.busy_timeout(Duration::from_secs(2))?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        let mode: String = connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        let durability: i64 =
            connection.pragma_query_value(None, "synchronous", |row| row.get(0))?;
        if mode != "wal" || durability != 2 {
            return Err(Error::InvalidQuery);
        }
        match shape(&connection)? {
            (3, 2) => verify_base(&connection)?,
            (4, 5) => {
                verify_extended(&connection)?;
                connection.query_row("SELECT 1 FROM run_epoch WHERE epoch=?1", [epoch], |_| {
                    Ok(())
                })?;
            }
            _ => return Err(Error::InvalidQuery),
        }
        Ok(Self {
            connection,
            wall: None,
        })
    }

    fn operation(&mut self) -> Result<rusqlite::Transaction<'_>> {
        if let Some(wall) = self.wall {
            let left = wall
                .checked_duration_since(Instant::now())
                .ok_or(Error::InvalidQuery)?;
            self.connection
                .busy_timeout(left.saturating_add(Duration::from_millis(1)))?;
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_wall(self.wall)?;
        Ok(tx)
    }

    pub(crate) fn bind(&mut self, epoch: &str, deadline: i64, wall: Instant) -> Result<()> {
        self.wall = Some(wall);
        let wall = self.wall;
        let transaction = self.operation()?;
        for schema in [EPOCH, PROPOSALS, ATTESTATIONS] {
            transaction.execute_batch(schema)?;
        }
        transaction.execute(
            "INSERT INTO run_epoch VALUES (1, ?1, ?2)",
            params![epoch, deadline],
        )?;
        transaction.pragma_update(None, "user_version", 4)?;
        check_wall(wall)?;
        transaction.commit()
    }

    #[inline(never)]
    pub(crate) fn propose(
        &mut self,
        attempt: &str,
        epoch: &str,
        revision: &str,
    ) -> Result<Proposal> {
        let wall = self.wall;
        let transaction = self.operation()?;
        let commit_id = transaction.query_row(
            "INSERT INTO attempt_proposals (id, epoch, commit_id, revision, result)
             SELECT id, ?2, lower(hex(randomblob(16))), ?3, 'accepted'
             FROM attempts WHERE id=?1 AND state='claimed'
             AND NOT EXISTS (SELECT 1 FROM attempt_observations WHERE id=?1)
             RETURNING commit_id",
            params![attempt, epoch, revision],
            |row| row.get(0),
        )?;
        check_wall(wall)?;
        transaction.commit()?;
        Ok(Proposal { commit_id })
    }

    pub(crate) fn attest(
        &mut self,
        proposal: Proposal,
        attempt: &str,
        epoch: &str,
        confirmed: i64,
        deadline: i64,
    ) -> Result<()> {
        self.connection.busy_timeout(Duration::from_secs(2))?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Proposal { commit_id } = proposal;
        let recorded = transaction.execute(
            "INSERT INTO attempt_attestations (id,epoch,commit_id,confirmed_ns,deadline_ns)
             SELECT p.id,p.epoch,p.commit_id,?4,e.deadline_ns FROM attempt_proposals p
             JOIN run_epoch e USING(epoch) WHERE p.id=?1 AND p.epoch=?2 AND p.commit_id=?3 AND e.deadline_ns=?5",
            params![attempt,epoch,commit_id,confirmed,deadline])?;
        if recorded != 1
            || transaction.execute(
                "UPDATE attempts SET state='succeeded' WHERE id=?1 AND state='claimed'
             AND NOT EXISTS (SELECT 1 FROM attempt_observations WHERE id=?1)",
                [attempt],
            )? != 1
        {
            return Err(Error::InvalidQuery);
        }
        transaction.commit()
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
        Ok(Self {
            connection,
            wall: None,
        })
    }

    pub(crate) fn authorize(
        &mut self,
        attempt: &str,
        task: &str,
        worktree: &str,
        engine: &str,
    ) -> Result<bool> {
        let wall = self.wall;
        let transaction = self.operation()?;
        let changed = transaction.execute(
            "INSERT INTO attempts (id, task, worktree, engine, state)
             VALUES (?1, ?2, ?3, ?4, 'ready') ON CONFLICT(id) DO NOTHING",
            params![attempt, task, worktree, engine],
        )?;
        check_wall(wall)?;
        transaction.commit()?;
        Ok(changed == 1)
    }

    pub(crate) fn claim(&mut self, attempt: &str) -> Result<Claim> {
        let wall = self.wall;
        let transaction = self.operation()?;
        let changed = transaction.execute(
            "UPDATE attempts SET state = 'claimed' WHERE id = ?1 AND state = 'ready'",
            [attempt],
        )?;
        check_wall(wall)?;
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
        if shape(&transaction)? == (4, 5) {
            transaction.execute(
                "UPDATE attempts SET state='claimed' WHERE id=?1 AND state='succeeded'
                AND (EXISTS (SELECT 1 FROM attempt_observations WHERE id=?1)
                OR NOT EXISTS (
                    SELECT 1 FROM attempt_attestations a
                    JOIN attempt_proposals p USING(epoch,id,commit_id)
                    JOIN run_epoch e USING(epoch,deadline_ns)
                    WHERE a.id=?1 AND a.confirmed_ns>=0 AND a.confirmed_ns<e.deadline_ns
                    AND p.result='accepted'))",
                [attempt],
            )?;
        }
        let changed = transaction.execute(
            "INSERT INTO attempt_observations (id, reason)
             SELECT id, ?2 FROM attempts WHERE id = ?1 AND state = 'claimed'
             ON CONFLICT(id) DO NOTHING",
            params![attempt, reason.as_str()],
        )?;
        transaction.commit()?;
        Ok(changed == 1)
    }

    pub(crate) fn reject_judge(&mut self, attempt: &str) -> Result<()> {
        let wall = self.wall;
        let transaction = self.operation()?;
        let recorded = transaction.execute(
            "INSERT INTO attempt_observations (id, reason)
             SELECT id, 'judge-rejection' FROM attempts WHERE id = ?1 AND state = 'claimed'
             ON CONFLICT(id) DO NOTHING",
            [attempt],
        )?;
        if recorded != 1
            || transaction.execute(
                "UPDATE attempts SET state = 'failed' WHERE id = ?1 AND state = 'claimed'",
                [attempt],
            )? != 1
        {
            return Err(Error::InvalidQuery);
        }
        check_wall(wall)?;
        transaction.commit()
    }

    pub(crate) fn finish(&mut self, attempt: &str, good: bool) -> Result<bool> {
        if good && shape(&self.connection)? != (3, 2) {
            return Err(Error::InvalidQuery);
        }
        let state = if good { "succeeded" } else { "failed" };
        let wall = self.wall;
        let transaction = self.operation()?;
        let changed = transaction.execute(
            "UPDATE attempts SET state = ?2 WHERE id = ?1 AND state = 'claimed'
             AND NOT EXISTS (SELECT 1 FROM attempt_observations WHERE id = ?1)",
            params![attempt, state],
        )?;
        check_wall(wall)?;
        transaction.commit()?;
        Ok(changed == 1)
    }
}

fn check_wall(wall: Option<Instant>) -> Result<()> {
    if wall.is_some_and(|end| Instant::now() >= end) {
        return Err(Error::InvalidQuery);
    }
    Ok(())
}

fn migrate(connection: &mut Connection) -> Result<()> {
    let migration = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (version, objects) = shape(&migration)?;
    match (version, objects) {
        (0, 0) => migration.execute_batch(SCHEMA)?,
        (1, 1) => require_schema(&migration, "attempts", SCHEMA)?,
        (2, 2) => {
            require_schema(&migration, "attempts", SCHEMA)?;
            require_schema(&migration, "attempt_observations", OBSERVATIONS_SCHEMA)?;
            migration
                .execute_batch("ALTER TABLE attempt_observations RENAME TO old_observations")?;
        }
        (3, 2) => {
            verify_base(&migration)?;
            return migration.commit();
        }
        (4, 5) => {
            verify_extended(&migration)?;
            return migration.commit();
        }
        _ => return Err(Error::InvalidQuery),
    }
    migration.execute_batch(POLICY_OBSERVATIONS_SCHEMA)?;
    if version == 2 {
        migration.execute_batch(
            "INSERT INTO attempt_observations SELECT id, reason FROM old_observations;
            DROP TABLE old_observations;",
        )?;
    }
    migration.pragma_update(None, "user_version", 3)?;
    migration.commit()
}

fn shape(connection: &Connection) -> Result<(i64, i64)> {
    let version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let objects = connection.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
        [],
        |row| row.get(0),
    )?;
    Ok((version, objects))
}

fn verify_base(connection: &Connection) -> Result<()> {
    require_schema(connection, "attempts", SCHEMA)?;
    require_schema(
        connection,
        "attempt_observations",
        POLICY_OBSERVATIONS_SCHEMA,
    )
}

fn verify_extended(connection: &Connection) -> Result<()> {
    verify_base(connection)?;
    require_schema(connection, "run_epoch", EPOCH)?;
    require_schema(connection, "attempt_proposals", PROPOSALS)?;
    require_schema(connection, "attempt_attestations", ATTESTATIONS)
}

fn require_schema(transaction: &Connection, table: &str, expected: &str) -> Result<()> {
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
