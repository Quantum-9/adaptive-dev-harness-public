use crate::reservation::Reservation;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "containment_tests.rs"]
mod tests;

pub(crate) enum Descendants {
    Contained,
    Forbidden,
}

pub(crate) const DESCENDANTS: Descendants = if cfg!(target_os = "macos") {
    Descendants::Forbidden
} else {
    Descendants::Contained
};

pub(crate) struct Request<'a> {
    pub program: &'a Path,
    pub arguments: &'a [OsString],
    pub folder: &'a Path,
    pub stop: &'a Path,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum Ending {
    Exited(u32),
    Killed(i32),
    Stopped,
}

pub(crate) struct Run;

impl Run {
    pub(crate) fn start(
        _request: &Request<'_>,
        _place: Arc<Reservation>,
        _limit: Instant,
    ) -> io::Result<Self> {
        Err(not_built())
    }

    pub(crate) fn ended(&self) -> io::Result<Option<Ending>> {
        let Self = self;
        Err(not_built())
    }

    pub(crate) fn stop(self, _grace: Duration) -> io::Result<Ending> {
        let Self = self;
        Err(not_built())
    }
}

impl Reservation {
    pub(crate) fn open(_folder: &Path) -> io::Result<(Self, bool)> {
        Err(not_built())
    }
}

fn not_built() -> io::Error {
    io::Error::other("not built")
}
