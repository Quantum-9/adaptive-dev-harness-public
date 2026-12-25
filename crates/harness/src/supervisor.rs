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

pub(crate) type Helper = Box<dyn FnOnce() + Send>;
pub(crate) type StartHelper = fn(Helper) -> io::Result<()>;

pub(crate) fn start_helper(helper: Helper) -> io::Result<()> {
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

pub(crate) trait Contained: Send + Sync {
    fn quiet(&self) -> io::Result<bool>;
    fn terminate(&self) -> io::Result<()>;
    fn ask(&self) -> io::Result<()> {
        Ok(())
    }
    fn marker(&self) -> Option<PathBuf> {
        None
    }
    #[cfg(target_os = "linux")]
    fn release(self: Arc<Self>) -> io::Result<()>;
    #[cfg(not(target_os = "linux"))]
    fn release(self: Arc<Self>) -> io::Result<()> {
        drop(self);
        Ok(())
    }
}

#[cfg(windows)]
impl Contained for Process {
    fn quiet(&self) -> io::Result<bool> {
        Ok(self.active()? == 0)
    }

    fn terminate(&self) -> io::Result<()> {
        Self::terminate(self)
    }
}

#[cfg(target_os = "linux")]
impl Contained for Process {
    fn quiet(&self) -> io::Result<bool> {
        Ok(self.exited()? && !crate::process_group::live(self.group_id()?)?)
    }

    fn terminate(&self) -> io::Result<()> {
        Self::terminate(self)
    }

    fn release(self: Arc<Self>) -> io::Result<()> {
        Arc::into_inner(self).map_or(Ok(()), |process| process.reap().map(drop))
    }
}

pub(crate) struct Family {
    pub(super) child: Arc<dyn Contained>,
    pub(super) stop: Option<PathBuf>,
}

impl Family {
    pub(crate) fn new(child: Arc<dyn Contained>, stop: Option<PathBuf>) -> Self {
        Self { child, stop }
    }

    fn ask(&mut self, start: StartHelper) -> io::Result<()> {
        drop(self.child.ask());
        self.stop.take().map_or(Ok(()), |marker| {
            start(Box::new(move || {
                drop(crate::fixture_stream::request_stop(&marker));
            }))
        })
    }

    fn settles(&self, within: Duration) -> bool {
        let began = Instant::now();
        while !self.child.quiet().unwrap_or(false) {
            if began.elapsed() >= within {
                return false;
            }
            thread::sleep(POLL);
        }
        true
    }

    pub(crate) fn shutdown(mut self, grace: Duration, start: StartHelper) -> io::Result<()> {
        let asked = self.ask(start);
        if !self.settles(grace) {
            let termination = self.child.terminate();
            if !self.settles(CLEANUP) {
                termination?;
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        #[cfg(target_os = "linux")]
        {
            let began = Instant::now();
            while Arc::strong_count(&self.child) > 1 && began.elapsed() < Duration::from_millis(100)
            {
                thread::sleep(POLL);
            }
            self.child.release()?;
        }
        asked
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

fn run_with(worker: Lifecycle, task: std::ffi::OsString, start: StartHelper) -> io::Result<bool> {
    let run = worker.clone();
    let (send, receive) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let shutdown = run.policy.grace + CLEANUP + EVIDENCE;
    let started = start(Box::new(move || {
        let result = crate::controller::execute(&task, &worker);
        if !matches!(result, Ok(true)) {
            worker.state().failed(result.as_ref().err());
        }
        let delivery = send.send(result);
        let _release = released.recv_timeout(shutdown);
        drop(delivery);
    }));
    let result = supervise(&run, &receive);
    let pending_writer_completion = result.is_none().then_some(receive);
    let (claim, reason, success, expired) = {
        let mut state = run.state();
        let now = state.now();
        let allowed = !state.allowance(now).is_zero();
        let reason = if let Some(Decision::Expired(limit)) = state.failure {
            timeout(limit)
        } else {
            HoldReason::Indeterminate
        };
        let expired = matches!(state.failure, Some(Decision::Expired(_)));
        let success = allowed && state.decision.is_some() && matches!(result, Some(Ok(true)));
        (state.claim.take(), reason, success, expired)
    };
    #[cfg(target_os = "linux")]
    let refusal = result
        .and_then(Result::err)
        .filter(|error| !expired && crate::sandbox::refused(error));
    #[cfg(not(target_os = "linux"))]
    drop((result, expired));
    let outcome = cleanup(
        &run,
        claim,
        reason,
        success,
        pending_writer_completion,
        start,
    );
    drop(release);
    started?;
    #[cfg(target_os = "linux")]
    if let Some(refusal) = refusal {
        return Err(refusal);
    }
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
    let mut asked = Ok(());
    if let Some(mut family) = family {
        asked = family.ask(start);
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
    asked.map(|()| success)
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
