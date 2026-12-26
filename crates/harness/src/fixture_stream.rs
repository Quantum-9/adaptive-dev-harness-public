use super::timeout_policy::{Budget, Event};
use crate::containment::{Ending, Run};
use crate::supervisor::Contained;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_STREAM_BYTES: usize = 1_048_576;
const MAX_FRAME: usize = 16;

pub(super) struct FixtureStream {
    file: File,
    clock: Instant,
    budget: Budget,
    frame: Vec<u8>,
    seen: usize,
    looked: Duration,
}

impl FixtureStream {
    pub(super) fn create(path: &Path, lifecycle: &crate::lifecycle::Lifecycle) -> io::Result<Self> {
        let clock = Instant::now();
        let budget = Budget::new(lifecycle.policy);
        lifecycle.engine_limit(clock, &budget)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(3);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        Ok(Self {
            file: options.open(path)?,
            clock,
            budget,
            frame: Vec::new(),
            seen: 0,
            looked: Duration::ZERO,
        })
    }

    pub(super) fn sample(&mut self) -> io::Result<Vec<Event>> {
        #[cfg(test)]
        tests::before_read()?;
        let length = usize::try_from(self.file.metadata()?.len()).map_err(io::Error::other)?;
        self.looked = self.clock.elapsed();
        let unread = length
            .checked_sub(self.seen)
            .ok_or_else(|| invalid("fixture transcript was truncated"))?;
        if length > MAX_STREAM_BYTES {
            return Err(invalid("fixture transcript exceeded its bound"));
        }
        let mut sample = vec![0; unread];
        self.file.read_exact(&mut sample)?;
        self.seen = length;
        let mut events = Vec::new();
        for byte in sample {
            if byte == b'\n' {
                let event = match self.frame.as_slice() {
                    b"CMD+" => Event::Started,
                    b"CMD-" => Event::Finished,
                    b"EVENT" => Event::Activity,
                    _ => return Err(invalid("invalid fixture event")),
                };
                events.push(event);
                self.frame.clear();
            } else {
                if self.frame.len() >= MAX_FRAME {
                    return Err(invalid("fixture event exceeded its bound"));
                }
                self.frame.push(byte);
            }
        }
        Ok(events)
    }
}

pub(super) fn request_stop(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(b"STOP\n")
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn monitor(
    mut stream: FixtureStream,
    run: Arc<Run>,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<Ending> {
    loop {
        let ended = run.ended()?;
        let before = stream.seen;
        lifecycle.engine_done()?;
        for event in stream.sample()? {
            stream.budget.event(event, stream.looked)?;
        }
        lifecycle.engine_limit(stream.clock, &stream.budget)?;
        if let Some(ending) = ended {
            if stream.seen != before {
                continue;
            }
            Arc::new(lifecycle.quiet(run)?).release()?;
            lifecycle.engine_done()?;
            let unfinished = !stream.frame.is_empty() || !stream.budget.idle();
            if unfinished && ending == Ending::Exited(0) {
                return Err(invalid("incomplete inert command transcript"));
            }
            return Ok(ending);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
#[path = "fixture_stream_tests.rs"]
pub(super) mod tests;
