use harness_os::{LinuxProcess, Outcome};
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn run(
    executable: &Path,
    argument: &OsStr,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    timeout: Duration,
) -> io::Result<Outcome> {
    if !executable.is_absolute()
        || [cwd, home, temp].iter().any(|path| !path.is_absolute())
        || timeout.is_zero()
        || timeout > Duration::from_secs(60)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut command = Command::new(executable);
    command
        .arg(argument)
        .current_dir(cwd)
        .env_clear()
        .env("HOME", home)
        .env("TMPDIR", temp)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = LinuxProcess::spawn(&mut command)?;
    let exited = observe_until(&child, timeout);
    child.terminate()?;
    if !observe_until(&child, Duration::from_secs(3))? {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let status = child.reap()?;
    if !exited? {
        return Ok(Outcome::TimedOut);
    }
    let code = status
        .code()
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| io::Error::other("fixture terminated without a normal exit"))?;
    Ok(Outcome::Exited(code))
}

fn observe_until(child: &LinuxProcess, limit: Duration) -> io::Result<bool> {
    let start = Instant::now();
    loop {
        if child.exited()? {
            return Ok(true);
        }
        if start.elapsed() >= limit {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(10));
    }
}
