use crate::lifecycle::{self, Lifecycle};
use crate::reservation::Reservation;
use crate::storage::HoldReason;
use crate::timeout_policy::Deadline;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
pub(super) use harness_os::LinuxProcess as Process;
#[cfg(windows)]
pub(super) use harness_os::WindowsJob as Process;

const POLL: Duration = Duration::from_millis(5);
const EVIDENCE: Duration = Duration::from_secs(3);
const CLEANUP: Duration = Duration::from_secs(3);

pub(super) struct State {
    pub(super) wall: (Instant, Deadline),
    pub(super) limit: (Instant, Deadline),
    pub(super) family: Option<Family>,
    pub(super) launching: bool,
    pub(super) claim: Option<Arc<Reservation>>,
    pub(super) decision: Option<Instant>,
    expired: Option<Deadline>,
}

impl State {
    pub(super) fn new(end: Instant) -> Self {
        let wall = (end, Deadline::Wall);
        Self {
            wall,
            limit: wall,
            family: None,
            launching: false,
            claim: None,
            decision: None,
            expired: None,
        }
    }

    pub(super) fn remaining(&mut self, now: Instant) -> io::Result<Duration> {
        if self.decision.is_some() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if now >= self.limit.0 {
            self.expired.get_or_insert(self.limit.1);
        }
        if let Some(reason) = self.expired {
            return Err(lifecycle::expired(reason));
        }
        Ok(self.limit.0.duration_since(now))
    }

    fn allowance(&mut self) -> Duration {
        if let Some(decision) = self.decision {
            EVIDENCE.saturating_sub(decision.elapsed())
        } else {
            self.remaining(Instant::now()).unwrap_or_default()
        }
    }
}

pub(super) struct Family {
    pub(super) child: Arc<Process>,
    pub(super) stop: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    pub(super) domain: Option<PathBuf>,
}

impl Family {
    fn quiet(&self) -> io::Result<bool> {
        #[cfg(windows)]
        return Ok(self.child.active()? == 0);
        #[cfg(target_os = "linux")]
        {
            if !self.child.exited()? || crate::linux_launch::live_group(self.child.group_id()?)? {
                return Ok(false);
            }
            if let Some(domain) = &self.domain {
                return crate::linux_grade::domain_active(domain).map(|live| !live);
            }
            Ok(true)
        }
    }

    fn shutdown(mut self, grace: Duration) -> io::Result<()> {
        if let Some(marker) = self.stop.take() {
            thread::Builder::new().spawn(move || crate::fixture_stream::request_stop(&marker))?;
        }
        let child = Arc::clone(&self.child);
        let (tx, rx) = mpsc::channel();
        thread::Builder::new().spawn(move || {
            loop {
                if self.quiet().unwrap_or(false) {
                    drop(self);
                    return tx.send(());
                }
                thread::sleep(POLL);
            }
        })?;
        if rx.recv_timeout(grace).is_err() {
            let termination = child.terminate();
            if rx.recv_timeout(CLEANUP).is_err() {
                termination?;
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        #[cfg(target_os = "linux")]
        {
            let start = Instant::now();
            while Arc::strong_count(&child) > 1 && start.elapsed() < Duration::from_millis(100) {
                thread::sleep(POLL);
            }
            if let Some(process) = Arc::into_inner(child) {
                process.reap()?;
            }
        }
        Ok(())
    }
}

pub(super) fn run(task: std::ffi::OsString) -> io::Result<bool> {
    let run = Lifecycle::begin()?;
    let worker = run.clone();
    let (send, receive) = mpsc::channel();
    thread::Builder::new().spawn(move || send.send(crate::controller::execute(&task, &worker)))?;
    let result = loop {
        let wait = run.state().allowance();
        if wait.is_zero() {
            break Err(io::ErrorKind::TimedOut.into());
        }
        match receive.recv_timeout(wait.min(POLL)) {
            Ok(result) => break result,
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break Err(io::ErrorKind::BrokenPipe.into());
            }
        }
    };
    let (claim, reason, success) = {
        let mut state = run.state();
        let allowed = !state.allowance().is_zero();
        let reason = match state
            .expired
            .or_else(|| result.as_ref().err().and_then(lifecycle::reason))
        {
            Some(Deadline::Wall) => HoldReason::WallTimeout,
            Some(Deadline::Command) => HoldReason::CommandTimeout,
            Some(Deadline::Inactivity) => HoldReason::InactivityTimeout,
            None => HoldReason::Indeterminate,
        };
        let success = allowed && state.decision.is_some() && matches!(result, Ok(true));
        (state.claim.take(), reason, success)
    };
    let grace = run.policy.grace;
    let wait = if run.state().decision.is_some() {
        EVIDENCE
    } else {
        grace + CLEANUP + EVIDENCE
    };
    let (tx, rx) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        let outcome = cleanup(&run, claim, reason, success);
        tx.send(outcome)
    })?;
    rx.recv_timeout(wait).map_err(io::Error::other)?
}

fn cleanup(
    run: &Lifecycle,
    claim: Option<Arc<Reservation>>,
    reason: HoldReason,
    success: bool,
) -> io::Result<bool> {
    let start = Instant::now();
    while run.state().launching {
        if start.elapsed() >= CLEANUP {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(POLL);
    }
    let family = run.state().family.take();
    if let Some(family) = family {
        family.shutdown(run.policy.grace)?;
    }
    if !success && let Some(reservation) = claim {
        reservation.recover(reason)?;
    }
    Ok(success)
}
