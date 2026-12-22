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

#[path = "observation.rs"]
pub(crate) mod observation;

#[cfg(test)]
#[path = "probe.rs"]
mod probe;
#[cfg(test)]
pub(crate) use probe::{Event, Probe, sqlite_roundtrip};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Decision {
    Pending,
    EngineExit(u32),
    JudgeRejected,
    Expired(Deadline),
    Indeterminate,
    Timely(u64),
}

const POLL: Duration = Duration::from_millis(5);
const EVIDENCE: Duration = Duration::from_secs(3);
const CLEANUP: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
pub(crate) enum Clock {
    System,
    #[cfg(test)]
    Controlled(Instant),
}

impl Clock {
    pub(crate) fn now(self) -> Instant {
        match self {
            Self::System => Instant::now(),
            #[cfg(test)]
            Self::Controlled(now) => now,
        }
    }
}

pub(super) struct State {
    pub(super) wall: (Instant, Deadline),
    pub(super) limit: (Instant, Deadline),
    pub(super) family: Option<Family>,
    pub(super) launching: bool,
    pub(super) claim: Option<Arc<Reservation>>,
    pub(super) decision: Option<Instant>,
    failure: Option<HoldReason>,
    writing: Option<Decision>,
    proposal_busy: bool,
    pub(super) clock: Clock,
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
            failure: None,
            writing: None,
            proposal_busy: false,
            clock: Clock::System,
        }
    }

    pub(super) fn now(&self) -> Instant {
        self.clock.now()
    }

    pub(super) fn remaining(&mut self, now: Instant) -> io::Result<Duration> {
        if self.decision.is_some() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if now >= self.limit.0 {
            self.failure.get_or_insert_with(|| timeout(self.limit.1));
            return Err(lifecycle::expired(self.limit.1));
        }
        if self.failure.is_some() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(self.limit.0.duration_since(now))
    }

    fn failed(&mut self, error: Option<&io::Error>) {
        if self.remaining(self.now()).is_ok() {
            self.failure = Some(
                error
                    .and_then(lifecycle::reason)
                    .map_or(HoldReason::Indeterminate, timeout),
            );
        }
    }

    fn allowance(&mut self, now: Instant) -> Duration {
        if let Some(decision) = self.decision {
            EVIDENCE.saturating_sub(now.duration_since(decision))
        } else {
            self.remaining(now).unwrap_or_default()
        }
    }
}

fn timeout(reason: Deadline) -> HoldReason {
    match reason {
        Deadline::Wall => HoldReason::WallTimeout,
        Deadline::Command => HoldReason::CommandTimeout,
        Deadline::Inactivity => HoldReason::InactivityTimeout,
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
    let (release, released) = mpsc::channel::<()>();
    let shutdown = run.policy.grace + CLEANUP + EVIDENCE;
    thread::Builder::new().spawn(move || {
        let result = crate::controller::execute(&task, &worker);
        if !matches!(result, Ok(true)) {
            worker.state().failed(result.as_ref().err());
        }
        let delivery = send.send(result);
        let _release = released.recv_timeout(shutdown);
        delivery
    })?;
    let result = loop {
        let wait = match run.poll() {
            Ok(wait) => wait,
            Err(error) => break Err(error),
        };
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
        let now = state.now();
        let allowed = !state.allowance(now).is_zero();
        let reason = state.failure.unwrap_or(HoldReason::Indeterminate);
        let success = allowed && state.decision.is_some() && matches!(result, Ok(true));
        (state.claim.take(), reason, success)
    };
    let wait = if run.state().decision.is_some() {
        EVIDENCE
    } else {
        shutdown
    };
    let (tx, rx) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        let outcome = cleanup(&run, claim, reason, success);
        tx.send(outcome)
    })?;
    let outcome = rx.recv_timeout(wait).map_err(io::Error::other)?;
    drop(release);
    outcome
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

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
