use super::Outcome;
use std::ffi::OsStr;
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(10);

pub(super) fn run(
    executable: &Path,
    argument: &OsStr,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    timeout: Duration,
) -> io::Result<Outcome> {
    let mut child = Command::new(executable)
        .arg(argument)
        .current_dir(cwd)
        .env_clear()
        .env("HOME", home)
        .env("TMPDIR", temp)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let id = child.id();
    let group = i32::try_from(id).map_err(io::Error::other)?;
    let start = Instant::now();
    let exited = observe_until(id, start, timeout);
    signal_group(group)?;
    if !observe_until(id, Instant::now(), Duration::from_secs(3))? {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let status = child.wait()?;
    if !exited? {
        return Ok(Outcome::TimedOut);
    }
    let code = status
        .code()
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| io::Error::other("fixture terminated without a normal exit"))?;
    Ok(Outcome::Exited(code))
}

fn observe_until(id: u32, start: Instant, limit: Duration) -> io::Result<bool> {
    loop {
        if exited(id)? {
            return Ok(true);
        }
        if start.elapsed() >= limit {
            return Ok(false);
        }
        thread::sleep(POLL);
    }
}

fn exited(id: u32) -> io::Result<bool> {
    let mut observation = MaybeUninit::<libc::siginfo_t>::zeroed();
    // SAFETY: the initialized storage is writable; WNOWAIT retains the owned child PID.
    let status = unsafe {
        libc::waitid(
            libc::P_PID,
            id,
            observation.as_mut_ptr(),
            libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
        )
    };
    if status < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: waitid succeeded with WEXITED; zeroed si_pid indicates no reported exit.
    let value = unsafe { observation.assume_init() };
    // SAFETY: status indicates a child observation, so the pid accessor is valid.
    let reported = unsafe { value.si_pid() };
    Ok(reported != 0)
}

fn signal_group(group: i32) -> io::Result<()> {
    // SAFETY: a positive group is derived from our unreaped child created with process_group(0).
    let result = unsafe { libc::kill(-group, libc::SIGKILL) };
    if result < 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            return Err(error);
        }
    }
    Ok(())
}
