use super::timeout_policy::{Budget, Event};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const MAX_STREAM_BYTES: usize = 1_048_576;
const MAX_FRAME: usize = 16;

pub(super) struct FixtureStream {
    file: File,
    clock: Instant,
    budget: Budget,
    frame: Vec<u8>,
    seen: usize,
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
        })
    }

    pub(super) fn sample(&mut self) -> io::Result<Vec<Event>> {
        if self.file.metadata()?.len() < u64::try_from(self.seen).map_err(io::Error::other)? {
            return Err(invalid("fixture transcript was truncated"));
        }
        let mut sample = [0; 256];
        let amount = self.file.read(&mut sample)?;
        self.seen = self
            .seen
            .checked_add(amount)
            .filter(|count| *count <= MAX_STREAM_BYTES)
            .ok_or_else(|| invalid("fixture transcript exceeded its bound"))?;
        let mut events = Vec::new();
        for &byte in sample.iter().take(amount) {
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
    child: std::sync::Arc<crate::supervisor::Process>,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<harness_os::Outcome> {
    loop {
        #[cfg(windows)]
        let quiet = child.active()? == 0;
        #[cfg(target_os = "linux")]
        let quiet = child.exited()? && !crate::linux_launch::live_group(child.group_id()?)?;
        #[cfg(target_os = "macos")]
        let quiet = child.quiet()?;
        let before = stream.seen;
        for event in stream.sample()? {
            if let Some(reason) = stream.budget.event(event, stream.clock.elapsed())? {
                return Err(crate::lifecycle::expired(reason));
            }
            lifecycle.engine_limit(stream.clock, &stream.budget)?;
        }
        lifecycle.remaining()?;
        if quiet {
            if stream.seen != before {
                continue;
            }
            if !stream.frame.is_empty() || !stream.budget.idle() {
                return Err(invalid("incomplete inert command transcript"));
            }
            let process = lifecycle.quiet(child)?;
            lifecycle.engine_done()?;
            #[cfg(windows)]
            return process.wait(Duration::from_millis(1));
            #[cfg(target_os = "linux")]
            return crate::linux_launch::exit(process);
            #[cfg(target_os = "macos")]
            return crate::mac_launch::exit(process);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
