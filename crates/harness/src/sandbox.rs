use std::io;
use std::path::Path;
use std::time::Instant;

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;

pub(crate) fn preflight(_sandbox: &Path, _limit: Instant) -> io::Result<()> {
    Err(io::Error::other("not built"))
}
