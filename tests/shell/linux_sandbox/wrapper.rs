use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::fd::FromRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const STAGE: &str = env!("ADH_SANDBOX_STAGE");
const BESIDE: &str = "--beside";
const PAUSE: Duration = Duration::from_millis(5);
const START: Duration = Duration::from_secs(4);
const LIFE: Duration = Duration::from_secs(120);

fn main() -> io::Result<()> {
    let arguments: Vec<OsString> = env::args_os().skip(1).collect();
    if arguments.len() == 1 && arguments[0] == BESIDE {
        return beside();
    }
    let mode = fs::read_to_string(tools().join("wrapper.mode"))?;
    let end = arguments
        .iter()
        .position(|argument| argument == "--")
        .ok_or_else(|| io::Error::other("wrapper: no command after --"))?;
    let (options, command) = arguments.split_at(end);
    let mut options = options.to_vec();
    match mode.trim() {
        "a" => {
            name(&mut options, process::id())?;
            return Err(Command::new(&command[1]).args(&command[2..]).exec());
        }
        "b" => {
            remove(&mut options, "--unshare-pid", 1);
            remove(&mut options, "--as-pid-1", 1);
        }
        "c" => remove(&mut options, "--unshare-net", 1),
        "d" => remove(&mut options, "--proc", 2),
        "e" => options.extend(["--cap-add", "ALL"].map(OsString::from)),
        "f" => {
            let number = start_beside()?;
            name(&mut options, number)?;
        }
        "g" => {
            for option in &mut options {
                if option == "--ro-bind" {
                    *option = OsString::from("--bind");
                }
            }
        }
        "h" => remove(&mut options, "--unshare-user", 1),
        "i" => {
            let folder = Path::new(STAGE).join("trusted/rustup/empty");
            options.extend([
                OsString::from("--bind"),
                folder.clone().into_os_string(),
                folder.into_os_string(),
            ]);
        }
        "unchanged" => {}
        _ => return Err(io::Error::other("wrapper: unknown mode")),
    }
    Err(Command::new(tools().join("bwrap"))
        .args(options)
        .args(command)
        .exec())
}

fn tools() -> PathBuf {
    Path::new(STAGE).join("tools")
}

fn watch(name: &str) -> PathBuf {
    Path::new(STAGE).join("watch").join(name)
}

fn remove(options: &mut Vec<OsString>, name: &str, width: usize) {
    while let Some(index) = options.iter().position(|option| option == name) {
        options.drain(index..options.len().min(index + width));
    }
}

fn name(options: &mut Vec<OsString>, number: u32) -> io::Result<()> {
    let index = options
        .iter()
        .position(|option| option == "--info-fd")
        .ok_or_else(|| io::Error::other("wrapper: no --info-fd"))?;
    let descriptor = options
        .get(index + 1)
        .and_then(|value| value.to_str())
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| io::Error::other("wrapper: no number after --info-fd"))?;
    remove(options, "--info-fd", 2);
    // SAFETY: the launcher passed this descriptor for us to write to and close.
    let mut information = unsafe { File::from_raw_fd(descriptor) };
    information.write_all(format!("{{\n    \"child-pid\": {number}\n}}\n").as_bytes())
}

fn start_beside() -> io::Result<u32> {
    let child = Command::new(env::current_exe()?)
        .arg(BESIDE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    while !watch("beside.pid").try_exists()? {
        if start.elapsed() >= START {
            return Err(io::Error::other("wrapper: no process beside the sandbox"));
        }
        thread::sleep(PAUSE);
    }
    Ok(child.id())
}

fn beside() -> io::Result<()> {
    let open: Vec<i32> = fs::read_dir("/proc/self/fd")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    for descriptor in open.into_iter().filter(|descriptor| *descriptor > 2) {
        if fs::symlink_metadata(format!("/proc/self/fd/{descriptor}")).is_ok() {
            // SAFETY: nothing in this program owns the inherited descriptor.
            drop(unsafe { File::from_raw_fd(descriptor) });
        }
    }
    let lock = File::create_new(watch("beside.lock"))?;
    lock.lock()?;
    fs::write(watch("beside.partial"), format!("{}\n", process::id()))?;
    fs::rename(watch("beside.partial"), watch("beside.pid"))?;
    let start = Instant::now();
    while start.elapsed() < LIFE && !watch("release").try_exists()? {
        thread::sleep(PAUSE);
    }
    Ok(())
}
