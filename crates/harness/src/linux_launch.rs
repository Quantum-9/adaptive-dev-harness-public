use harness_os::{LinuxProcess, Outcome};
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

pub(super) fn run_policy(
    executable: &Path,
    task: &OsStr,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<Outcome> {
    use crate::fixture_stream::FixtureStream;
    let root = home
        .parent()
        .ok_or_else(|| io::Error::other("missing inert root"))?;
    let stream = FixtureStream::create(&root.join("engine.events"), lifecycle)?;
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
    let child = lifecycle.launch(Some(root.join("engine.stop")), |deadline| {
        LinuxProcess::spawn(&mut command, deadline)
    })?;
    crate::fixture_stream::monitor(stream, child, lifecycle)
}

pub(super) fn exit(child: LinuxProcess) -> io::Result<Outcome> {
    let code = child
        .reap()?
        .code()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| io::Error::other("fixture terminated abnormally"))?;
    Ok(Outcome::Exited(code))
}

pub(super) fn vanished(error: &io::Error) -> bool {
    const NO_PROCESS: i32 = 3;
    error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(NO_PROCESS)
}

pub(super) fn live_group(group: i32) -> io::Result<bool> {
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
            Err(error) if vanished(&error) => continue,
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
