use super::{Decision, EVIDENCE, HoldReason, Lifecycle, POLL, State};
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

fn publish(name: &str, line: &str, pause: bool) -> io::Result<()> {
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
    fs::rename(temporary, marker)?;
    if pause && path.join(format!("pause-{name}")).try_exists()? {
        let release = path.join(format!("release-{name}"));
        for _ in 0..EVIDENCE.as_millis() / POLL.as_millis() {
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
        match self.failure {
            None => Decision::Pending,
            Some(HoldReason::WallTimeout) => Decision::Expired(Deadline::Wall),
            Some(HoldReason::CommandTimeout) => Decision::Expired(Deadline::Command),
            Some(HoldReason::InactivityTimeout) => Decision::Expired(Deadline::Inactivity),
            Some(HoldReason::Indeterminate) => Decision::Indeterminate,
        }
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
        write: impl FnOnce() -> rusqlite::Result<()>,
    ) -> io::Result<bool> {
        self.before_write(cause)?;
        let result = write();
        self.write_returned();
        result.map_err(io::Error::other)?;
        Ok(false)
    }

    pub(super) fn before_write(&self, cause: Decision) -> io::Result<()> {
        let mut state = self.state();
        let now = state.now();
        state.remaining(now)?;
        state.writing.get_or_insert(cause);
        Ok(())
    }

    pub(super) fn write_returned(&self) -> bool {
        self.state().writing.take().is_some()
    }

    pub(super) fn poll(&self) -> io::Result<Duration> {
        let mut state = self.state();
        let now = state.now();
        let wait = state.allowance(now);
        if now >= state.wall.0 && directory().is_some() {
            let name = if state.writing.is_some() {
                "write-delayed"
            } else if state.proposal_busy && matches!(state.failure, Some(HoldReason::WallTimeout))
            {
                state.proposal_busy = false;
                "wall-expired"
            } else {
                return Ok(wait);
            };
            let line = state.line(self.started, now);
            drop(state);
            publish(name, &line, false)?;
        }
        Ok(wait)
    }

    pub(crate) fn barrier(&self, name: &str) -> io::Result<()> {
        if directory().is_none() {
            return Ok(());
        }
        if name == "proposal-returned" {
            return publish(name, name, true);
        }
        let state = self.state();
        let line = state.line(self.started, state.now());
        drop(state);
        publish(name, &line, true)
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
        publish(name, &line, false)
    }

    pub(crate) fn proposal_error(&self, busy: bool) -> io::Result<()> {
        let mut state = self.state();
        let now = state.now();
        if std::mem::take(&mut state.proposal_busy)
            && busy
            && now >= state.wall.0
            && state.remaining(now).is_err()
            && matches!(state.failure, Some(HoldReason::WallTimeout))
        {
            let line = state.line(self.started, now);
            drop(state);
            publish("wall-expired", &line, false)?;
        }
        Ok(())
    }
}
