use crate::containment::Ending;
use crate::lifecycle::Stage;
use crate::sandbox_init::{ANSWER, ENTRY, GO, HIDDEN, LOGGED, OPEN, SEALED, TERM};
use crate::supervisor::Contained;
use harness_os::{LinuxProcess, Pidfd};
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const BWRAP: &str = "/usr/bin/bwrap";
const TRIAL: Duration = Duration::from_secs(5);
const CLEANUP: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(2);

pub(crate) struct Plan<'a> {
    pub program: &'a Path,
    pub arguments: &'a [OsString],
    pub folder: &'a Path,
    pub environment: Vec<(&'static str, OsString)>,
    pub output: Option<File>,
    pub logged: bool,
    pub network: bool,
    pub places: Vec<(&'static str, PathBuf)>,
}

pub(crate) fn host_places() -> Vec<(&'static str, PathBuf)> {
    let hidden = HIDDEN
        .into_iter()
        .filter(|folder| Path::new(folder).is_dir());
    [("--dev-bind", "/"), ("--proc", "/proc")]
        .into_iter()
        .chain(hidden.map(|folder| ("--tmpfs", folder)))
        .map(|(option, place)| (option, place.into()))
        .collect()
}

impl Plan<'_> {
    fn command(&self, sandbox: &Path, init: &File, info: &UnixStream) -> io::Result<Command> {
        let mut command = Command::new(sandbox);
        command
            .env_clear()
            .envs(self.environment.iter().map(|(name, value)| (name, value)))
            .args(["--unshare-user", "--unshare-pid", "--as-pid-1"])
            .args(["--die-with-parent", "--cap-drop", "ALL", "--info-fd"])
            .arg(info.as_raw_fd().to_string());
        if !self.network {
            command.arg("--unshare-net");
        }
        for (option, place) in &self.places {
            command.arg(option).arg(place);
            if option.ends_with("bind") {
                command.arg(place);
            }
        }
        if !self.places.iter().any(|(_, place)| place == Path::new("/")) {
            for folder in ["bin", "lib", "lib64"] {
                command
                    .args(["--symlink", &format!("usr/{folder}")])
                    .arg(format!("/{folder}"));
            }
        }
        command
            .arg("--chdir")
            .arg(self.folder)
            .arg("--")
            .arg(format!("/proc/self/fd/{}", init.as_raw_fd()))
            .arg(ENTRY)
            .arg(fs::read_link("/proc/self/ns/pid")?)
            .arg(fs::read_link("/proc/self/ns/user")?);
        if self.network {
            command.arg("");
        } else {
            command.arg(fs::read_link("/proc/self/ns/net")?);
        }
        command.arg(if self.logged { LOGGED } else { "" });
        for (option, place) in &self.places {
            let kind = if *option == "--ro-bind" { SEALED } else { OPEN };
            command.arg(kind).arg(place);
        }
        command.arg("--").arg(self.program).args(self.arguments);
        Ok(command)
    }
}

pub(crate) struct Sandbox {
    outer: LinuxProcess,
    init: Pidfd,
    channel: UnixStream,
    report: Mutex<Vec<u8>>,
}

impl Sandbox {
    pub(crate) fn start(plan: Plan<'_>, limit: Instant) -> io::Result<Self> {
        let sandbox = Path::new(BWRAP);
        inspect(sandbox)?;
        Self::launch(sandbox, plan, limit)
    }

    fn launch(sandbox: &Path, plan: Plan<'_>, limit: Instant) -> io::Result<Self> {
        let init = own_program()?;
        let (channel, inner) = UnixStream::pair()?;
        let (mut info, told) = UnixStream::pair()?;
        let (notes, written) = UnixStream::pair()?;
        harness_os::inherit(&init)?;
        harness_os::inherit(&told)?;
        let mut command = plan.command(sandbox, &init, &told)?;
        command
            .stdin(OwnedFd::from(inner))
            .stdout(plan.output.map_or_else(Stdio::null, Stdio::from))
            .stderr(OwnedFd::from(written));
        let outer = left(limit)
            .and_then(|_| LinuxProcess::spawn(&mut command, limit))
            .map_err(|error| unusable(sandbox, &error, &notes))?;
        drop((command, told, init));
        let init = match admit(&channel, &mut info, limit) {
            Ok(init) => init,
            Err(error) => {
                drop(channel);
                let ended = finish(outer);
                let refusal = unusable(sandbox, &error, &notes);
                return ended.and(Err(refusal));
            }
        };
        let started = Self {
            outer,
            init,
            channel,
            report: Mutex::default(),
        };
        match started.go(limit) {
            Ok(fault) if fault.is_empty() => Ok(started),
            Ok(fault) => started.abandon(io::Error::other(format!("no program: {fault}"))),
            Err(error) => started.abandon(unusable(sandbox, &error, &notes)),
        }
    }

    fn go(&self, limit: Instant) -> io::Result<String> {
        let mut channel = &self.channel;
        channel.write_all(&[GO])?;
        until(channel, b'\n', limit)
    }

    fn abandon(self, cause: io::Error) -> io::Result<Self> {
        let killed = self.terminate();
        let began = Instant::now();
        while !self.quiet()? {
            if began.elapsed() >= CLEANUP {
                killed?;
                return Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(POLL);
        }
        self.finish()?;
        Err(cause)
    }

    pub(crate) fn ended(&self) -> io::Result<Option<Ending>> {
        if !self.quiet()? {
            return Ok(None);
        }
        let mut report = self.report.lock().unwrap_or_else(PoisonError::into_inner);
        self.channel.set_nonblocking(true)?;
        match (&self.channel).read_to_end(&mut report) {
            Err(error) if error.kind() != io::ErrorKind::WouldBlock => return Err(error),
            Ok(_) | Err(_) => (),
        }
        std::str::from_utf8(&report)
            .ok()
            .and_then(|report| report.strip_suffix('\n')?.parse().ok())
            .filter(|ending| *ending != Ending::Stopped)
            .map(Some)
            .ok_or_else(|| io::Error::other("the sandbox ended without a complete report"))
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        finish(self.outer)
    }
}

impl Contained for Sandbox {
    fn quiet(&self) -> io::Result<bool> {
        self.init.exited()
    }

    fn terminate(&self) -> io::Result<()> {
        self.init.kill()
    }

    fn ask(&self) -> io::Result<()> {
        (&self.channel).write_all(&[TERM])
    }

    fn release(self: Arc<Self>) -> io::Result<()> {
        Arc::into_inner(self).map_or(Ok(()), Self::finish)
    }
}

fn finish(outer: LinuxProcess) -> io::Result<()> {
    Pidfd::open(outer.group_id()?)?.kill()?;
    outer.reap().map(drop)
}

fn admit(channel: &UnixStream, info: &mut UnixStream, limit: Instant) -> io::Result<Pidfd> {
    let told = until(info, b'}', limit)?;
    let number: String = told
        .split_once("\"child-pid\"")
        .map(|(_, rest)| rest.trim_start_matches([' ', ':']))
        .ok_or(io::ErrorKind::InvalidData)?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let number = number.parse().map_err(io::Error::other)?;
    let init = Pidfd::open(number);
    channel.set_read_timeout(Some(left(limit)?))?;
    let mut answer = [0; 256];
    let (length, sender) = harness_os::ask(channel, ANSWER, &mut answer)?;
    let fault = answer
        .get(..length)
        .and_then(|answer| answer.strip_suffix(b"\n"))
        .ok_or(io::ErrorKind::UnexpectedEof)?;
    if !fault.is_empty() {
        return Err(io::Error::other(String::from_utf8_lossy(fault)));
    }
    let init = init
        .ok()
        .filter(|init| init.exited().is_ok_and(|gone| !gone));
    init.filter(|_| sender == number)
        .ok_or_else(|| io::Error::other("wrong process number"))
}

fn until(mut stream: &UnixStream, end: u8, limit: Instant) -> io::Result<String> {
    let mut text = Vec::new();
    loop {
        let mut byte = [0];
        stream.set_read_timeout(Some(left(limit)?))?;
        stream.read_exact(&mut byte)?;
        if byte == [end] {
            return Ok(String::from_utf8_lossy(&text).into_owned());
        }
        text.extend(byte);
    }
}

fn left(limit: Instant) -> io::Result<Duration> {
    let left = limit.saturating_duration_since(Instant::now());
    (!left.is_zero())
        .then_some(left)
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}

#[cfg(not(test))]
fn own_program() -> io::Result<File> {
    File::open("/proc/self/exe")
}

#[cfg(test)]
fn own_program() -> io::Result<File> {
    static PROGRAM: std::sync::OnceLock<File> = std::sync::OnceLock::new();
    if let Some(program) = PROGRAM.get() {
        return program.try_clone();
    }
    let path = std::env::current_exe()?
        .ancestors()
        .find(|folder| folder.ends_with("build") || folder.ends_with("deps"))
        .and_then(Path::parent)
        .ok_or(io::ErrorKind::NotFound)?
        .join("harness");
    let program = File::open(&path).map_err(|error| {
        io::Error::other(format!(
            "no harness program beside the test: {}: {error}",
            path.display()
        ))
    })?;
    PROGRAM.get_or_init(|| program).try_clone()
}

#[derive(Debug)]
pub(crate) struct Refusal(String);

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

pub(crate) fn refused(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|cause| cause.downcast_ref::<Refusal>())
        .is_some()
}

fn unusable(sandbox: &Path, error: &io::Error, notes: &UnixStream) -> io::Error {
    let detail = if matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    ) {
        "no answer in time".to_owned()
    } else if error.get_ref().is_some() {
        error.to_string()
    } else {
        first_note(notes).unwrap_or_default()
    };
    refusal(sandbox, &detail)
}

fn refusal(sandbox: &Path, detail: &str) -> io::Error {
    let detail: String = detail
        .lines()
        .next()
        .filter(|line| !line.is_empty())
        .unwrap_or("no message")
        .chars()
        .map(|shown| {
            if matches!(shown, ' '..='~') {
                shown
            } else {
                '?'
            }
        })
        .take(200)
        .collect();
    io::Error::other(Refusal(format!(
        "{} cannot start a sandbox ({detail}); run \"sh scripts/setup.sh\" and follow its steps",
        sandbox.display()
    )))
}

fn first_note(mut notes: &UnixStream) -> io::Result<String> {
    let mut text = [0; 1024];
    notes.set_nonblocking(true)?;
    let length = notes.read(&mut text)?;
    Ok(String::from_utf8_lossy(text.get(..length).unwrap_or_default()).into_owned())
}

pub(crate) fn judge(plan: Plan<'_>, stage: &Stage<'_>) -> io::Result<Ending> {
    stage.check()?;
    let run = stage
        .run
        .launch(None, |limit| Sandbox::start(plan, limit))?;
    loop {
        stage.check()?;
        if let Some(ending) = run.ended()? {
            stage.run.quiet(run)?.finish()?;
            return Ok(ending);
        }
        thread::sleep(POLL);
    }
}

pub(crate) fn preflight(sandbox: &Path, limit: Instant) -> io::Result<()> {
    inspect(sandbox)?;
    trial(sandbox, limit.min(Instant::now() + TRIAL)).map_err(|error| {
        if refused(&error) {
            error
        } else {
            refusal(sandbox, &error.to_string())
        }
    })
}

fn trial(sandbox: &Path, limit: Instant) -> io::Result<()> {
    let plan = Plan {
        program: Path::new("/usr/bin/true"),
        arguments: &[],
        folder: Path::new("/"),
        environment: Vec::new(),
        output: None,
        logged: false,
        network: false,
        places: host_places(),
    };
    let run = Sandbox::launch(sandbox, plan, limit)?;
    loop {
        match run.ended() {
            Ok(None) if Instant::now() < limit => thread::sleep(POLL),
            Ok(None) => return run.abandon(refusal(sandbox, "no answer in time")).map(drop),
            Ok(Some(_)) => return run.finish(),
            Err(error) => return run.finish().and(Err(error)),
        }
    }
}

fn inspect(sandbox: &Path) -> io::Result<()> {
    let name = sandbox.display();
    let refuse = |cause: String, fix: String| {
        let refusal = Refusal(format!("{cause}; {fix}"));
        Err(io::Error::other(refusal))
    };
    let reinstall = || "reinstall the package bubblewrap".to_owned();
    let found = match fs::symlink_metadata(sandbox) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let fix = "install the package bubblewrap".to_owned();
            return refuse(format!("{name} is missing"), fix);
        }
        found => found?,
    };
    if !found.is_file() {
        refuse(format!("{name} is not a regular file"), reinstall())
    } else if owner_unknown(found.uid())? {
        refuse(
            "nested sandbox not available (owner unknown)".to_owned(),
            "run it on the host or in a disposable VM".to_owned(),
        )
    } else if found.uid() != 0 {
        refuse(format!("{name} does not belong to root"), reinstall())
    } else if found.mode() & 0o4000 != 0 {
        let fix = format!("an administrator must run \"chmod u-s {name}\"");
        refuse(format!("{name} is setuid"), fix)
    } else if found.mode() & 0o022 != 0 {
        refuse(format!("{name} can be written by others"), reinstall())
    } else {
        Ok(())
    }
}

fn owner_unknown(owner: u32) -> io::Result<bool> {
    let overflow = fs::read_to_string("/proc/sys/kernel/overflowuid")?;
    let map = fs::read_to_string("/proc/self/uid_map")?;
    let mapped = map.lines().any(|line| {
        let mut fields = line.split_whitespace().map(str::parse::<u64>);
        matches!((fields.next(), fields.nth(1)), (Some(Ok(first)), Some(Ok(count)))
            if (first..first.saturating_add(count)).contains(&owner.into()))
    });
    Ok(overflow.trim() == owner.to_string() && !mapped)
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
