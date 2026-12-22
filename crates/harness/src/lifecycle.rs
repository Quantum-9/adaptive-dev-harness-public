use super::timeout_policy::{Deadline, Policy};
use crate::reservation::Reservation;
use crate::supervisor::{Family, Process, State};
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) struct Lifecycle {
    pub(super) started: Instant,
    pub(super) policy: Policy,
    state: Arc<Mutex<State>>,
    #[cfg(any(windows, target_os = "macos"))]
    slot: Option<Arc<Reservation>>,
}

impl Lifecycle {
    pub(super) fn begin() -> io::Result<Self> {
        let started = Instant::now();
        Self::with_policy(started, Policy::sealed()?)
    }

    pub(super) fn with_policy(started: Instant, policy: Policy) -> io::Result<Self> {
        let wall = started
            .checked_add(policy.wall)
            .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(Self {
            started,
            #[cfg(any(windows, target_os = "macos"))]
            slot: None,
            policy,
            state: Arc::new(Mutex::new(State::new(wall))),
        })
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(super) fn pinned(&self, reservation: &Arc<Reservation>) -> Self {
        Self {
            slot: Some(Arc::clone(reservation)),
            ..self.clone()
        }
    }

    #[cfg(windows)]
    pub(super) fn epoch_file(&self) -> io::Result<&std::fs::File> {
        let reservation = self.slot.as_ref().ok_or(io::ErrorKind::PermissionDenied)?;
        Ok(&reservation.slot.file)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn marker(&self) -> io::Result<std::process::Stdio> {
        self.slot
            .as_ref()
            .map_or(Ok(std::process::Stdio::null()), |reservation| {
                reservation
                    .marker
                    .try_clone()
                    .map(std::process::Stdio::from)
            })
    }

    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn remaining(&self) -> io::Result<Duration> {
        let mut state = self.state();
        let now = state.now();
        state.remaining(now)
    }

    pub(super) fn claim(&self, reservation: Arc<Reservation>) -> io::Result<()> {
        let mut state = self.state();
        state.remaining(Instant::now())?;
        state.claim = Some(reservation);
        Ok(())
    }

    pub(super) fn wall(&self) -> Instant {
        self.state().wall.0
    }

    pub(super) fn deadline_ns(&self) -> io::Result<i64> {
        i64::try_from(self.policy.wall.as_nanos()).map_err(io::Error::other)
    }

    #[inline(never)]
    pub(super) fn confirm(&self) -> io::Result<i64> {
        let mut state = self.state();
        let now = state.now();
        state.remaining(now)?;
        if state.family.is_some() || state.launching {
            return Err(io::ErrorKind::InvalidData.into());
        }
        state.decision = Some(now);
        i64::try_from(now.duration_since(self.started).as_nanos()).map_err(io::Error::other)
    }

    pub(super) fn launch(
        &self,
        stop: Option<PathBuf>,
        spawn: impl FnOnce(Instant) -> io::Result<Process>,
    ) -> io::Result<Arc<Process>> {
        let deadline = {
            let mut state = self.state();
            state.remaining(Instant::now())?;
            if state.family.is_some() || state.launching {
                return Err(io::ErrorKind::InvalidData.into());
            }
            state.launching = true;
            state.limit.0
        };
        let result = spawn(deadline);
        let mut state = self.state();
        state.launching = false;
        let child = Arc::new(result?);
        state.family = Some(Family {
            child: Arc::clone(&child),
            stop,
            #[cfg(target_os = "linux")]
            domain: None,
        });
        state.remaining(Instant::now())?;
        Ok(child)
    }

    pub(super) fn quiet(&self, child: Arc<Process>) -> io::Result<Process> {
        let mut state = self.state();
        state.remaining(Instant::now())?;
        if !state
            .family
            .as_ref()
            .is_some_and(|f| Arc::ptr_eq(&f.child, &child))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        state.family = None;
        Arc::try_unwrap(child).map_err(|_| io::ErrorKind::InvalidData.into())
    }

    pub(super) fn engine_limit(
        &self,
        clock: Instant,
        budget: &crate::timeout_policy::Budget,
    ) -> io::Result<()> {
        let (after, reason) = budget.next_limit();
        let mut state = self.state();
        state.remaining(Instant::now())?;
        state.limit = state.wall;
        if let Some(end) = clock.checked_add(after)
            && end < state.limit.0
        {
            state.limit = (end, reason);
        }
        state.remaining(Instant::now()).map(drop)
    }

    pub(super) fn engine_done(&self) -> io::Result<()> {
        let mut state = self.state();
        state.remaining(Instant::now())?;
        state.limit = state.wall;
        Ok(())
    }

    pub(super) fn stage(&self, ceiling: Duration) -> io::Result<Stage<'_>> {
        let mut state = self.state();
        let now = Instant::now();
        state.remaining(now)?;
        let previous = state.limit;
        if let Some(end) = now.checked_add(self.policy.command.min(ceiling))
            && end < previous.0
        {
            state.limit = (end, Deadline::Command);
        }
        Ok(Stage {
            run: self,
            previous,
        })
    }
}

pub(super) struct Stage<'a> {
    pub(super) run: &'a Lifecycle,
    previous: (Instant, Deadline),
}

impl Stage<'_> {
    pub(super) fn check(&self) -> io::Result<()> {
        self.run.remaining().map(drop)
    }
}

impl Drop for Stage<'_> {
    fn drop(&mut self) {
        let mut state = self.run.state();
        if state.remaining(Instant::now()).is_ok() {
            state.limit = self.previous;
        }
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
