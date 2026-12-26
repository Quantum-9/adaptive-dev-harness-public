use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

const REAL_GIT: &str = env!("ADH_PROOF_REAL_GIT");
const CASE: &str = env!("ADH_PROOF_CASE");
const POSITIVE: &str = env!("ADH_PROOF_POSITIVE");
const BARRIER: &str = env!("ADH_PROOF_BARRIER");
const DESCENDANT: &str = "--adh-proof-descendant";
const HOLD_LIMIT: Duration = Duration::from_secs(60);

fn main() -> io::Result<()> {
    let arguments: Vec<OsString> = env::args_os().skip(1).collect();
    if arguments.len() == 1 && arguments[0] == DESCENDANT {
        return hold("descendant.release");
    }
    if !barrier("armed").exists() {
        return forward(&arguments);
    }
    claim("first.entered")?;
    record(&arguments)?;
    let (target, command) = invocation(&arguments)?;
    if CASE == "blocked-git"
        && command == ["rev-parse", "--show-object-format"]
        && addresses(&target, "repo")
        && Path::new(POSITIVE).join("task.witness").exists()
        && claim("git.claimed")?
    {
        let child = Command::new(env::current_exe()?).arg(DESCENDANT).spawn()?;
        publish(
            "git.blocked",
            &format!("{}\n{}\n", process::id(), child.id()),
        )?;
        hold("git.release")?;
        return Err(io::Error::other("blocked Git helper left its barrier"));
    }
    if matches!(
        CASE,
        "final-write" | "control" | "judge-write" | "rustfmt-unparsable" | "rustfmt-not-utf8"
    ) && command == ["status", "--porcelain=v1", "-z", "--untracked-files=all"]
        && addresses(&target, "judge-replay")
        && Path::new(POSITIVE).join("tmp/judge-input.receipt").exists()
    {
        let status = Command::new(REAL_GIT).args(&arguments).status()?;
        if status.success() && !claim("status.first")? && claim("status.second")? {
            publish("status.paused", &format!("{}\n", process::id()))?;
            hold("status.release")?;
        }
        finish(status);
    }
    forward(&arguments)
}

fn barrier(name: &str) -> PathBuf {
    Path::new(BARRIER).join(name)
}

fn claim(name: &str) -> io::Result<bool> {
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(barrier(name))
    {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

fn publish(name: &str, content: &str) -> io::Result<()> {
    let partial = barrier(&format!("{name}.partial"));
    fs::write(&partial, content)?;
    fs::rename(partial, barrier(name))
}

fn record(arguments: &[OsString]) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(barrier("calls.log"))?
        .write_all(format!("{} {arguments:?}\n", process::id()).as_bytes())
}

fn hold(release: &str) -> io::Result<()> {
    let start = Instant::now();
    while !barrier(release).exists() {
        if barrier("abort").exists() {
            return Err(io::Error::other("driver aborted the barrier"));
        }
        if start.elapsed() >= HOLD_LIMIT {
            claim("hold.expired")?;
            return Err(io::Error::other("barrier hold expired"));
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

fn addresses(target: &Path, name: &str) -> bool {
    matches!(
        (target.canonicalize(), Path::new(POSITIVE).join(name).canonicalize()),
        (Ok(actual), Ok(expected)) if actual == expected
    )
}

fn invocation(arguments: &[OsString]) -> io::Result<(PathBuf, &[OsString])> {
    let mut directory = env::current_dir()?;
    let mut tree = env::var_os("GIT_WORK_TREE").map(PathBuf::from);
    let mut repository = env::var_os("GIT_DIR").map(PathBuf::from);
    let mut index = 0;
    while let Some(argument) = arguments.get(index) {
        let text = argument.to_string_lossy();
        if !text.starts_with('-') {
            break;
        }
        let operand = arguments.get(index + 1);
        let mut width = 1;
        match text.as_ref() {
            "-C" => {
                if let Some(value) = operand {
                    directory.push(value);
                }
                width = 2;
            }
            "--work-tree" => {
                tree = operand.map(PathBuf::from);
                width = 2;
            }
            "--git-dir" => {
                repository = operand.map(PathBuf::from);
                width = 2;
            }
            "-c" | "--namespace" | "--config-env" | "--attr-source" | "--super-prefix" => {
                width = 2;
            }
            option => {
                if let Some(value) = option.strip_prefix("--work-tree=") {
                    tree = Some(PathBuf::from(value));
                } else if let Some(value) = option.strip_prefix("--git-dir=") {
                    repository = Some(PathBuf::from(value));
                }
            }
        }
        index += width;
    }
    let target = match (tree, repository) {
        (Some(tree), _) => directory.join(tree),
        (None, Some(repository)) => {
            let mut path = directory.join(repository);
            if path.ends_with(".git") {
                path.pop();
            }
            path
        }
        (None, None) => directory,
    };
    Ok((target, &arguments[index.min(arguments.len())..]))
}

#[cfg(unix)]
fn forward(arguments: &[OsString]) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    Err(Command::new(REAL_GIT).args(arguments).exec())
}

#[cfg(not(unix))]
fn forward(arguments: &[OsString]) -> io::Result<()> {
    finish(Command::new(REAL_GIT).args(arguments).status()?)
}

fn finish(status: ExitStatus) -> ! {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            process::exit(128 + signal);
        }
    }
    process::exit(status.code().unwrap_or(1))
}
