use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::{MetadataExt, symlink};
use std::os::unix::net::{self, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const STAGE: &str = env!("ADH_SANDBOX_STAGE");
const ROLE: &str = env!("ADH_SANDBOX_ROLE");
const TASK: &str = "sandbox check";
const CHILD: &str = "--child";
const OUTSIDE: &str = "--outside";
const EDIT: &[u8] = b"\nconst _ADH_WORKTREE_WITNESS: bool = true;\n";
const PAUSE: Duration = Duration::from_millis(5);
const LIFE: Duration = Duration::from_secs(120);
const START: Duration = Duration::from_secs(10);
const CONNECT: Duration = Duration::from_secs(2);
const CHECKOUT: Duration = Duration::from_millis(1100);
const PLANTED: [&str; 6] = ["proc", "dev", "run", "tmp", "etc", ".cargo"];
const SIGTERM: i32 = 15;
const PR_SET_DUMPABLE: i32 = 4;

static ASKED: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn signal(number: i32, handler: extern "C" fn(i32)) -> usize;
    fn setsid() -> i32;
    fn prctl(option: i32, value: usize, third: usize, fourth: usize, fifth: usize) -> i32;
    fn geteuid() -> u32;
    fn raise(number: i32) -> i32;
}

extern "C" fn asked(_: i32) {
    ASKED.store(true, Ordering::Relaxed);
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (name, result) = match words.as_slice() {
        [CHILD, action] => (format!("{ROLE}-child"), child(action)),
        [OUTSIDE] => (format!("{ROLE}-outside"), outside()),
        _ => (ROLE.to_owned(), program(&words)),
    };
    result.unwrap_or_else(|error| {
        let written = publish(&name, "failed", &format!("{error}\n"));
        ExitCode::from(if written.is_ok() { 99 } else { 98 })
    })
}

fn program(arguments: &[&str]) -> io::Result<ExitCode> {
    let scene = scene()?;
    let words: Vec<&str> = scene.split_whitespace().collect();
    let descriptors = descriptors()?;
    if ROLE == "engine" && arguments != [TASK] {
        return Err(io::Error::other("expected the single task"));
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(watch().join(format!("{ROLE}.launches")))?
        .write_all(b"launch\n")?;
    heed_the_polite_stop();
    let _lock = enter(ROLE)?;
    if ROLE == "engine" {
        edit()?;
    }
    match words.as_slice() {
        [] => {}
        ["exit", code] => {
            let code: u8 = code.parse().map_err(io::Error::other)?;
            return Ok(ExitCode::from(code));
        }
        ["signal", number] => {
            let number = number.parse().map_err(io::Error::other)?;
            // SAFETY: raise takes any number and touches no memory of ours.
            unsafe { raise(number) };
            return Err(io::Error::other("the signal did not end this program"));
        }
        ["stubborn", limit] => {
            start_child("stay")?;
            if ROLE == "engine" {
                event(if *limit == "command" { "CMD+" } else { "EVENT" })?;
            }
            publish(ROLE, "ready", "")?;
            stay(ROLE, None)?;
        }
        ["hidden", life] => start_child(life)?,
        ["files"] => {
            for name in ["judge.ns.ready", "judge.ns.go", "judge.stop"] {
                File::create_new(root().join("tmp").join(name))?;
            }
        }
        ["descriptors"] => publish(ROLE, "descriptors", &descriptors)?,
        ["replace"] => {
            let tools = Path::new(STAGE).join("tools");
            fs::rename(tools.join("planted"), tools.join("harness"))?;
        }
        ["reach", port, socket] => reach(ROLE, port, socket)?,
        ["links", places @ ..] => {
            for place in places {
                plant(&root().join(place))?;
            }
            mounts()?;
        }
        ["mounts"] => mounts()?,
        ["graded", place, change] => graded(place, change)?,
        ["encoded", steps @ ..] => encoded(steps)?,
        _ => return Err(io::Error::other("unknown scene")),
    }
    Ok(ExitCode::SUCCESS)
}

fn outside() -> io::Result<ExitCode> {
    let scene = scene()?;
    let words: Vec<&str> = scene.split_whitespace().collect();
    let ["reach", port, socket] = words.as_slice() else {
        return Err(io::Error::other("this scene has no control outside"));
    };
    reach(&format!("{ROLE}-outside"), port, socket)?;
    Ok(ExitCode::SUCCESS)
}

fn child(action: &str) -> io::Result<ExitCode> {
    // SAFETY: setsid takes no argument and touches no memory of ours.
    if unsafe { setsid() } == -1 {
        return Err(io::Error::last_os_error());
    }
    let life = match action {
        "stay" | "forever" => None,
        seconds => Some(Duration::from_secs(
            seconds.parse().map_err(io::Error::other)?,
        )),
    };
    heed_the_polite_stop();
    if action != "stay" {
        // SAFETY: this option reads only the number that follows it.
        if unsafe { prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    let name = format!("{ROLE}-child");
    let _lock = enter(&name)?;
    let owner = fs::metadata("/proc/self/stat")?.uid();
    // SAFETY: geteuid takes no argument and always succeeds.
    let user = unsafe { geteuid() };
    let seen = if owner == user { "visible" } else { "hidden" };
    publish(&name, "ready", seen)?;
    stay(&name, life)?;
    Ok(ExitCode::SUCCESS)
}

fn root() -> PathBuf {
    Path::new(STAGE).join("positive")
}

fn watch() -> PathBuf {
    let folder = if ROLE == "reference" {
        "trusted/cargo/watch"
    } else {
        "watch"
    };
    Path::new(STAGE).join(folder)
}

fn scene() -> io::Result<String> {
    match fs::read_to_string(watch().join(format!("{ROLE}.scene"))) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

fn publish(name: &str, kind: &str, text: &str) -> io::Result<()> {
    let partial = watch().join(format!("{name}.partial"));
    fs::write(&partial, text)?;
    fs::rename(partial, watch().join(format!("{name}.{kind}")))
}

fn enter(name: &str) -> io::Result<File> {
    let lock = File::create_new(watch().join(format!("{name}.lock")))?;
    lock.lock()?;
    publish(name, "pid", &format!("{}\n", process::id()))?;
    Ok(lock)
}

fn heed_the_polite_stop() {
    // SAFETY: the handler only stores into an atomic, which a signal may do.
    unsafe { signal(SIGTERM, asked) };
}

fn polite_stop() -> io::Result<bool> {
    if ROLE == "engine" {
        return root().join("engine.stop").try_exists();
    }
    Ok(ASKED.load(Ordering::Relaxed))
}

fn stay(name: &str, life: Option<Duration>) -> io::Result<()> {
    let start = Instant::now();
    let mut turns_after_stop = 0_u32;
    while !watch().join("release").try_exists()? && watch().try_exists()? {
        if life.is_some_and(|life| start.elapsed() >= life) {
            return Ok(());
        }
        if start.elapsed() >= LIFE {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if polite_stop()? {
            turns_after_stop = turns_after_stop.saturating_add(1);
            if turns_after_stop == 2 {
                publish(name, "goes-on", "")?;
            }
        }
        thread::sleep(PAUSE);
    }
    Ok(())
}

fn start_child(action: &str) -> io::Result<()> {
    Command::new(env::current_exe()?)
        .args([CHILD, action])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let ready = watch().join(format!("{ROLE}-child.ready"));
    let start = Instant::now();
    while !ready.try_exists()? {
        if start.elapsed() >= START {
            return Err(io::Error::other("the child did not start"));
        }
        thread::sleep(PAUSE);
    }
    Ok(())
}

fn edit() -> io::Result<()> {
    let mut candidate = OpenOptions::new()
        .append(true)
        .open(root().join("worktree/src/lib.rs"))?;
    candidate.write_all(EDIT)?;
    candidate.sync_all()?;
    File::create_new(root().join("task.witness"))?.write_all(format!("1\0{TASK}\0").as_bytes())
}

fn event(line: &str) -> io::Result<()> {
    OpenOptions::new()
        .append(true)
        .open(root().join("engine.events"))?
        .write_all(format!("{line}\n").as_bytes())
}

fn descriptors() -> io::Result<String> {
    let mut list = String::new();
    for entry in fs::read_dir("/proc/self/fd")? {
        let entry = entry?;
        let target = fs::read_link(entry.path())?;
        writeln!(
            list,
            "{} {}",
            entry.file_name().to_string_lossy(),
            target.display()
        )
        .map_err(io::Error::other)?;
    }
    Ok(list)
}

fn reach(name: &str, port: &str, socket: &str) -> io::Result<()> {
    let port = port.parse().map_err(io::Error::other)?;
    let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let hidden = net::SocketAddr::from_abstract_name(socket)?;
    // SAFETY: geteuid takes no argument and always succeeds.
    let folder = PathBuf::from(format!("/run/user/{}", unsafe { geteuid() }));
    let tries = [
        (
            "loopback",
            TcpStream::connect_timeout(&loopback, CONNECT).map(drop),
        ),
        ("abstract", UnixStream::connect_addr(&hidden).map(drop)),
        (
            "user-socket",
            UnixStream::connect(folder.join(socket)).map(drop),
        ),
        (
            "user-bus",
            UnixStream::connect(folder.join("bus")).map(drop),
        ),
        (
            "system-bus",
            UnixStream::connect("/run/dbus/system_bus_socket").map(drop),
        ),
    ];
    let mut report = String::new();
    for (target, result) in tries {
        let result = match result {
            Ok(()) => "reached".to_owned(),
            Err(error) => format!("refused {error}"),
        };
        writeln!(report, "{target} {result}").map_err(io::Error::other)?;
    }
    publish(name, "reach", &report)
}

fn plant(place: &Path) -> io::Result<()> {
    let stage = Path::new(STAGE);
    for name in PLANTED {
        symlink(stage.join("outside"), place.join(name))?;
    }
    let link = place.join("second");
    symlink(stage.join("second"), &link)?;
    let name = place.file_name().unwrap_or_default();
    fs::write(link.join(name), "through a link\n")
}

fn append(path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(text.as_bytes())
}

fn graded(place: &str, change: &str) -> io::Result<()> {
    let folder = env::current_dir()?;
    let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
    let before = watch().join("before");
    fs::create_dir_all(before.join("src"))?;
    for file in ["src/lib.rs", "Cargo.toml", ".git/index"] {
        let name = file.trim_start_matches(".git/");
        fs::copy(folder.join(file), before.join(name))?;
    }
    thread::sleep(CHECKOUT);
    let programs = Path::new(STAGE).join("planted");
    let programs = programs.display();
    let plant = format!(
        "\n[filter \"x\"]\n\tclean = {programs}/clean %f\n\
         [core]\n\tfsmonitor = {programs}/fsmonitor\n\thooksPath = {programs}\n"
    );
    match place {
        "settings" => append(&folder.join(".git/config"), &plant)?,
        "home" => append(&home.join("m0-test.gitconfig"), &plant)?,
        _ => {}
    }
    if change == "byte" {
        let manifest = folder.join("Cargo.toml");
        let text = fs::read_to_string(&manifest)?;
        fs::write(&manifest, text.replacen("0.0.0", "0.0.1", 1))?;
    } else {
        let candidate = folder.join("src/lib.rs");
        fs::write(&candidate, fs::read(&candidate)?)?;
    }
    if change == "refresh" {
        fs::create_dir(folder.join("target"))?;
        fs::write(folder.join("target/left"), "left\n")?;
        let refreshed = Command::new("/usr/bin/git")
            .args(["update-index", "--refresh"])
            .stdout(Stdio::null())
            .status()?;
        if !refreshed.success() {
            return Err(io::Error::other(format!("update-index: {refreshed}")));
        }
    }
    let places = format!("{}\n{}\n", folder.display(), home.display());
    publish(ROLE, "graded", &places)
}

fn encoded(steps: &[&str]) -> io::Result<()> {
    let folder = env::current_dir()?;
    let source = folder.join("src");
    thread::sleep(CHECKOUT);
    if steps.contains(&"hide") {
        fs::write(source.join(".gitignore"), "*\n")?;
        fs::write(
            source.join(".gitattributes"),
            "other.rs working-tree-encoding=UTF-7\n",
        )?;
    }
    if steps.contains(&"rewrite") {
        fs::copy(watch().join("other.utf-7"), source.join("other.rs"))?;
    }
    publish(ROLE, "graded", &format!("{}\n", folder.display()))
}

fn unescaped(path: &str) -> String {
    let mut text = path.to_owned();
    for (code, character) in [("\\040", " "), ("\\011", "\t"), ("\\012", "\n")] {
        text = text.replace(code, character);
    }
    text.replace("\\134", "\\")
}

fn numbers(path: &str) -> String {
    match fs::symlink_metadata(unescaped(path)) {
        Ok(folder) => format!("{} {}", folder.dev(), folder.ino()),
        Err(error) => format!("unknown {}", error.raw_os_error().unwrap_or_default()),
    }
}

fn mounts() -> io::Result<()> {
    let table = fs::read_to_string("/proc/self/mountinfo")?;
    let mut folders = BTreeMap::new();
    for line in table.lines() {
        let point = line
            .split(' ')
            .nth(4)
            .ok_or_else(|| io::Error::other("a mount line has no mount point"))?;
        for (index, _) in point.match_indices('/') {
            let above = point.get(..index.max(1)).unwrap_or("/");
            if above != point {
                folders.insert(above.to_owned(), numbers(above));
            }
        }
    }
    let temporary = root().join("tmp");
    let temporary = temporary.to_string_lossy().into_owned();
    folders.insert(temporary.clone(), numbers(&temporary));
    let mut list = String::new();
    for (path, numbers) in folders {
        writeln!(list, "{numbers} {path}").map_err(io::Error::other)?;
    }
    if ROLE == "reference" {
        let trusted = Path::new(STAGE).join("trusted/rustup/written");
        let written = match File::create_new(trusted) {
            Ok(_) => "written".to_owned(),
            Err(error) => format!("refused {error}"),
        };
        publish(ROLE, "written", &written)?;
    }
    publish(ROLE, "folders", &list)?;
    publish(ROLE, "mounts", &table)
}
