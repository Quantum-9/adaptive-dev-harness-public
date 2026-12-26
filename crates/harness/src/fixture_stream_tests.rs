use super::{FixtureStream, request_stop};
use crate::lifecycle::{Lifecycle, reason};
use crate::supervisor::Clock;
use crate::timeout_policy::{Deadline, Event, Policy};
use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

type Reading = Box<dyn FnMut() -> io::Result<()>>;

thread_local! {
    static READING: RefCell<Option<Reading>> = const { RefCell::new(None) };
}

pub(crate) fn during_reads(reading: impl FnMut() -> io::Result<()> + 'static) {
    READING.set(Some(Box::new(reading)));
}

pub(super) fn before_read() -> io::Result<()> {
    READING.with_borrow_mut(|reading| reading.as_mut().map_or(Ok(()), |reading| reading()))
}

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(case: &str) -> io::Result<Self> {
        let name = format!("adh-stream-{case}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir)?;
        Ok(Self { dir })
    }

    fn append(&self, bytes: &[u8]) -> io::Result<()> {
        OpenOptions::new()
            .append(true)
            .open(self.dir.join("events"))?
            .write_all(bytes)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.dir));
    }
}

fn minute_of_silence() -> io::Result<Lifecycle> {
    let hour = Duration::from_secs(3600);
    let policy = Policy {
        command: hour,
        inactivity: Duration::from_secs(60),
        wall: hour,
        grace: Duration::from_millis(1),
    };
    Lifecycle::with_policy(Instant::now(), policy)
}

#[test]
fn a_stream_without_events_expires_at_the_inactivity_limit() -> TestResult {
    let scratch = Scratch::new("silent")?;
    let run = minute_of_silence()?;
    let _stream = FixtureStream::create(&scratch.dir.join("events"), &run)?;
    run.state().clock = Clock::Controlled(Instant::now() + Duration::from_secs(60));
    assert_eq!(
        run.remaining().map_err(|error| reason(&error)),
        Err(Some(Deadline::Inactivity)),
        "rule: a silent engine expires at the inactivity limit"
    );
    Ok(())
}

#[test]
fn only_a_full_recognized_frame_is_an_event() -> TestResult {
    let scratch = Scratch::new("frames")?;
    let mut stream = FixtureStream::create(&scratch.dir.join("events"), &minute_of_silence()?)?;
    assert_eq!(stream.sample()?, []);
    scratch.append(b"CMD+\nEVENT\nCMD-\n")?;
    assert_eq!(
        stream.sample()?,
        [Event::Started, Event::Activity, Event::Finished],
        "rule: each full recognized frame is one event"
    );
    scratch.append(b"EVE")?;
    assert_eq!(
        stream.sample()?,
        [],
        "rule: a partial frame is not an event"
    );
    scratch.append(b"NT\n")?;
    assert_eq!(stream.sample()?, [Event::Activity]);
    scratch.append(b"agent text\n")?;
    assert!(
        stream.sample().is_err(),
        "rule: an unrecognized frame is not an event"
    );
    Ok(())
}

#[test]
fn a_cooperative_stop_is_one_readable_request() -> TestResult {
    let scratch = Scratch::new("stop")?;
    let path = scratch.dir.join("engine.stop");
    request_stop(&path)?;
    assert_eq!(
        fs::read_to_string(&path)?,
        "STOP\n",
        "rule: the stop request reaches the program"
    );
    Ok(())
}
