use std::io;
use std::time::Duration;

const MAX_MILLIS: u64 = 86_400_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Policy {
    pub(super) command: Duration,
    pub(super) inactivity: Duration,
    pub(super) wall: Duration,
    pub(super) grace: Duration,
}

impl Policy {
    pub(super) fn sealed() -> io::Result<Self> {
        Self::parse(
            option_env!("ADH_M0_BUILD_TEST_TIMEOUT_POLICY")
                .unwrap_or(include_str!("../../../.config/controller-timeouts.conf")),
        )
    }

    pub(super) fn parse(input: &str) -> io::Result<Self> {
        if input.len() > 256 {
            return Err(invalid("timeout policy too large"));
        }
        let (mut command, mut inactivity, mut wall, mut grace) = (None, None, None, None);
        for line in input.lines() {
            let (key, number) = line
                .split_once('=')
                .ok_or_else(|| invalid("malformed timeout policy"))?;
            let slot = match key {
                "command_ms" => &mut command,
                "inactivity_ms" => &mut inactivity,
                "wall_ms" => &mut wall,
                "grace_ms" => &mut grace,
                _ => return Err(invalid("unknown timeout policy setting")),
            };
            let value = number.parse::<u64>().map_err(io::Error::other)?;
            if !number.bytes().all(|byte| byte.is_ascii_digit())
                || !(1..=MAX_MILLIS).contains(&value)
                || slot.replace(Duration::from_millis(value)).is_some()
            {
                return Err(invalid("invalid or duplicate timeout setting"));
            }
        }
        match (command, inactivity, wall, grace) {
            (Some(command), Some(inactivity), Some(wall), Some(grace)) => Ok(Self {
                command,
                inactivity,
                wall,
                grace,
            }),
            _ => Err(invalid("incomplete timeout policy")),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Deadline {
    Command,
    Inactivity,
    Wall,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Event {
    Started,
    Finished,
    Activity,
}

pub(super) fn earliest<T: Copy + Ord>(
    wall: T,
    command: Option<T>,
    inactivity: Option<T>,
) -> (T, Deadline) {
    let mut next = (wall, Deadline::Wall);
    if let Some(limit) = command
        && limit < next.0
    {
        next = (limit, Deadline::Command);
    }
    if let Some(limit) = inactivity
        && limit < next.0
    {
        next = (limit, Deadline::Inactivity);
    }
    next
}

pub(super) struct Budget {
    policy: Policy,
    seen: Duration,
    activity: Duration,
    command: Option<Duration>,
    expired: Option<Deadline>,
}

impl Budget {
    pub(super) fn new(policy: Policy) -> Self {
        Self {
            policy,
            seen: Duration::ZERO,
            activity: Duration::ZERO,
            command: None,
            expired: None,
        }
    }

    pub(super) fn event(
        &mut self,
        event: Event,
        elapsed: Duration,
    ) -> io::Result<Option<Deadline>> {
        if let Some(expired) = self.poll(elapsed)? {
            return Ok(Some(expired));
        }
        match (event, self.command) {
            (Event::Started, None) => self.command = Some(elapsed),
            (Event::Finished, Some(_)) => self.command = None,
            (Event::Activity, _) => {}
            _ => return Err(invalid("unexpected command boundary event")),
        }
        self.activity = elapsed;
        Ok(None)
    }

    pub(super) fn idle(&self) -> bool {
        self.command.is_none()
    }

    pub(super) fn next_limit(&self) -> (Duration, Deadline) {
        earliest(
            self.policy.wall,
            self.command
                .map(|start| start.saturating_add(self.policy.command)),
            Some(self.activity.saturating_add(self.policy.inactivity)),
        )
    }

    pub(super) fn poll(&mut self, elapsed: Duration) -> io::Result<Option<Deadline>> {
        if elapsed < self.seen {
            return Err(invalid("timeout clock moved backwards"));
        }
        self.seen = elapsed;
        if self.expired.is_none() {
            let (limit, reason) = self.next_limit();
            self.expired = (elapsed >= limit).then_some(reason);
        }
        Ok(self.expired)
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
#[path = "timeout_policy_tests.rs"]
mod tests;
