#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use crate::{lifecycle::Lifecycle, supervisor::Clock};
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

#[derive(Clone, Copy)]
struct Wall {
    end: Instant,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    clock: Clock,
}

impl Wall {
    fn now(self) -> Instant {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        {
            self.clock.now()
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            Instant::now()
        }
    }
}

enum Access {
    Legacy,
    Bound(Wall),
    Recovery,
}

pub(crate) struct Store {
    connection: Connection,
    access: Access,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    run: Option<Lifecycle>,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    probe_enabled: bool,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(crate) clock: Clock,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        Self::configure(Connection::open(path)?)
    }

    pub(crate) fn open_existing(path: &Path, epoch: &str) -> Result<Self> {
        use rusqlite::OpenFlags;
        let mut connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        connection.busy_timeout(Duration::from_secs(2))?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        flush_drive(&connection)?;
        let mode: String = connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        let durability: i64 =
            connection.pragma_query_value(None, "synchronous", |row| row.get(0))?;
        if mode != "wal" || durability != 2 {
            return Err(Error::InvalidQuery);
        }
        migrate(&mut connection, Some(epoch))?;
        Ok(Self {
            connection,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            run: None,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            probe_enabled: false,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            clock: Clock::System,
            access: Access::Recovery,
        })
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(crate) fn observe(&mut self, run: &Lifecycle, root: &Path) -> std::io::Result<()> {
        self.probe_enabled = crate::supervisor::observation::enabled(root)?;
        self.run = Some(run.clone());
        Ok(())
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn observer(&self) -> Option<&Lifecycle> {
        self.run.as_ref().filter(|_| self.probe_enabled)
    }

    fn wall(&self) -> Result<Option<Wall>> {
        match self.access {
            Access::Legacy => Ok(None),
            Access::Bound(wall) => Ok(Some(wall)),
            Access::Recovery => Err(Error::InvalidQuery),
        }
    }

    fn failure_wall(&self) -> Result<Option<Wall>> {
        let wall = self.wall()?;
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Some(run) = &self.run {
            let mut evidence = wall.ok_or(Error::InvalidQuery)?;
            evidence.end = run.failure_deadline().ok_or(Error::InvalidQuery)?;
            return Ok(Some(evidence));
        }
        Ok(wall)
    }

    fn operation(&mut self, deadline: Option<Wall>) -> Result<rusqlite::Transaction<'_>> {
        if let Some(wall) = deadline {
            let left = wall
                .end
                .checked_duration_since(wall.now())
                .ok_or(Error::InvalidQuery)?;
            self.connection
                .busy_timeout(left.saturating_add(Duration::from_millis(1)))?;
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_wall(deadline)?;
        Ok(tx)
    }

    pub(crate) fn bind(&mut self, epoch: &str, deadline: i64, wall: Instant) -> Result<()> {
        if !matches!(self.access, Access::Legacy) {
            return Err(Error::InvalidQuery);
        }
        self.access = Access::Bound(Wall {
            end: wall,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            clock: self.clock,
        });
        let wall = self.wall()?;
        let transaction = self.operation(wall)?;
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
        let wall = self.wall()?;
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let observer = self.observer().cloned();
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Some(run) = &observer {
            self.connection.busy_timeout(Duration::ZERO)?;
            match self
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)
            {
                Ok(tx) => {
                    return Self::commit_proposal(tx, wall, Some(run), attempt, epoch, revision);
                }
                Err(error)
                    if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) =>
                {
                    run.proposal_wait(true).map_err(probe_error)?;
                }
                Err(error) => return Err(error),
            }
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let transaction = self.operation(wall)?;
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let transaction = match self.operation(wall) {
            Ok(tx) => tx,
            Err(error) => {
                if let Some(run) = &observer {
                    let busy = error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy);
                    run.proposal_error(busy).map_err(probe_error)?;
                }
                return Err(error);
            }
        };
        Self::commit_proposal(
            transaction,
            wall,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            observer.as_ref(),
            attempt,
            epoch,
            revision,
        )
    }

    fn commit_proposal(
        transaction: rusqlite::Transaction<'_>,
        wall: Option<Wall>,
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))] observer: Option<&Lifecycle>,
        attempt: &str,
        epoch: &str,
        revision: &str,
    ) -> Result<Proposal> {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Some(run) = observer {
            run.proposal_wait(false).map_err(probe_error)?;
            check_wall(wall)?;
        }
        let commit_id = transaction.query_row(
            "INSERT INTO attempt_proposals (id, epoch, commit_id, revision, result)
             SELECT id, ?2, lower(hex(randomblob(16))), ?3, 'accepted'
             FROM attempts WHERE id=?1 AND state='claimed'
             AND NOT EXISTS (SELECT 1 FROM attempt_observations WHERE id=?1)
             RETURNING commit_id",
            params![attempt, epoch, revision],
            |row| row.get(0),
        )?;
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Some(run) = observer {
            run.barrier("proposal-commit").map_err(probe_error)?;
        }
        check_wall(wall)?;
        transaction.commit()?;
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Some(run) = observer {
            run.barrier("proposal-returned").map_err(probe_error)?;
        }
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
        if !matches!(self.access, Access::Bound(_)) {
            return Err(Error::InvalidQuery);
        }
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
        flush_drive(&connection)?;
        migrate(&mut connection, None)?;
        let mode: String =
            connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        let durability: i64 =
            connection.pragma_query_value(None, "synchronous", |row| row.get(0))?;
        if mode != "wal" || durability != 2 {
            return Err(Error::InvalidQuery);
        }
        Ok(Self {
            connection,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            run: None,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            probe_enabled: false,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            clock: Clock::System,
            access: Access::Legacy,
        })
    }

    pub(crate) fn authorize(
        &mut self,
        attempt: &str,
        task: &str,
        worktree: &str,
        engine: &str,
    ) -> Result<bool> {
        let wall = self.wall()?;
        let transaction = self.operation(wall)?;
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
        let wall = self.wall()?;
        let transaction = self.operation(wall)?;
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
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Some(run) = self.observer() {
            run.barrier("judge-write").map_err(probe_error)?;
        }
        let wall = self.failure_wall()?;
        let transaction = self.operation(wall)?;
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
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if !good && let Some(run) = self.observer() {
            run.barrier("engine-write").map_err(probe_error)?;
        }
        let wall = if good {
            self.wall()?
        } else {
            self.failure_wall()?
        };
        let transaction = self.operation(wall)?;
        let state = if good {
            if wall.is_some() || shape(&transaction)? != (3, 2) {
                return Err(Error::InvalidQuery);
            }
            verify_base(&transaction)?;
            "succeeded"
        } else {
            "failed"
        };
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

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn probe_error(error: std::io::Error) -> Error {
    Error::ToSqlConversionFailure(Box::new(error))
}

fn check_wall(wall: Option<Wall>) -> Result<()> {
    if wall.is_some_and(|limit| limit.now() >= limit.end) {
        return Err(Error::InvalidQuery);
    }
    Ok(())
}

fn flush_drive(connection: &Connection) -> Result<()> {
    if cfg!(target_os = "macos") {
        for name in ["fullfsync", "checkpoint_fullfsync"] {
            connection.pragma_update(None, name, "ON")?;
            if connection.pragma_query_value(None, name, |row| row.get::<_, i64>(0))? != 1 {
                return Err(Error::InvalidQuery);
            }
        }
    }
    Ok(())
}

fn migrate(connection: &mut Connection, epoch: Option<&str>) -> Result<()> {
    let migration = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (version, objects) = shape(&migration)?;
    match (version, objects) {
        (0, 0) if epoch.is_none() => migration.execute_batch(SCHEMA)?,
        (1, 1) => require_schema(&migration, "attempts", SCHEMA)?,
        (2, 2) => {
            require_schema(&migration, "attempts", SCHEMA)?;
            require_schema(&migration, "attempt_observations", OBSERVATIONS_SCHEMA)?;
        }
        (3, 2) => verify_base(&migration)?,
        (4, 5) => {
            verify_extended(&migration)?;
            if let Some(epoch) = epoch {
                migration.query_row(
                    "SELECT 1 FROM run_epoch e WHERE e.epoch=?1 AND NOT EXISTS (
                     SELECT 1 FROM attempts t WHERE t.state='succeeded' AND (
                        EXISTS (SELECT 1 FROM attempt_observations WHERE id=t.id)
                        OR NOT EXISTS (
                            SELECT 1 FROM attempt_attestations a
                            JOIN attempt_proposals p USING(epoch,id,commit_id)
                            WHERE a.id=t.id AND a.epoch=e.epoch AND a.deadline_ns=e.deadline_ns
                            AND a.confirmed_ns>=0 AND a.confirmed_ns<e.deadline_ns
                            AND p.result='accepted')))",
                    [epoch],
                    |_| Ok(()),
                )?;
            }
            return migration.commit();
        }
        _ => return Err(Error::InvalidQuery),
    }
    if epoch.is_some()
        && migration.query_row(
            "SELECT EXISTS(SELECT 1 FROM attempts WHERE state='succeeded')",
            [],
            |row| row.get::<_, bool>(0),
        )?
    {
        return Err(Error::InvalidQuery);
    }
    if version == 3 {
        return migration.commit();
    }
    if version == 2 {
        migration.execute_batch("ALTER TABLE attempt_observations RENAME TO old_observations")?;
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
