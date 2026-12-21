use crate::native_boundary::plain_path;
use harness_os::Outcome;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::thread;
use std::time::Duration;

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
    lifecycle: &crate::lifecycle::Lifecycle,
) -> io::Result<Outcome> {
    use crate::fixture_stream::FixtureStream;
    let root = home
        .parent()
        .ok_or_else(|| io::Error::other("missing native fixture root"))?;
    let stream = FixtureStream::create(&root.join("engine.events"), lifecycle)?;
    let executable_z = wide_z(executable.as_os_str())?;
    let cwd = plain_path(cwd)?;
    let cwd_z = wide_z(cwd.as_os_str())?;
    let mut arguments = command_line(executable.as_os_str(), task)?;
    let environment = private_environment(home, temp)?;
    let job = lifecycle.launch(Some(root.join("engine.stop")), |_| {
        harness_os::start_windows_wide(
            &executable_z,
            &mut arguments,
            &cwd_z,
            &environment,
            None,
            lifecycle.epoch_file()?,
            || lifecycle.remaining().map(drop),
        )
    })?;
    crate::fixture_stream::monitor(stream, job, lifecycle)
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
    let job = stage.run.launch(Some(marker), |_| {
        harness_os::start_windows_wide(
            &executable,
            &mut line,
            &cwd,
            &environment,
            None,
            stage.run.epoch_file()?,
            || stage.check(),
        )
    })?;
    wait(job, stage)
}

fn wait(
    job: std::sync::Arc<harness_os::WindowsJob>,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<u32> {
    while job.active()? != 0 {
        stage.check()?;
        thread::sleep(Duration::from_millis(5));
    }
    match stage.run.quiet(job)?.wait(Duration::from_millis(1))? {
        Outcome::Exited(code) => Ok(code),
        Outcome::TimedOut => Err(io::Error::other("quiet job had no terminal receipt")),
    }
}

pub(super) fn git(
    command: &std::process::Command,
    stage: &crate::lifecycle::Stage<'_>,
) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    quote(command.get_program(), &mut line)?;
    for arg in command.get_args() {
        line.push(32);
        quote(arg, &mut line)?;
    }
    line.push(0);
    let executable = wide_z(command.get_program())?;
    let directory = command
        .get_current_dir()
        .ok_or(io::ErrorKind::InvalidInput)?;
    let cwd = wide_z(directory.as_os_str())?;
    let mut fields = Vec::new();
    for (name, value) in command.get_envs() {
        let mut entry = name.to_owned();
        entry.push("=");
        entry.push(value.ok_or(io::ErrorKind::InvalidInput)?);
        fields.push(entry);
    }
    fields.sort_by_cached_key(|s| s.to_string_lossy().to_ascii_uppercase());
    let mut environment = Vec::new();
    for field in fields {
        environment.extend(wide_z(&field)?);
    }
    environment.push(0);
    let (reader, writer) = std::io::pipe()?;
    let child = stage.run.launch(None, |_| {
        harness_os::start_windows_wide(
            &executable,
            &mut line,
            &cwd,
            &environment,
            Some(writer),
            stage.run.epoch_file()?,
            || stage.check(),
        )
    })?;
    let bytes = crate::worktree::drain(reader)?;
    if wait(child, stage)? != 0 {
        return Err(io::Error::other("private Git command refused"));
    }
    Ok(bytes)
}
