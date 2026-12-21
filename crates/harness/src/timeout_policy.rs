use std::io;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Deadline {
    Command,
    Inactivity,
    Wall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Started,
    Finished,
    Activity,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Policy;

impl Policy {
    pub(super) fn parse(input: &str) -> io::Result<Self> {
        input.parse()
    }
}

impl std::str::FromStr for Policy {
    type Err = io::Error;

    fn from_str(_input: &str) -> io::Result<Self> {
        Ok(Self)
    }
}

pub(super) struct Budget {
    last_poll: Option<Duration>,
    deadlines: [(Deadline, Option<Duration>); 3],
}

impl Budget {
    pub(super) fn new(_policy: Policy) -> Self {
        Self {
            last_poll: None,
            deadlines: [
                (Deadline::Command, None),
                (Deadline::Inactivity, None),
                (Deadline::Wall, None),
            ],
        }
    }

    pub(super) fn poll(&mut self, now: Duration) -> io::Result<Option<Deadline>> {
        if self.last_poll.is_some_and(|last| now < last) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "poll time moved backwards",
            ));
        }
        self.last_poll = Some(now);
        Ok(self
            .deadlines
            .iter()
            .find_map(|&(kind, at)| at.is_some_and(|deadline| now >= deadline).then_some(kind)))
    }

    pub(super) fn event(&mut self, _event: Event, now: Duration) -> io::Result<Option<Deadline>> {
        self.poll(now)
    }
}

#[path = "timeout_policy_tests.rs"]
mod tests;
