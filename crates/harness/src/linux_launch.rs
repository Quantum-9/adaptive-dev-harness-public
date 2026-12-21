use harness_os::{LinuxProcess, Outcome};
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn run_policy(
    executable: &Path,
    task: &OsStr,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    deadline: &mut Option<crate::timeout_policy::Deadline>,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<Outcome> {
    use crate::fixture_stream::FixtureStream;
    use crate::timeout_policy::Budget;
    let root = home
        .parent()
        .ok_or_else(|| io::Error::other("missing inert root"))?;
    let clock = Instant::now();
    let policy = lifecycle.engine_policy()?;
    let mut stream = FixtureStream::create(&root.join("engine.events"))?;
    let mut budget = Budget::new(policy);
    let mut command = Command::new(executable);
    command
        .arg(task)
        .current_dir(cwd)
        .env_clear()
        .env("HOME", home)
        .env("TMPDIR", temp)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = LinuxProcess::spawn(&mut command)?;
    let stop_path = root.join("engine.stop");
    match run_until_stop(
        &child,
        &mut budget,
        &mut stream,
        &clock,
        policy.grace,
        &stop_path,
    ) {
        Ok(Some(reason)) => {
            child.reap()?;
            *deadline = Some(reason);
            Ok(Outcome::TimedOut)
        }
        Ok(None) => {
            let code = child
                .reap()?
                .code()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| io::Error::other("inert fixture terminated without normal exit"))?;
            Ok(Outcome::Exited(code))
        }
        Err(error) => {
            let _attempted = crate::fixture_stream::request_stop(&stop_path);
            let cleaned = grace_then_stop(&child, policy.grace);
            if cleaned.is_err() {
                child.terminate()?;
            }
            reap_bounded(child)?;
            Err(error)
        }
    }
}

fn run_until_stop(
    child: &LinuxProcess,
    budget: &mut crate::timeout_policy::Budget,
    stream: &mut crate::fixture_stream::FixtureStream,
    clock: &Instant,
    grace: Duration,
    stop_path: &Path,
) -> io::Result<Option<crate::timeout_policy::Deadline>> {
    loop {
        if let Some(reason) = crate::fixture_stream::observe(budget, stream, clock)? {
            crate::fixture_stream::request_stop(stop_path)?;
            grace_then_stop(child, grace)?;
            return Ok(Some(reason));
        }
        if child.exited()? && !live_group(child.group_id()?)? {
            return crate::fixture_stream::finish(stream, budget, clock);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn reap_bounded(child: LinuxProcess) -> io::Result<()> {
    let start = Instant::now();
    while !child.exited()? {
        if start.elapsed() >= Duration::from_secs(3) {
            return Err(io::Error::other("inert root could not be reaped"));
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.reap().map(drop)
}

fn grace_then_stop(child: &LinuxProcess, grace: Duration) -> io::Result<()> {
    let start = Instant::now();
    loop {
        if !live_group(child.group_id()?)? {
            return Ok(());
        }
        if start.elapsed() >= grace {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.terminate()?;
    let cleanup = Instant::now();
    while live_group(child.group_id()?)? {
        if cleanup.elapsed() >= Duration::from_secs(3) {
            return Err(io::Error::other(
                "inert Linux fixture group did not quiesce",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

fn live_group(group: i32) -> io::Result<bool> {
    use std::fs;
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
            .is_none()
        {
            continue;
        }
        let status = match fs::read(entry.path().join("stat")) {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let end = status
            .iter()
            .rposition(|byte| *byte == b')')
            .ok_or_else(|| io::Error::other("malformed process status"))?;
        let rest = status
            .get(end.saturating_add(1)..)
            .ok_or_else(|| io::Error::other("missing process state"))?;
        let mut fields = rest
            .split(u8::is_ascii_whitespace)
            .filter(|field| !field.is_empty());
        let state = fields
            .next()
            .ok_or_else(|| io::Error::other("missing process state"))?;
        let id = fields
            .nth(1)
            .and_then(|f| std::str::from_utf8(f).ok())
            .and_then(|f| f.parse::<i32>().ok());
        if id == Some(group) && !matches!(state, b"Z" | b"X" | b"x") {
            return Ok(true);
        }
    }
    Ok(false)
}
