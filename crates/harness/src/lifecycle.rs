use super::timeout_policy::{Deadline, Policy};
use std::fmt;
use std::io;
use std::time::{Duration, Instant};

pub(super) struct Lifecycle {
    started: Instant,
    policy: Policy,
}

impl Lifecycle {
    pub(super) fn begin() -> io::Result<Self> {
        let started = Instant::now();
        Ok(Self {
            started,
            policy: Policy::sealed()?,
        })
    }

    pub(super) fn remaining(&self) -> io::Result<Duration> {
        self.policy
            .wall
            .checked_sub(self.started.elapsed())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| expired(Deadline::Wall))
    }

    pub(super) fn engine_policy(&self) -> io::Result<Policy> {
        Ok(Policy {
            wall: self.remaining()?,
            ..self.policy
        })
    }

    pub(super) fn stage(&self, ceiling: Duration) -> io::Result<Stage<'_>> {
        self.remaining()?;
        Ok(Stage {
            run: self,
            started: Instant::now(),
            cap: self.policy.command.min(ceiling),
        })
    }
}

pub(super) struct Stage<'a> {
    run: &'a Lifecycle,
    started: Instant,
    cap: Duration,
}

impl Stage<'_> {
    pub(super) fn check(&self) -> io::Result<()> {
        let wall = self.run.remaining();
        let command = self.started.elapsed() >= self.cap;
        if command
            && (wall.is_ok()
                || self
                    .started
                    .duration_since(self.run.started)
                    .saturating_add(self.cap)
                    < self.run.policy.wall)
        {
            return Err(expired(Deadline::Command));
        }
        wall.map(drop)
    }

    pub(super) fn grace(&self) -> Duration {
        self.run.policy.grace
    }
}

#[derive(Debug)]
struct Exhausted(Deadline);

impl fmt::Display for Exhausted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Deadline::Wall => formatter.write_str("task wall deadline expired"),
            Deadline::Command => formatter.write_str("owned command deadline expired"),
            Deadline::Inactivity => formatter.write_str("engine inactivity deadline expired"),
        }
    }
}

impl std::error::Error for Exhausted {}

pub(super) fn expired(reason: Deadline) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, Exhausted(reason))
}

pub(super) fn reason(error: &io::Error) -> Option<Deadline> {
    error
        .get_ref()?
        .downcast_ref::<Exhausted>()
        .map(|value| value.0)
}
