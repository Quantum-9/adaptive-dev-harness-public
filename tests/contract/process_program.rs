use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const PAUSE: Duration = Duration::from_millis(10);
const LIFE: Duration = Duration::from_secs(120);
const FAILURE: u8 = 99;
const CHILD: &str = "child";

fn main() -> ExitCode {
    let arguments: Vec<OsString> = env::args_os().skip(1).collect();
    let [watch, stop, name, action @ ..] = arguments.as_slice() else {
        return ExitCode::from(FAILURE);
    };
    let actor = Actor {
        watch: Path::new(watch),
        stop: Path::new(stop),
        name,
    };
    actor
        .perform(action)
        .or_else(|error| {
            actor.publish("failed", &format!("{error}\n"))?;
            Ok::<_, io::Error>(ExitCode::from(FAILURE))
        })
        .unwrap_or(ExitCode::from(FAILURE))
}

struct Actor<'a> {
    watch: &'a Path,
    stop: &'a Path,
    name: &'a OsStr,
}

impl Actor<'_> {
    fn perform(&self, action: &[OsString]) -> io::Result<ExitCode> {
        let inherited = descriptors()?;
        let lock = File::create_new(self.file("lock"))?;
        lock.lock()?;
        self.publish("pid", &format!("{}\n", process::id()))?;
        let words: Vec<&str> = action.iter().filter_map(|word| word.to_str()).collect();
        match words.as_slice() {
            ["exit", code] => {
                let code: u8 = code.parse().map_err(io::Error::other)?;
                self.hold("go")?;
                Ok(ExitCode::from(code))
            }
            ["signal", signal] => {
                self.hold("go")?;
                Err(end_by(&format!("kill -{signal} $$"), lock))
            }
            ["signal-group", signal] => {
                self.hold("go")?;
                Err(end_by(&format!("kill -{signal} 0"), lock))
            }
            ["outlive-group", code] => {
                self.hold("go")?;
                let script = format!(
                    "sleep 60 & trap '' TERM; kill -TERM 0 || exit {FAILURE}; \
                     wait $!; [ $? -eq 143 ] || exit {FAILURE}; exit {code}"
                );
                Err(end_by(&script, lock))
            }
            ["inspect"] => {
                self.publish("descriptors", &inherited)?;
                self.publish("init", &init()?)?;
                self.hold("go")?;
                Ok(ExitCode::SUCCESS)
            }
            ["stay"] => self.stay(),
            ["parent"] => {
                self.attempt(&mut self.child("stay")?)?;
                self.stay()
            }
            ["orphan"] => {
                self.attempt(&mut self.child("stay")?)?;
                self.hold("go")?;
                Ok(ExitCode::SUCCESS)
            }
            ["leaver"] => {
                self.attempt(&mut self.escape()?)?;
                self.stay()
            }
            ["escaped"] => {
                self.publish("session", session()?)?;
                self.stay()
            }
            _ => Err(io::Error::other("unknown action")),
        }
    }

    fn file(&self, kind: &str) -> PathBuf {
        let mut name = self.name.to_owned();
        name.push(".");
        name.push(kind);
        self.watch.join(name)
    }

    fn publish(&self, kind: &str, text: &str) -> io::Result<()> {
        let partial = self.file("partial");
        fs::write(&partial, text)?;
        fs::rename(partial, self.file(kind))
    }

    fn hold(&self, signal: &str) -> io::Result<()> {
        let start = Instant::now();
        while !self.file(signal).try_exists()? && !self.released()? {
            within_life(start)?;
            thread::sleep(PAUSE);
        }
        Ok(())
    }

    fn stay(&self) -> io::Result<ExitCode> {
        let start = Instant::now();
        let mut turns_after_stop = 0_u32;
        while !self.released()? {
            within_life(start)?;
            if self.stop.try_exists()? {
                turns_after_stop += 1;
                match turns_after_stop {
                    1 => self.publish("saw-stop", "")?,
                    2 => self.publish("goes-on", "")?,
                    _ => {}
                }
            }
            thread::sleep(PAUSE);
        }
        Ok(ExitCode::SUCCESS)
    }

    fn released(&self) -> io::Result<bool> {
        Ok(self.watch.join("release").try_exists()? || !self.watch.try_exists()?)
    }

    fn child(&self, action: &str) -> io::Result<Command> {
        let mut command = Command::new(env::current_exe()?);
        self.describe(&mut command, action);
        Ok(command)
    }

    fn describe(&self, command: &mut Command, action: &str) {
        command.args([self.watch, self.stop]).args([CHILD, action]);
    }

    #[cfg(target_os = "linux")]
    fn escape(&self) -> io::Result<Command> {
        let mut command = Command::new("/usr/bin/setsid");
        command.arg(env::current_exe()?);
        self.describe(&mut command, "escaped");
        Ok(command)
    }

    #[cfg(target_os = "macos")]
    fn escape(&self) -> io::Result<Command> {
        use std::os::unix::process::CommandExt;
        let mut command = self.child("escaped")?;
        command.process_group(0);
        Ok(command)
    }

    #[cfg(windows)]
    fn escape(&self) -> io::Result<Command> {
        use std::os::windows::process::CommandExt;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let mut command = self.child("escaped")?;
        command.creation_flags(CREATE_BREAKAWAY_FROM_JOB);
        Ok(command)
    }

    fn attempt(&self, command: &mut Command) -> io::Result<()> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match command.spawn() {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                self.publish("refused", &format!("{error}\n"))
            }
            Err(error) => Err(error),
        }
    }
}

fn within_life(start: Instant) -> io::Result<()> {
    if start.elapsed() >= LIFE {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(())
}

fn session() -> io::Result<&'static str> {
    if !cfg!(target_os = "linux") {
        return Ok("left");
    }
    let stat = fs::read_to_string("/proc/self/stat")?;
    let own = process::id().to_string();
    let fields: Vec<&str> = stat
        .rsplit(')')
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    Ok(match fields.as_slice() {
        [_, _, group, session, ..] if *group == own && *session == own => "left",
        _ => "stayed",
    })
}

fn descriptors() -> io::Result<String> {
    if !cfg!(target_os = "linux") {
        return Ok(String::new());
    }
    let mut list = Vec::new();
    for entry in fs::read_dir("/proc/self/fd")? {
        let path = entry?.path();
        let target = fs::read_link(&path)?;
        list.push(format!("{} {}\n", path.display(), target.display()));
    }
    list.sort();
    Ok(list.concat())
}

fn init() -> io::Result<String> {
    let space = fs::read_link("/proc/self/ns/pid")?;
    let own = File::open("/proc/self/fd/0").is_ok();
    let listed = fs::read_dir("/proc/1/fd").is_ok();
    let opened = (0..1024).any(|number| File::open(format!("/proc/1/fd/{number}")).is_ok());
    let traced = File::options()
        .read(true)
        .write(true)
        .open("/proc/1/mem")
        .is_ok();
    Ok(format!(
        "{}\nown {own}\nlisted {listed}\nopened {opened}\ntraced {traced}\n",
        space.display()
    ))
}

#[cfg(unix)]
fn end_by(script: &str, lock: File) -> io::Error {
    use std::os::unix::process::CommandExt;
    Command::new("/bin/sh")
        .args(["-c", script])
        .stdin(lock)
        .exec()
}

#[cfg(not(unix))]
fn end_by(_: &str, _: File) -> io::Error {
    io::ErrorKind::Unsupported.into()
}
