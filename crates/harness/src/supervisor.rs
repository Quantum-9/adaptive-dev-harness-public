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

type Helper = Box<dyn FnOnce() + Send>;
type StartHelper = fn(Helper) -> io::Result<()>;

fn start_helper(helper: Helper) -> io::Result<()> {
    thread::Builder::new().spawn(helper).map(drop)
}

struct FailureWrite {
    end: Instant,
    delayed_reported: bool,
}

pub(super) struct State {
    pub(super) wall: (Instant, Deadline),
    pub(super) limit: (Instant, Deadline),
    pub(super) family: Option<Family>,
    pub(super) launching: bool,
    pub(super) claim: Option<Arc<Reservation>>,
    pub(super) decision: Option<Instant>,
    failure: Option<Decision>,
    writing: Option<FailureWrite>,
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

    fn resolve_due(&mut self, now: Instant) {
        if self.decision.is_none() && self.failure.is_none() && now >= self.limit.0 {
            self.failure = Some(Decision::Expired(self.limit.1));
        }
    }

    pub(super) fn remaining(&mut self, now: Instant) -> io::Result<Duration> {
        self.resolve_due(now);
        if let Some(Decision::Expired(reason)) = self.failure {
            return Err(lifecycle::expired(reason));
        }
        if self.decision.is_some() || self.failure.is_some() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(self.limit.0.duration_since(now))
    }

    fn failed(&mut self, _error: Option<&io::Error>) {
        if self.remaining(self.now()).is_ok() {
            self.failure = Some(Decision::Indeterminate);
        }
    }

    fn allowance(&mut self, now: Instant) -> Duration {
        if let Some(decision) = self.decision {
            EVIDENCE.saturating_sub(now.duration_since(decision))
        } else if let Some(write) = &self.writing {
            write.end.saturating_duration_since(now)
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

    fn shutdown(mut self, grace: Duration, start: StartHelper) -> io::Result<()> {
        if let Some(marker) = self.stop.take() {
            start(Box::new(move || {
                drop(crate::fixture_stream::request_stop(&marker));
            }))?;
        }
        let child = Arc::clone(&self.child);
        let (tx, rx) = mpsc::channel();
        start(Box::new(move || {
            while !self.quiet().unwrap_or(false) {
                thread::sleep(POLL);
            }
            drop(self);
            let _sent = tx.send(());
        }))?;
        if rx.recv_timeout(grace).is_err() {
            let termination = child.terminate();
            if rx.recv_timeout(CLEANUP).is_err() {
                termination?;
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        #[cfg(target_os = "linux")]
        {
            let began = Instant::now();
            while Arc::strong_count(&child) > 1 && began.elapsed() < Duration::from_millis(100) {
                thread::sleep(POLL);
            }
            if let Some(process) = Arc::into_inner(child) {
                process.reap()?;
            }
        }
        Ok(())
    }
}

fn supervise(
    run: &Lifecycle,
    receive: &mpsc::Receiver<io::Result<bool>>,
) -> Option<io::Result<bool>> {
    loop {
        let wait = run.poll().ok()?;
        if wait.is_zero() {
            return None;
        }
        match receive.recv_timeout(wait.min(POLL)) {
            Ok(result) => return Some(result),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

pub(super) fn run(task: std::ffi::OsString) -> io::Result<bool> {
    run_with(Lifecycle::begin()?, task, start_helper)
}

fn run_with(run: Lifecycle, task: std::ffi::OsString, start: StartHelper) -> io::Result<bool> {
    let worker = run.clone();
    let (send, receive) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let shutdown = run.policy.grace + CLEANUP + EVIDENCE;
    start(Box::new(move || {
        let result = crate::controller::execute(&task, &worker);
        if !matches!(result, Ok(true)) {
            worker.state().failed(result.as_ref().err());
        }
        let delivery = send.send(result);
        let _release = released.recv_timeout(shutdown);
        drop(delivery);
    }))?;
    let result = supervise(&run, &receive);
    let pending_writer_completion = result.is_none().then_some(receive);
    let (claim, reason, success) = {
        let mut state = run.state();
        let now = state.now();
        let allowed = !state.allowance(now).is_zero();
        let reason = if let Some(Decision::Expired(limit)) = state.failure {
            timeout(limit)
        } else {
            HoldReason::Indeterminate
        };
        let success = allowed && state.decision.is_some() && matches!(result, Some(Ok(true)));
        (state.claim.take(), reason, success)
    };
    let wait = if run.state().decision.is_some() {
        EVIDENCE
    } else {
        shutdown
    };
    let (tx, rx) = mpsc::channel();
    start(Box::new(move || {
        let outcome = cleanup(
            &run,
            claim,
            reason,
            success,
            pending_writer_completion,
            start,
        );
        drop(tx.send(outcome));
    }))?;
    let outcome = rx.recv_timeout(wait).map_err(io::Error::other)?;
    drop(release);
    outcome
}

fn cleanup(
    run: &Lifecycle,
    claim: Option<Arc<Reservation>>,
    reason: HoldReason,
    success: bool,
    pending_writer_completion: Option<mpsc::Receiver<io::Result<bool>>>,
    start: StartHelper,
) -> io::Result<bool> {
    let began = Instant::now();
    while run.state().launching {
        if began.elapsed() >= CLEANUP {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(POLL);
    }
    let family = run.state().family.take();
    if let Some(family) = family {
        family.shutdown(run.policy.grace, start)?;
    }
    if !success && let Some(reservation) = claim {
        if let Some(completion) = pending_writer_completion
            && matches!(
                completion.recv_timeout(EVIDENCE),
                Err(mpsc::RecvTimeoutError::Timeout)
            )
        {
            return Err(io::ErrorKind::TimedOut.into());
        }
        reservation.recover(reason)?;
    }
    Ok(success)
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
