use super::{Clock, Deadline, Decision, HoldReason, Lifecycle};
use crate::controller::ATTEMPT;
use crate::storage::{Claim, Store};
use crate::timeout_policy::{Policy, earliest};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Event {
    Limit(Deadline, u64),
    EngineExit(u32),
    JudgeRejected,
    Poll,
    WriteReturned,
    Confirm,
}

pub(crate) struct Probe {
    run: Lifecycle,
    command: Option<Instant>,
    inactivity: Option<Instant>,
}

impl Probe {
    pub(crate) fn new(wall_ns: u64) -> Self {
        let start = Instant::now();
        let wall = Duration::from_nanos(wall_ns);
        let policy = Policy {
            command: wall,
            inactivity: wall,
            wall,
            grace: Duration::ZERO,
        };
        let run = Lifecycle::with_policy(start, policy).expect("representable wall");
        run.state().clock = Clock::Controlled(start);
        Self {
            run,
            command: None,
            inactivity: None,
        }
    }

    fn advance(&self, elapsed_ns: u64) {
        let mut state = self.run.state();
        let now = self.run.started + Duration::from_nanos(elapsed_ns);
        state.clock = Clock::Controlled(now.max(state.now()));
    }

    fn limit(&mut self, kind: Deadline, ns: u64) -> io::Result<()> {
        let mut state = self.run.state();
        let now = state.now();
        state.remaining(now)?;
        let end = self.run.started + Duration::from_nanos(ns);
        match kind {
            Deadline::Wall => state.wall.0 = state.wall.0.min(end),
            Deadline::Command => self.command = Some(end),
            Deadline::Inactivity => self.inactivity = Some(end),
        }
        state.limit = earliest(state.wall.0, self.command, self.inactivity);
        state.remaining(now).map(drop)
    }

    pub(crate) fn step(&mut self, event: Event, elapsed_ns: u64) -> Decision {
        self.advance(elapsed_ns);
        let transition = match event {
            Event::Limit(kind, ns) => self.limit(kind, ns),
            Event::EngineExit(code) => self.run.before_write(Decision::EngineExit(code)),
            Event::JudgeRejected => self.run.before_write(Decision::JudgeRejected),
            Event::Poll => self.run.poll().map(drop),
            Event::WriteReturned => {
                if self.run.write_returned() {
                    self.run.state().failed(None);
                }
                Ok(())
            }
            Event::Confirm => self.run.confirm().map(drop),
        };
        let decision = self.run.state().observed(self.run.started);
        if decision == Decision::Pending {
            transition.expect("pending transition");
        }
        decision
    }
}

pub(crate) fn sqlite_roundtrip(
    path: &Path,
    wall_ns: u64,
    confirmed_ns: u64,
) -> io::Result<Decision> {
    let mut probe = Probe::new(wall_ns);
    let run = &probe.run;
    let deadline = run.deadline_ns()?;
    let mut store = Store::open(path).map_err(io::Error::other)?;
    store.clock = run.state().clock;
    store
        .bind("epoch", deadline, run.wall())
        .map_err(io::Error::other)?;
    if !store
        .authorize(ATTEMPT, "task", "worktree", "engine")
        .map_err(io::Error::other)?
        || store.claim(ATTEMPT).map_err(io::Error::other)? != Claim::Granted
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let proposal = store
        .propose(ATTEMPT, "epoch", "revision")
        .map_err(io::Error::other)?;
    probe.advance(confirmed_ns);
    match run.confirm() {
        Ok(confirmed) => {
            probe.step(Event::Poll, wall_ns.saturating_add(1));
            store
                .attest(proposal, ATTEMPT, "epoch", confirmed, deadline)
                .map_err(io::Error::other)?;
        }
        Err(error) if crate::lifecycle::reason(&error) == Some(Deadline::Wall) => {
            drop(store);
            let mut recovery = Store::open_existing(path, "epoch").map_err(io::Error::other)?;
            if !recovery
                .record_hold(ATTEMPT, HoldReason::WallTimeout)
                .map_err(io::Error::other)?
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Err(error) => return Err(error),
    }
    let state = probe.run.state();
    Ok(state.observed(probe.run.started))
}
