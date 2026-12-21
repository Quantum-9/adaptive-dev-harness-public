use rusqlite::{Connection, Result};
use std::path::Path;

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Claim {
    Granted,
    Unavailable,
}

pub(crate) struct Store(Connection);

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        Connection::open(path).map(Self)
    }

    pub(crate) fn authorize(
        &mut self,
        _attempt: &str,
        _task: &str,
        _worktree: &str,
        _engine: &str,
    ) -> Result<bool> {
        self.0.query_row("SELECT 0", [], |row| row.get(0))
    }

    pub(crate) fn claim(&mut self, _attempt: &str) -> Result<Claim> {
        self.0.query_row("SELECT 0", [], |_| Ok(Claim::Unavailable))
    }

    pub(crate) fn finish(&mut self, _attempt: &str, _good: bool) -> Result<bool> {
        self.0.query_row("SELECT 0", [], |row| row.get(0))
    }
}
