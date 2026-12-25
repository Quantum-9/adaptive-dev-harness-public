use crate::containment::Ending;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::thread;

pub(crate) const ENTRY: &str = "sandbox-init";
pub(crate) const SEALED: &str = "sealed";
pub(crate) const OPEN: &str = "open";
pub(crate) const LOGGED: &str = "logged";
pub(crate) const ANSWER: u8 = b'?';
pub(crate) const GO: u8 = b'!';
pub(crate) const TERM: u8 = b'.';
pub(crate) const HIDDEN: [&str; 2] = ["/run/user", "/run/dbus"];

struct Place {
    sealed: bool,
    path: PathBuf,
}

struct Order {
    outside: [OsString; 3],
    logged: bool,
    places: Vec<Place>,
    program: OsString,
    arguments: Vec<OsString>,
}

impl Order {
    fn read(mut words: impl Iterator<Item = OsString>) -> Option<Self> {
        let outside = [words.next()?, words.next()?, words.next()?];
        let logged = words.next()? == LOGGED;
        let mut places = Vec::new();
        loop {
            let word = words.next()?;
            if word == "--" {
                break;
            }
            places.push(Place {
                sealed: word == SEALED,
                path: words.next()?.into(),
            });
        }
        Some(Self {
            outside,
            logged,
            places,
            program: words.next()?,
            arguments: words.collect(),
        })
    }

    fn fault(&self) -> &'static str {
        let [process, user, network] = &self.outside;
        let mounts = mounts().unwrap_or_default();
        [
            (
                std::process::id() == 1 && separate("pid", process),
                "not process 1 of a new PID namespace",
            ),
            (separate("user", user), "user namespace shared"),
            (
                network.is_empty() || separate("net", network),
                "network namespace shared",
            ),
            (
                fs::read_link("/proc/self").is_ok_and(|name| name == Path::new("1")),
                "/proc belongs to another namespace",
            ),
            (without_rights().unwrap_or(false), "rights left"),
            (HIDDEN.into_iter().all(empty), "hidden folder visible"),
            (self.as_asked(&mounts), "mounts differ"),
            (
                !mounts.iter().any(|mount| self.leaks(mount)),
                "writable mount below a read-only place",
            ),
        ]
        .into_iter()
        .find_map(|(holds, fault)| (!holds).then_some(fault))
        .unwrap_or_default()
    }

    fn as_asked(&self, mounts: &[Mount]) -> bool {
        self.places.iter().all(|place| {
            mounts.iter().any(|mount| {
                mount.point == place.path
                    && !(place.sealed && mount.writable)
                    && visible(&mount.point).is_ok_and(|id| id == mount.id)
            })
        }) && mounts
            .iter()
            .all(|mount| mount.point == Path::new("/") || self.around(&mount.point).is_some())
    }

    fn around(&self, point: &Path) -> Option<&Place> {
        self.places
            .iter()
            .filter(|place| point.starts_with(&place.path))
            .max_by_key(|place| place.path.as_os_str().len())
    }

    fn leaks(&self, mount: &Mount) -> bool {
        mount.writable
            && self.around(&mount.point).is_some_and(|place| place.sealed)
            && visible(&mount.point).is_ok_and(|id| id == mount.id)
    }

    fn start(&self) -> io::Result<Child> {
        let errors = if self.logged {
            Stdio::from(io::stdout().as_fd().try_clone_to_owned()?)
        } else {
            Stdio::null()
        };
        Command::new(&self.program)
            .args(&self.arguments)
            .env_remove("PWD")
            .process_group(0)
            .stdin(Stdio::null())
            .stderr(errors)
            .spawn()
    }
}

struct Mount {
    id: String,
    point: PathBuf,
    writable: bool,
}

fn mounts() -> io::Result<Vec<Mount>> {
    fs::read_to_string("/proc/self/mountinfo")?
        .lines()
        .map(|line| {
            let (mount, source) = line.split_once(" - ")?;
            let mut fields = mount.split(' ');
            let id = fields.next()?.to_owned();
            let point = PathBuf::from(plain(fields.nth(3)?)?);
            let sealed = [fields.next()?, source.rsplit(' ').next()?]
                .iter()
                .any(|options| options.split(',').any(|option| option == "ro"));
            Some(Mount {
                id,
                point,
                writable: !sealed,
            })
        })
        .collect::<Option<_>>()
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn plain(field: &str) -> Option<OsString> {
    use std::os::unix::ffi::OsStringExt;
    let mut parts = field.split('\\');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (code, rest) = part.split_at_checked(3)?;
        bytes.push(u8::from_str_radix(code, 8).ok()?);
        bytes.extend(rest.as_bytes());
    }
    Some(OsString::from_vec(bytes))
}

fn visible(point: &Path) -> io::Result<String> {
    const O_PATH: i32 = 0x0020_0000;
    let open = |path: &Path| {
        OpenOptions::new()
            .read(true)
            .custom_flags(O_PATH)
            .open(path)
    };
    let file = match open(&point.join(".")) {
        Err(error) if error.kind() == io::ErrorKind::NotADirectory => open(point),
        entered => entered,
    }?;
    fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))?
        .lines()
        .find_map(|line| line.strip_prefix("mnt_id:"))
        .map(|id| id.trim().to_owned())
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn separate(kind: &str, outside: &OsString) -> bool {
    fs::read_link(format!("/proc/self/ns/{kind}")).is_ok_and(|inside| inside != Path::new(outside))
}

fn without_rights() -> io::Result<bool> {
    let status = fs::read_to_string("/proc/self/status")?;
    let value = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .map(|value| value.trim_matches([':', '\t', '0']))
    };
    Ok(["CapInh", "CapPrm", "CapEff", "CapAmb"]
        .into_iter()
        .all(|name| value(name) == Some(""))
        && value("NoNewPrivs") == Some("1"))
}

fn empty(folder: &str) -> bool {
    match fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

enum Event {
    Term,
    Closed,
    Ended(io::Result<Ending>),
}

pub(crate) fn run(words: impl Iterator<Item = OsString>) -> io::Result<ExitCode> {
    let order = Order::read(words).ok_or(io::ErrorKind::InvalidInput)?;
    let fault = order.fault();
    harness_os::guard_init()?;
    let mut channel = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    hear(&mut channel, ANSWER)?;
    channel.write_all(format!("{fault}\n").as_bytes())?;
    hear(&mut channel, GO)?;
    let first = match order.start() {
        Ok(child) => child.id(),
        Err(error) => {
            channel.write_all(format!("{error}\n").as_bytes())?;
            return Ok(ExitCode::FAILURE);
        }
    };
    channel.write_all(b"\n")?;
    let (asks, events) = mpsc::channel();
    let ends = asks.clone();
    let mut control = channel.try_clone()?;
    thread::spawn(move || {
        while hear(&mut control, TERM).is_ok() && asks.send(Event::Term).is_ok() {}
        drop(asks.send(Event::Closed));
    });
    thread::spawn(move || drop(ends.send(Event::Ended(outlast(first)))));
    let mut asked = false;
    loop {
        match events.recv().map_err(io::Error::other)? {
            Event::Term if asked => (),
            Event::Term => {
                asked = true;
                drop(harness_os::ask_all_to_end());
            }
            Event::Closed => return Ok(ExitCode::FAILURE),
            Event::Ended(ending) => {
                channel.write_all(format!("{}\n", ending?).as_bytes())?;
                return Ok(ExitCode::SUCCESS);
            }
        }
    }
}

fn hear(channel: &mut UnixStream, expected: u8) -> io::Result<()> {
    let mut word = [0];
    channel.read_exact(&mut word)?;
    (word == [expected])
        .then_some(())
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn outlast(first: u32) -> io::Result<Ending> {
    const NO_CHILD: i32 = 10;
    let mut ending = None;
    loop {
        match harness_os::next_ended() {
            Ok((id, status)) if u32::try_from(id) == Ok(first) => ending = Some(status),
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
            Err(error) if error.raw_os_error() == Some(NO_CHILD) => {
                return Ending::of(ending.ok_or(io::ErrorKind::InvalidData)?);
            }
            Err(error) => return Err(error),
        }
    }
}
