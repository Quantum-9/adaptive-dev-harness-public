use crate::native_boundary::plain_path;
use harness_os::Outcome;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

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
        .ok_or_else(|| io::Error::other("missing native fixture root"))?;
    let clock = Instant::now();
    let policy = lifecycle.engine_policy()?;
    let mut stream = FixtureStream::create(&root.join("engine.events"))?;
    let mut budget = Budget::new(policy);
    let executable_z = wide_z(executable.as_os_str())?;
    let cwd = plain_path(cwd)?;
    let cwd_z = wide_z(cwd.as_os_str())?;
    let mut arguments = command_line(executable.as_os_str(), task)?;
    let environment = private_environment(home, temp)?;
    let job = harness_os::start_windows_wide(&executable_z, &mut arguments, &cwd_z, &environment)?;
    loop {
        if let Some(reason) = crate::fixture_stream::observe(&mut budget, &mut stream, &clock)? {
            crate::fixture_stream::request_stop(&root.join("engine.stop"))?;
            wait_for_grace(&job, policy.grace)?;
            *deadline = Some(reason);
            return Ok(Outcome::TimedOut);
        }
        if job.active()? == 0 {
            if let Some(reason) = crate::fixture_stream::finish(&mut stream, &mut budget, &clock)? {
                *deadline = Some(reason);
                return Ok(Outcome::TimedOut);
            }
            return job.wait(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for_grace(job: &harness_os::WindowsJob, duration: Duration) -> io::Result<()> {
    let grace = Instant::now();
    loop {
        if job.active()? == 0 {
            return Ok(());
        }
        if grace.elapsed() >= duration {
            return stop(job);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn run_judge_leaf(
    executable: &Path,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<bool> {
    let arguments = ["--check", "--edition", "2024", "src/lib.rs"].map(OsString::from);
    run_judge_process(executable, &arguments, cwd, home, temp, stage).map(|code| code == 0)
}

pub(super) fn run_judge_process(
    executable: &Path,
    arguments: &[OsString],
    cwd: &Path,
    home: &Path,
    temp: &Path,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<u32> {
    let mut line = Vec::new();
    quote(executable.as_os_str(), &mut line)?;
    for argument in arguments {
        line.push(u16::from(b' '));
        quote(argument, &mut line)?;
    }
    line.push(0);
    let executable = wide_z(executable.as_os_str())?;
    let cwd = plain_path(cwd)?;
    let cwd = wide_z(cwd.as_os_str())?;
    let environment = private_environment(home, temp)?;
    let marker = temp.join("judge.stop");
    if marker.symlink_metadata().is_ok() {
        return Err(io::Error::other("Judge stop path is already occupied"));
    }
    stage.check()?;
    let job = harness_os::start_windows_wide(&executable, &mut line, &cwd, &environment)?;
    loop {
        if let Err(error) = stage.check() {
            crate::fixture_stream::request_stop(&marker)?;
            wait_for_grace(&job, stage.grace())?;
            return Err(error);
        }
        if job.active()? == 0 {
            return match job.wait(Duration::from_millis(1))? {
                Outcome::Exited(code) => Ok(code),
                Outcome::TimedOut => Err(io::Error::other("quiet Judge had no terminal receipt")),
            };
        }
        thread::sleep(Duration::from_millis(10));
    }
}
