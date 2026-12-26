use crate::lifecycle::Lifecycle;
use crate::supervisor::Process;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const START: Duration = Duration::from_secs(10);
const END: Duration = Duration::from_secs(3);
const PAUSE: Duration = Duration::from_millis(5);
const OUTPUT: &str = "family.output";

#[derive(Clone, Copy, Debug)]
pub(super) enum Program {
    Stubborn,
    StubbornParent,
    Cooperative,
}

pub(super) struct Children {
    _process: Arc<Process>,
    output: PathBuf,
    pub(super) stop: PathBuf,
}

impl Children {
    pub(super) fn start(run: &Lifecycle, dir: &Path, program: Program) -> io::Result<Self> {
        let output = dir.join(OUTPUT);
        let stop = dir.join("engine.stop");
        let process = run.launch(Some(stop.clone()), |deadline| {
            let file = OpenOptions::new()
                .append(true)
                .create_new(true)
                .open(&output)?;
            spawn(program, dir, file, deadline)
        })?;
        let children = Self {
            _process: process,
            output,
            stop,
        };
        let limit = Instant::now() + START;
        while !children.text()?.ends_with('\n') {
            if Instant::now() >= limit {
                return Err(io::Error::other("the family did not start"));
            }
            std::thread::sleep(PAUSE);
        }
        assert!(alive(&children.output)?, "rule: the family is alive first");
        Ok(children)
    }

    pub(super) fn text(&self) -> io::Result<String> {
        fs::read_to_string(&self.output)
    }

    pub(super) fn alive(&self) -> io::Result<bool> {
        alive(&self.output)
    }

    pub(super) fn ended(&self) -> io::Result<bool> {
        ended(&self.output)
    }
}

pub(super) struct Release {
    output: PathBuf,
}

impl Release {
    pub(super) fn of(dir: &Path) -> Self {
        Self {
            output: dir.join(OUTPUT),
        }
    }
}

impl Drop for Release {
    fn drop(&mut self) {
        drop(ended(&self.output));
    }
}

fn ended(output: &Path) -> io::Result<bool> {
    let limit = Instant::now() + END;
    while alive(output)? {
        if Instant::now() >= limit {
            return Ok(false);
        }
        std::thread::sleep(PAUSE);
    }
    Ok(true)
}

#[cfg(windows)]
fn alive(output: &Path) -> io::Result<bool> {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARING_VIOLATION: i32 = 32;
    match OpenOptions::new().read(true).share_mode(0).open(output) {
        Ok(_) => Ok(false),
        Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => Ok(true),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn spawn(program: Program, dir: &Path, output: File, _: Instant) -> io::Result<Process> {
    let root = std::env::var("SystemRoot").map_err(io::Error::other)?;
    let system = format!(r"{root}\System32");
    let wait = format!(r"{system}\PING.EXE -n 40 127.0.0.1");
    let shell = format!(r"{system}\cmd.exe");
    let (executable, arguments) = match program {
        Program::Stubborn => (format!(r"{system}\PING.EXE"), wait),
        Program::StubbornParent => (shell, format!("cmd.exe /d /c {wait} & {wait}")),
        Program::Cooperative => (
            shell,
            format!(
                "cmd.exe /d /q /c echo up& for /L %i in (1,1,40) do \
                 if exist engine.stop (echo left& exit) \
                 else {system}\\PING.EXE -n 2 127.0.0.1 >nul"
            ),
        ),
    };
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let cwd = dir.to_str().ok_or(io::ErrorKind::InvalidData)?;
    let cwd = cwd.strip_prefix(r"\\?\").unwrap_or(cwd);
    let epoch = File::create_new(dir.join("family.epoch"))?;
    harness_os::start_windows_wide(
        &wide(&executable),
        &mut wide(&arguments),
        &wide(cwd),
        &wide(&format!("SystemRoot={root}\0")),
        Some(output.into()),
        &epoch,
        || Ok(()),
    )
}

#[cfg(target_os = "linux")]
fn alive(output: &Path) -> io::Result<bool> {
    match File::open(output)?.try_lock() {
        Ok(()) => Ok(false),
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(target_os = "linux")]
fn spawn(program: Program, dir: &Path, output: File, deadline: Instant) -> io::Result<Process> {
    let script = match program {
        Program::Stubborn => "trap '' HUP INT TERM; echo $$; exec sleep 40",
        Program::StubbornParent => "trap '' HUP INT TERM; sh -c 'echo $PPID; exec sleep 40' & wait",
        Program::Cooperative => {
            "echo $$; for turn in $(seq 400); do \
             if [ -e engine.stop ]; then echo left; exit; fi; sleep 0.1; done"
        }
    };
    output.lock()?;
    let mut command = std::process::Command::new("/bin/sh");
    command
        .args(["-c", script])
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(output)
        .stderr(std::process::Stdio::null());
    Process::spawn(&mut command, deadline)
}

#[cfg(target_os = "linux")]
impl Drop for Children {
    fn drop(&mut self) {
        if self.alive().unwrap_or(false)
            && let Ok(text) = self.text()
            && let Some(Ok(group)) = text.lines().next().map(str::parse::<u32>)
        {
            drop(
                std::process::Command::new("/bin/sh")
                    .args(["-c", &format!("kill -s KILL -- -{group}")])
                    .status(),
            );
            drop(self.ended());
        }
    }
}
