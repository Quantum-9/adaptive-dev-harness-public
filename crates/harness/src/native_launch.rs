use crate::native_boundary::plain_path;
use harness_os::Outcome;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn run(
    executable: &Path,
    task: &OsStr,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    timeout: Duration,
) -> io::Result<Outcome> {
    let executable_z = wide_z(executable.as_os_str())?;
    let cwd = plain_path(cwd)?;
    let cwd_z = wide_z(cwd.as_os_str())?;
    let mut arguments = command_line(executable.as_os_str(), task)?;
    let environment = private_environment(home, temp)?;
    let job = harness_os::start_windows_wide(&executable_z, &mut arguments, &cwd_z, &environment)?;
    let result = job.wait(timeout);
    stop(&job)?;
    result
}

fn stop(job: &harness_os::WindowsJob) -> io::Result<()> {
    if job.active()? != 0
        && let Err(error) = job.terminate()
        && job.active()? != 0
    {
        return Err(error);
    }
    let start = Instant::now();
    while job.active()? != 0 {
        if start.elapsed() >= Duration::from_secs(3) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "could not verify Windows job quiescence",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

fn wide_z(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut words: Vec<_> = value.encode_wide().collect();
    if words.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUL in Windows argument",
        ));
    }
    words.push(0);
    Ok(words)
}

fn command_line(executable: &OsStr, argument: &OsStr) -> io::Result<Vec<u16>> {
    let mut line = Vec::new();
    quote(executable, &mut line)?;
    line.push(u16::from(b' '));
    quote(argument, &mut line)?;
    line.push(0);
    Ok(line)
}

fn quote(value: &OsStr, output: &mut Vec<u16>) -> io::Result<()> {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = 92;
    output.push(QUOTE);
    let mut slashes = 0;
    for word in value.encode_wide() {
        match word {
            0 => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "NUL in Windows argument",
                ));
            }
            SLASH => slashes += 1,
            _ => {
                let count = if word == QUOTE {
                    slashes * 2 + 1
                } else {
                    slashes
                };
                output.extend(std::iter::repeat_n(SLASH, count));
                output.push(word);
                slashes = 0;
            }
        }
    }
    output.extend(std::iter::repeat_n(SLASH, slashes * 2));
    output.push(QUOTE);
    Ok(())
}

fn private_environment(home: &Path, temp: &Path) -> io::Result<Vec<u16>> {
    let system = option_env!("SystemRoot")
        .map(OsString::from)
        .filter(|p| Path::new(p).is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing absolute SystemRoot"))?;
    let mut block = Vec::new();
    for (name, value) in [
        ("HOME", home.as_os_str()),
        ("SystemRoot", system.as_os_str()),
        ("TEMP", temp.as_os_str()),
        ("TMP", temp.as_os_str()),
        ("USERPROFILE", home.as_os_str()),
    ] {
        let mut field = OsString::from(name);
        field.push("=");
        field.push(value);
        block.extend(wide_z(&field)?);
    }
    block.push(0);
    Ok(block)
}
