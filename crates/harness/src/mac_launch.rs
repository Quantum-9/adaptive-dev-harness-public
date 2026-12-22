use crate::lifecycle::{Lifecycle, Stage};
use harness_os::Outcome;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const BASH: [&str; 4] = ["/bin/bash", "--noprofile", "--norc", "-c"];
const WARDEN: &str = r#"
exec 3<&0 4>&2 </dev/null 2>/dev/null
child= group= watcher=
finish() {
	trap '' TERM
	[ -z "$child" ] || kill -KILL "$child"
	[ -z "$group" ] || kill -KILL "-$group"
	[ -z "$watcher" ] || kill -KILL "$watcher"
	kill -KILL "$$"
}
IFS= read -r word <&3 && [ "$word" = GO ] || finish
trap finish TERM
set -m
"$@" &
child=$! group=$!
(
	IFS= read -r word <&3
	kill -TERM "$$"
) &
watcher=$!
wait "$child"
result=$?
child=
while kill -0 "-$group"; do
	/bin/sleep 0.02 3<&- 4>&- &
	wait "$!"
done
group=
kill -KILL "$watcher"
wait "$watcher"
[ "$result" -lt 126 ] || finish
exit "$result"
"#;
const SEAL: &str = "(version 1)
(allow default)
(deny process-fork)
(deny job-creation)
(deny mach-lookup)
(deny network*)
(deny signal (target others))
";
const ENTER: &str = r#"printf S >&3 && exec "$@""#;
const FORK: &str = r#"output=$(printf forked) && printf %s "$output""#;
const POLL: Duration = Duration::from_millis(5);
const UNCERTAIN: i32 = 126;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Containment {
    Sealed,
    Trusted,
}

struct Channel {
    stream: UnixStream,
    receipt: Vec<u8>,
    closed: bool,
}

pub(super) struct MacProcess {
    containment: Containment,
    warden: Mutex<Child>,
    channel: Mutex<Channel>,
}

impl MacProcess {
    pub(super) fn quiet(&self) -> io::Result<bool> {
        let mut channel = lock(&self.channel);
        while !channel.closed {
            let mut bytes = [0; 16];
            match channel.stream.read(&mut bytes) {
                Ok(0) => channel.closed = true,
                Ok(count) if channel.receipt.len() < bytes.len() => {
                    channel.receipt.extend(bytes.iter().take(count));
                }
                Ok(_) => return Ok(false),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
                Err(error) => return Err(error),
            }
        }
        drop(channel);
        Ok(lock(&self.warden).try_wait()?.is_some())
    }

    pub(super) fn terminate(&self) -> io::Result<()> {
        lock(&self.channel)
            .stream
            .shutdown(std::net::Shutdown::Write)
    }

    fn admit(&self) -> io::Result<()> {
        lock(&self.channel).stream.write_all(b"GO\n")
    }

    fn finish(self) -> io::Result<i32> {
        let receipt: &[u8] = match self.containment {
            Containment::Sealed => b"S",
            Containment::Trusted => b"",
        };
        let status = lock(&self.warden)
            .try_wait()?
            .ok_or(io::ErrorKind::InvalidData)?;
        if lock(&self.channel).receipt != receipt {
            return Err(io::Error::other("no exact containment receipt"));
        }
        status
            .code()
            .filter(|code| *code < UNCERTAIN)
            .ok_or_else(|| io::Error::other("supervised command ended without a certain result"))
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn supervised(target: &Command, containment: Containment) -> Command {
    let [bash, options @ ..] = BASH;
    let mut command = Command::new(bash);
    command.args(options).args([WARDEN, "warden"]);
    if containment == Containment::Sealed {
        command
            .args(["/usr/bin/sandbox-exec", "-p", SEAL])
            .args(BASH)
            .args([ENTER, "sealed"]);
    }
    command
        .arg(target.get_program())
        .args(target.get_args())
        .env_clear()
        .process_group(0);
    for (name, value) in target.get_envs() {
        if let Some(value) = value {
            command.env(name, value);
        }
    }
    if let Some(directory) = target.get_current_dir() {
        command.current_dir(directory);
    }
    command
}

fn launch(
    target: &Command,
    containment: Containment,
    output: Stdio,
    stop: Option<std::path::PathBuf>,
    lifecycle: &Lifecycle,
) -> io::Result<Arc<MacProcess>> {
    let mut command = supervised(target, containment);
    let marker = lifecycle.marker()?;
    let child = lifecycle.launch(stop, |deadline| {
        let (stream, inherited) = UnixStream::pair()?;
        stream.set_nonblocking(true)?;
        command
            .stdin(OwnedFd::from(inherited))
            .stdout(output)
            .stderr(marker);
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(MacProcess {
            containment,
            warden: Mutex::new(command.spawn()?),
            channel: Mutex::new(Channel {
                stream,
                receipt: Vec::new(),
                closed: false,
            }),
        })
    })?;
    drop(command);
    lifecycle.remaining()?;
    child.admit()?;
    Ok(child)
}

fn settle(child: Arc<MacProcess>, stage: &Stage<'_>) -> io::Result<MacProcess> {
    while !child.quiet()? {
        stage.check()?;
        thread::sleep(POLL);
    }
    stage.run.quiet(child)
}

pub(super) fn exit(child: MacProcess) -> io::Result<Outcome> {
    let code = u32::try_from(child.finish()?).map_err(io::Error::other)?;
    Ok(Outcome::Exited(code))
}

pub(super) fn verify(lifecycle: &Lifecycle) -> io::Result<()> {
    if option_env!("ADH_M0_BUILD_TRUSTED_JUST").is_some() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let [bash, options @ ..] = BASH;
    let mut target = Command::new(bash);
    target.args(options).arg(FORK);
    let stage = lifecycle.stage(Duration::from_secs(15))?;
    let (reader, writer) = io::pipe()?;
    let child = launch(&target, Containment::Sealed, writer.into(), None, lifecycle)?;
    let output = crate::worktree::drain(reader)?;
    let child = settle(child, &stage)?;
    let sealed = lock(&child.channel).receipt == b"S";
    let forked = !output.is_empty() || matches!(child.finish(), Ok(0));
    if !sealed || forked {
        return Err(io::Error::other("macOS does not enforce the process seal"));
    }
    Ok(())
}

pub(super) fn run_policy(
    executable: &Path,
    task: &OsStr,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    lifecycle: &Lifecycle,
) -> io::Result<Outcome> {
    use crate::fixture_stream::{FixtureStream, monitor};
    let root = home
        .parent()
        .ok_or_else(|| io::Error::other("missing inert root"))?;
    let stream = FixtureStream::create(&root.join("engine.events"), lifecycle)?;
    let mut target = private(executable, cwd, home, temp);
    target.arg(task);
    let stop = Some(root.join("engine.stop"));
    let child = launch(&target, Containment::Sealed, Stdio::null(), stop, lifecycle)?;
    monitor(stream, child, lifecycle)
}

pub(super) fn run_judge_leaf(
    formatter: &Path,
    cwd: &Path,
    home: &Path,
    temp: &Path,
    stage: &Stage<'_>,
) -> io::Result<bool> {
    let marker = temp.join("judge.stop");
    if marker.symlink_metadata().is_ok() {
        return Err(io::Error::other("Judge stop path is already occupied"));
    }
    let mut target = private(formatter, cwd, home, temp);
    target.args(["--check", "--edition", "2024", "src/lib.rs"]);
    let child = launch(
        &target,
        Containment::Sealed,
        Stdio::null(),
        Some(marker),
        stage.run,
    )?;
    match settle(child, stage)?.finish()? {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(io::Error::other(
            "Rustfmt did not return a conclusive verdict",
        )),
    }
}

fn private(program: &Path, cwd: &Path, home: &Path, temp: &Path) -> Command {
    let mut target = Command::new(program);
    target
        .current_dir(cwd)
        .env("HOME", home)
        .env("TMPDIR", temp)
        .env("LC_ALL", "C");
    target
}

pub(super) fn git(command: &Command, stage: &Stage<'_>) -> io::Result<Vec<u8>> {
    let (reader, writer) = io::pipe()?;
    let child = launch(
        command,
        Containment::Trusted,
        writer.into(),
        None,
        stage.run,
    )?;
    let bytes = crate::worktree::drain(reader)?;
    if settle(child, stage)?.finish()? != 0 {
        return Err(io::Error::other("private Git command refused"));
    }
    Ok(bytes)
}
