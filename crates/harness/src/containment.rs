use crate::reservation::Reservation;
#[cfg(target_os = "linux")]
use crate::sandbox::Sandbox as Process;
use crate::supervisor::Contained;
#[cfg(windows)]
use harness_os::WindowsJob as Process;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
#[cfg(any(windows, test))]
use std::time::Duration;
use std::time::Instant;

#[cfg(test)]
#[path = "containment_tests.rs"]
mod tests;

#[cfg(test)]
pub(crate) enum Descendants {
    Contained,
    Forbidden,
}

#[cfg(test)]
pub(crate) const DESCENDANTS: Descendants = if cfg!(target_os = "macos") {
    Descendants::Forbidden
} else {
    Descendants::Contained
};

pub(crate) struct Request<'a> {
    pub program: &'a Path,
    pub arguments: &'a [OsString],
    pub folder: &'a Path,
    pub stop: &'a Path,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum Ending {
    Exited(u32),
    Killed(i32),
    Stopped,
}

#[cfg(windows)]
impl Ending {
    pub(crate) fn of(job: &harness_os::WindowsJob) -> io::Result<Self> {
        match job.wait(Duration::from_millis(1))? {
            harness_os::Outcome::Exited(code) => Ok(Self::Exited(code)),
            harness_os::Outcome::TimedOut => {
                Err(io::Error::other("the end of the program is unknown"))
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl Ending {
    pub(crate) fn of(status: std::process::ExitStatus) -> io::Result<Self> {
        use std::os::unix::process::ExitStatusExt;
        let code = status.code().and_then(|code| u32::try_from(code).ok());
        code.map(Self::Exited)
            .or_else(|| status.signal().map(Self::Killed))
            .ok_or_else(|| io::Error::other("the end of the program is unknown"))
    }
}

impl fmt::Display for Ending {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exited(code) => write!(formatter, "exited {code}"),
            Self::Killed(signal) => write!(formatter, "killed {signal}"),
            Self::Stopped => formatter.write_str("stopped 0"),
        }
    }
}

impl FromStr for Ending {
    type Err = io::Error;

    fn from_str(words: &str) -> io::Result<Self> {
        let number = |text: &str| text.parse().map_err(io::Error::other);
        match words.split_once(' ') {
            Some(("exited", code)) => number(code).map(Self::Exited),
            Some(("killed", signal)) => signal.parse().map(Self::Killed).map_err(io::Error::other),
            Some(("stopped", "0")) => Ok(Self::Stopped),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

pub(crate) struct Run {
    process: Process,
    stop: PathBuf,
    _place: Arc<Reservation>,
}

impl Run {
    pub(crate) fn start(
        request: &Request<'_>,
        place: Arc<Reservation>,
        limit: Instant,
    ) -> io::Result<Self> {
        let [home, temp, work] = ["home", "tmp", "worktree"].map(|name| request.folder.join(name));
        for folder in [&home, &temp, &work] {
            private_folder(folder)?;
        }
        #[cfg(target_os = "linux")]
        let process = Process::start(
            crate::sandbox::Plan {
                program: request.program,
                arguments: request.arguments,
                folder: &work,
                environment: vec![
                    ("HOME", home.into()),
                    ("TMPDIR", temp.into()),
                    ("LC_ALL", "C".into()),
                ],
                output: None,
                logged: false,
                network: true,
                places: crate::sandbox::host_places(),
            },
            limit,
        )?;
        #[cfg(windows)]
        let process = crate::native_launch::start(
            request.program,
            request.arguments,
            &work,
            [&home, &temp],
            None,
            &place.slot.file,
            || {
                (Instant::now() < limit)
                    .then_some(())
                    .ok_or_else(|| io::ErrorKind::TimedOut.into())
            },
        )?;
        Ok(Self {
            process,
            stop: request.stop.to_owned(),
            _place: place,
        })
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn ended(&self) -> io::Result<Option<Ending>> {
        self.process.ended()
    }

    #[cfg(windows)]
    pub(crate) fn ended(&self) -> io::Result<Option<Ending>> {
        if !self.process.quiet()? {
            return Ok(None);
        }
        Ending::of(&self.process).map(Some)
    }

    #[cfg(test)]
    pub(crate) fn stop(self, grace: Duration) -> io::Result<Ending> {
        use crate::supervisor::{Family, start_helper};
        const LEAVING: Duration = Duration::from_millis(50);
        let run = Arc::new(self);
        let began = Instant::now();
        while began.elapsed() < LEAVING {
            if let Some(ending) = run.ended()? {
                return run.release().map(|()| ending);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let stop = run.marker();
        Family::new(run, stop).shutdown(grace, start_helper)?;
        Ok(Ending::Stopped)
    }
}

impl Contained for Run {
    fn marker(&self) -> Option<PathBuf> {
        Some(self.stop.clone())
    }

    fn quiet(&self) -> io::Result<bool> {
        self.process.quiet()
    }

    fn terminate(&self) -> io::Result<()> {
        self.process.terminate()
    }

    #[cfg(target_os = "linux")]
    fn release(self: Arc<Self>) -> io::Result<()> {
        Arc::into_inner(self).map_or(Ok(()), |run| run.process.finish())
    }
}

fn private_folder(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let created = {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    };
    #[cfg(windows)]
    let created = std::fs::create_dir(path);
    match created {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}
