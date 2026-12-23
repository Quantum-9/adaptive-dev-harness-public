use super::{Decision, EVIDENCE, FailureWrite, Lifecycle, POLL, State};
use crate::timeout_policy::Deadline;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

fn directory() -> Option<&'static Path> {
    option_env!("ADH_BUILD_ENGINE_PIN")?;
    option_env!("ADH_M0_BUILD_TEST_TIMEOUT_POLICY")?;
    option_env!("ADH_M0_BUILD_TEST_PROBE").map(Path::new)
}

pub(crate) fn enabled(root: &Path) -> io::Result<bool> {
    let Some(path) = directory() else {
        return Ok(false);
    };
    if !path.is_absolute()
        || !path.symlink_metadata()?.is_dir()
        || path.canonicalize()?.starts_with(root.canonicalize()?)
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let info = path.metadata()?;
        if info.mode() & 0o077 != 0 || info.uid() != root.metadata()?.uid() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(true)
}

fn publish(name: &str, line: &str) -> io::Result<()> {
    let Some(path) = directory() else {
        return Ok(());
    };
    let marker = path.join(name);
    let temporary = path.join(format!("{name}.tmp"));
    if marker.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let mut file = File::create_new(&temporary)?;
    writeln!(file, "{line}")?;
    drop(file);
    fs::rename(temporary, marker)
}

fn pause(path: &Path, name: &str, end: Option<Instant>) -> io::Result<()> {
    if path.join(format!("pause-{name}")).try_exists()? {
        let release = path.join(format!("release-{name}"));
        for _ in 0..EVIDENCE.as_millis() / POLL.as_millis() {
            if end.is_some_and(|deadline| Instant::now() >= deadline) {
                break;
            }
            if release.try_exists()? {
                return Ok(());
            }
            std::thread::sleep(POLL);
        }
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(())
}

impl State {
    pub(super) fn observed(&self, start: Instant) -> Decision {
        if let Some(confirmed) = self.decision {
            let elapsed = confirmed.duration_since(start).as_nanos();
            return Decision::Timely(u64::try_from(elapsed).unwrap_or(u64::MAX));
        }
        self.failure.unwrap_or(Decision::Pending)
    }

    fn line(&self, start: Instant, now: Instant) -> String {
        let elapsed = now.duration_since(start).as_nanos();
        let wall = self.wall.0.duration_since(start).as_nanos();
        format!("{elapsed} {wall} {:?}", self.observed(start))
    }
}

impl Lifecycle {
    pub(crate) fn record_failure(
        &self,
        cause: Decision,
        write: impl FnOnce() -> rusqlite::Result<bool>,
    ) -> io::Result<bool> {
        self.before_write(cause)?;
        if cause == Decision::EngineExit(0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let result = write();
        self.write_returned();
        if !result.map_err(io::Error::other)? {
            return Err(io::Error::other("failure write changed no row"));
        }
        Ok(false)
    }

    pub(super) fn before_write(&self, cause: Decision) -> io::Result<()> {
        let mut state = self.state();
        let now = state.now();
        state.remaining(now)?;
        match cause {
            Decision::EngineExit(0) => return Ok(()),
            Decision::EngineExit(_) | Decision::JudgeRejected => (),
            Decision::Expired(_)
            | Decision::Timely(_)
            | Decision::Pending
            | Decision::Indeterminate => {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        state.failure = Some(cause);
        let failure_write_deadline = now
            .checked_add(EVIDENCE)
            .ok_or(io::ErrorKind::InvalidInput)?;
        state.writing = Some(FailureWrite {
            end: failure_write_deadline,
            delayed_reported: false,
        });
        Ok(())
    }

    pub(crate) fn failure_deadline(&self) -> Option<Instant> {
        self.state().writing.as_ref().map(|write| write.end)
    }

    pub(super) fn write_returned(&self) -> bool {
        let mut state = self.state();
        let now = state.now();
        state.resolve_due(now);
        state.writing.take().is_some()
    }

    pub(super) fn poll(&self) -> io::Result<Duration> {
        let mut state = self.state();
        let now = state.now();
        let wait = state.allowance(now);
        if now >= state.wall.0 && directory().is_some() {
            let name = if let Some(write) = &mut state.writing
                && !write.delayed_reported
            {
                write.delayed_reported = true;
                "write-delayed"
            } else if state.proposal_busy
                && state.failure == Some(Decision::Expired(Deadline::Wall))
            {
                state.proposal_busy = false;
                "wall-expired"
            } else {
                return Ok(wait);
            };
            let line = state.line(self.started, now);
            drop(state);
            publish(name, &line)?;
        }
        Ok(wait)
    }

    pub(crate) fn barrier(&self, name: &str) -> io::Result<()> {
        let Some(path) = directory() else {
            return Ok(());
        };
        if name == "proposal-returned" {
            publish(name, name)?;
            return pause(path, name, None);
        }
        let state = self.state();
        let line = state.line(self.started, state.now());
        let end = state.writing.as_ref().map(|write| write.end);
        drop(state);
        publish(name, &line)?;
        pause(path, name, end)
    }

    pub(crate) fn proposal_wait(&self, busy: bool) -> io::Result<()> {
        let mut state = self.state();
        state.proposal_busy = busy;
        let line = state.line(self.started, state.now());
        drop(state);
        let name = if busy {
            "proposal-busy"
        } else {
            "proposal-acquired"
        };
        publish(name, &line)
    }

    pub(crate) fn proposal_error(&self, busy: bool) -> io::Result<()> {
        let mut state = self.state();
        let now = state.now();
        if std::mem::take(&mut state.proposal_busy)
            && busy
            && now >= state.wall.0
            && state.remaining(now).is_err()
            && state.failure == Some(Decision::Expired(Deadline::Wall))
        {
            let line = state.line(self.started, now);
            drop(state);
            publish("wall-expired", &line)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "observation_tests.rs"]
mod tests;
