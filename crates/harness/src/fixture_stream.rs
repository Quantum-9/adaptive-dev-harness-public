use super::timeout_policy::Event;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

const MAX_STREAM_BYTES: usize = 1_048_576;
const MAX_FRAME: usize = 16;

pub(super) struct FixtureStream {
    file: File,
    frame: Vec<u8>,
    seen: usize,
}

impl FixtureStream {
    pub(super) fn create(path: &Path) -> io::Result<Self> {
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

pub(super) fn observe(
    budget: &mut crate::timeout_policy::Budget,
    stream: &mut crate::fixture_stream::FixtureStream,
    clock: &std::time::Instant,
) -> io::Result<Option<crate::timeout_policy::Deadline>> {
    if let Some(reason) = budget.poll(clock.elapsed())? {
        return Ok(Some(reason));
    }
    for event in stream.sample()? {
        if let Some(reason) = budget.event(event, clock.elapsed())? {
            return Ok(Some(reason));
        }
    }
    budget.poll(clock.elapsed())
}

pub(super) fn finish(
    stream: &mut FixtureStream,
    budget: &mut crate::timeout_policy::Budget,
    clock: &std::time::Instant,
) -> io::Result<Option<crate::timeout_policy::Deadline>> {
    loop {
        let before = stream.seen;
        if let Some(reason) = observe(budget, stream, clock)? {
            return Ok(Some(reason));
        }
        if stream.seen == before {
            break;
        }
    }
    if !stream.frame.is_empty() || !budget.idle() {
        return Err(invalid("incomplete inert command transcript"));
    }
    Ok(None)
}
