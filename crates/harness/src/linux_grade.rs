use crate::lifecycle::Stage;
use harness_os::LinuxProcess;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

const INIT: &str = r#"
set -eu
[ "$$" -eq 1 ]
state=$1
shift
set -C
: >"$state/judge.ns.ready"
sent=
stop_requested() {
	if [ -z "$sent" ] && [ -f "$state/judge.stop" ] &&
		IFS= read -r word <"$state/judge.stop" && [ "$word" = STOP ]; then
		sent=yes
		/usr/bin/kill -TERM -- -1 2>/dev/null || :
	fi
}
while [ ! -f "$state/judge.ns.go" ]; do
	if [ -f "$state/judge.stop" ]; then exit 78; fi
	/usr/bin/sleep 0.02
done
"$@" &
child=$!
while kill -0 "$child" 2>/dev/null; do
	stop_requested
	/usr/bin/sleep 0.02
done
result=0
wait "$child" || result=$?
active() {
	for entry in /proc/[0-9]*/stat; do
		[ "$entry" != /proc/1/stat ] || continue
		[ -r "$entry" ] || continue
		if IFS= read -r line <"$entry"; then
			case "${line##*) }" in
			Z\ * | X\ *) ;;
			*) return 0 ;;
			esac
		fi
	done
	return 1
}
while active; do
	stop_requested
	/usr/bin/sleep 0.02
done
[ -z "$sent" ] || exit 78
exit "$result"
"#;
const POLL: Duration = Duration::from_millis(10);

pub(super) fn command(program: &Path, dir: &Path) -> Command {
    let mut command = Command::new("/usr/bin/unshare");
    command
        .args([
            "--user",
            "--map-current-user",
            "--pid",
            "--fork",
            "--mount-proc",
            "--kill-child=SIGKILL",
            "--",
        ])
        .args(["/usr/bin/dash", "-c", INIT, "judge-init"])
        .arg(dir)
        .arg(program);
    command
}

pub(super) fn reference_command(
    program: &Path,
    worktree: &Path,
    home: &Path,
    temp: &Path,
    cargo: &Path,
    rustup: &Path,
    snapshot: &Path,
) -> io::Result<Command> {
    use std::os::unix::fs::MetadataExt;
    let ownership = fs::metadata(temp)?;
    let mut command = Command::new("/usr/bin/bwrap");
    command
        .args(["--unshare-user", "--uid"])
        .arg(ownership.uid().to_string())
        .arg("--gid")
        .arg(ownership.gid().to_string())
        .args([
            "--unshare-pid",
            "--unshare-net",
            "--as-pid-1",
            "--die-with-parent",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
            "--ro-bind",
            "/usr",
            "/usr",
            "--ro-bind",
            "/etc",
            "/etc",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
        ]);
    for (path, mode) in [
        (worktree, "--bind"),
        (home, "--bind"),
        (temp, "--bind"),
        (cargo, "--bind"),
        (rustup, "--ro-bind"),
        (snapshot, "--ro-bind"),
    ] {
        if !path.is_absolute() || path.canonicalize()? != path {
            return Err(io::Error::other("Judge mount input is not canonical"));
        }
        command.arg(mode).arg(path).arg(path);
    }
    command
        .arg("--chdir")
        .arg(worktree)
        .arg("--")
        .args(["/usr/bin/dash", "-c", INIT, "judge-init"])
        .arg(temp)
        .arg(program);
    Ok(command)
}

pub(super) fn wait(mut command: Command, stage: &Stage<'_>, temp: &Path) -> io::Result<ExitStatus> {
    let ready = temp.join("judge.ns.ready");
    let go = temp.join("judge.ns.go");
    let stop = temp.join("judge.stop");
    for path in [&ready, &go, &stop] {
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(_) => return Err(io::Error::other("Judge control path already occupied")),
        }
    }
    stage.check()?;
    let child = LinuxProcess::spawn(&mut command)?;
    let mut identity = None;
    let outcome = await_verdict(&child, stage, &ready, &go, &mut identity);
    match outcome {
        Ok(()) => child.reap(),
        Err(error) => {
            let _requested = crate::fixture_stream::request_stop(&stop);
            clean(child, stage.grace(), identity.as_ref())?;
            Err(error)
        }
    }
}

fn await_verdict(
    child: &LinuxProcess,
    stage: &Stage<'_>,
    ready: &Path,
    go: &Path,
    identity: &mut Option<PathBuf>,
) -> io::Result<()> {
    loop {
        stage.check()?;
        if child.exited()? {
            let domain = identity
                .as_ref()
                .ok_or_else(|| io::Error::other("Judge namespace never admitted"))?;
            if domain_active(domain)? {
                return Err(io::Error::other("Judge namespace outlived supervision"));
            }
            return Ok(());
        }
        if identity.is_none() && ready.is_file() {
            let id = establish(child.group_id()?)?;
            OpenOptions::new().write(true).create_new(true).open(go)?;
            *identity = Some(id);
        }
        thread::sleep(POLL);
    }
}

fn establish(supervisor: i32) -> io::Result<PathBuf> {
    let children = fs::read_to_string(format!("/proc/{supervisor}/task/{supervisor}/children"))?;
    let mut entries = children.split_whitespace();
    let Some(pid) = entries.next() else {
        return Err(io::Error::other("Judge namespace init missing"));
    };
    if entries.next().is_some() || pid.parse::<u32>().is_err() {
        return Err(io::Error::other("Unexpected Judge namespace init"));
    }
    let own = fs::read_link("/proc/self/ns/pid")?;
    let observed = fs::read_link(format!("/proc/{pid}/ns/pid"))?;
    if own == observed {
        return Err(io::Error::other("private Judge namespace not established"));
    }
    Ok(observed)
}

fn clean(child: LinuxProcess, grace: Duration, identity: Option<&PathBuf>) -> io::Result<()> {
    let start = Instant::now();
    while start.elapsed() < grace {
        if child.exited().unwrap_or(false)
            && identity.is_some_and(|id| domain_active(id).is_ok_and(|active| !active))
        {
            return child.reap().map(drop);
        }
        thread::sleep(POLL);
    }
    child.terminate()?;
    crate::linux_launch::reap_bounded(child)?;
    let domain = identity.ok_or_else(|| io::Error::other("Judge namespace was not attested"))?;
    let end = Instant::now();
    while domain_active(domain)? {
        if end.elapsed() >= Duration::from_secs(3) {
            return Err(io::Error::other("Judge namespace did not empty"));
        }
        thread::sleep(POLL);
    }
    Ok(())
}

fn domain_active(domain: &Path) -> io::Result<bool> {
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .and_then(|value| value.parse::<u32>().ok())
            .is_none()
        {
            continue;
        }
        match fs::read_link(entry.path().join("ns/pid")) {
            Ok(identity) if identity == domain => return Ok(true),
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}
