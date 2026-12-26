use super::Reservation;
use crate::controller::ATTEMPT;
use crate::storage::{Claim, HoldReason};
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

pub(crate) struct Fixture {
    pub(crate) base: PathBuf,
    pub(crate) root: PathBuf,
    pub(crate) engine: PathBuf,
}

impl Fixture {
    pub(crate) fn new(case: &str) -> io::Result<Self> {
        let name = format!("adh-place-{case}-{}", std::process::id());
        let base = plain(&env::temp_dir())?.join(name);
        create_private(&base)?;
        let root = base.join("positive");
        let engine = root
            .join("bin")
            .join(format!("m0-fake-engine{}", env::consts::EXE_SUFFIX));
        let fixture = Self { base, root, engine };
        private_directory(&fixture.base)?;
        for name in ["", "bin", "repo", "home", "tmp"] {
            let directory = fixture.root.join(name);
            create_private(&directory)?;
            private_directory(&directory)?;
        }
        fs::create_dir(fixture.root.join("home/hooks"))?;
        fs::write(fixture.root.join("home/m0-test.gitconfig"), "")?;
        fs::write(&fixture.engine, "inert")?;
        private_file(&fixture.engine)?;
        Ok(fixture)
    }

    #[cfg(windows)]
    pub(crate) fn reserve(&self) -> io::Result<Reservation> {
        let slot = self.root.join("native-epoch.slot");
        fs::write(&slot, "S")?;
        let boundary = within(&self.root.join("repo"), || {
            crate::native_boundary::NativeBoundary::verify(&self.engine, &git()?)
        })?;
        Ok(Reservation {
            epoch: "epoch".to_owned(),
            db: self.root.join("attempts.sqlite3"),
            slot: crate::native_epoch::NativeEpoch {
                file: fs::File::open(slot)?,
            },
            boundary,
        })
    }

    #[cfg(target_os = "linux")]
    fn acquire(&self) -> io::Result<(Reservation, bool)> {
        within(&self.root.join("repo"), || {
            Reservation::acquire(
                &self.engine,
                &self.engine,
                &crate::lifecycle::Lifecycle::begin()?,
            )
        })
    }

    #[cfg(target_os = "linux")]
    fn reserve(&self) -> io::Result<Reservation> {
        self.acquire().map(|(reservation, _)| reservation)
    }

    pub(crate) fn git(&self, directory: &Path, arguments: &[&str]) -> io::Result<String> {
        let home = self.root.join("home");
        let temp = self.root.join("tmp");
        let output = Command::new(git()?)
            .current_dir(directory)
            .env_clear()
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("TMPDIR", &temp)
            .env("TMP", &temp)
            .env("TEMP", &temp)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", home.join("m0-test.gitconfig"))
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .args(arguments)
            .stdin(Stdio::null())
            .output()?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).into_owned();
            return Err(io::Error::other(format!("{arguments:?}: {reason}")));
        }
        let text = String::from_utf8(output.stdout).map_err(io::Error::other)?;
        Ok(text.trim_end().to_owned())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.base));
    }
}

pub(crate) fn within<T>(directory: &Path, action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    static CURRENT: Mutex<()> = Mutex::new(());
    let _turn = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    let before = env::current_dir()?;
    env::set_current_dir(directory)?;
    let result = action();
    env::set_current_dir(before)?;
    result
}

pub(crate) fn git() -> io::Result<PathBuf> {
    let name = format!("git{}", env::consts::EXE_SUFFIX);
    let path = env::var_os("PATH").ok_or(io::ErrorKind::NotFound)?;
    let found = env::split_paths(&path)
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_absolute() && candidate.is_file())
        .ok_or(io::ErrorKind::NotFound)?;
    plain(&found)
}

#[cfg(windows)]
fn plain(path: &Path) -> io::Result<PathBuf> {
    crate::native_boundary::plain_path(&path.canonicalize()?)
}

#[cfg(unix)]
fn plain(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

#[cfg(windows)]
fn create_private(path: &Path) -> io::Result<()> {
    fs::create_dir(path)
}

#[cfg(windows)]
fn private_directory(path: &Path) -> io::Result<()> {
    owner_only(path, "(OI)(CI)F")
}

#[cfg(windows)]
pub(crate) fn private_file(path: &Path) -> io::Result<()> {
    owner_only(path, "F")
}

#[cfg(windows)]
pub(crate) fn owner_only(path: &Path, access: &str) -> io::Result<()> {
    let system = PathBuf::from(env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?);
    let tool = |name: &str| Command::new(system.join("System32").join(name));
    let account = tool("whoami.exe")
        .args(["/user", "/fo", "csv", "/nh"])
        .output()?;
    let account = String::from_utf8_lossy(&account.stdout);
    let user = account
        .trim_end()
        .trim_end_matches('"')
        .rsplit('"')
        .next()
        .filter(|sid| sid.starts_with("S-1-"))
        .ok_or(io::ErrorKind::InvalidData)?;
    for change in [
        vec!["/reset".to_owned()],
        vec![
            "/inheritance:r".to_owned(),
            "/grant:r".to_owned(),
            format!("*{user}:{access}"),
        ],
        vec!["/setowner".to_owned(), format!("*{user}")],
    ] {
        if !tool("icacls.exe")
            .arg(path)
            .args(change)
            .output()?
            .status
            .success()
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn add_reparse_point(path: &Path) -> io::Result<()> {
    const TAG: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class Reparse {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileW(string path, uint access, uint share,
        IntPtr security, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle file, uint code, byte[] input, int size,
        IntPtr output, int capacity, out int returned, IntPtr overlapped);
    public static void Tag(string path) {
        var data = new byte[28];
        data[0] = 0x42;
        data[4] = 4;
        Guid.NewGuid().ToByteArray().CopyTo(data, 8);
        int returned;
        using (var file = CreateFileW(path, 0x40000000, 0, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero))
            if (file.IsInvalid || !DeviceIoControl(file, 0x900A4, data, data.Length,
                IntPtr.Zero, 0, out returned, IntPtr.Zero)) throw new Win32Exception();
    }
}
'@
[Reparse]::Tag($env:ADH_REPARSE_PATH)
"#;
    let output = Command::new("pwsh.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", TAG])
        .env("ADH_REPARSE_PATH", path)
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(io::Error::other(reason));
    }
    Ok(())
}

#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(unix)]
fn private_directory(path: &Path) -> io::Result<()> {
    private_file(path)
}

#[cfg(unix)]
fn private_file(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn leave_a_claim(reservation: &Reservation) -> TestResult {
    let mut store = reservation.open_fresh_store()?;
    let wall = Instant::now() + Duration::from_secs(60);
    store.bind(&reservation.epoch, 1, wall)?;
    assert!(store.authorize(ATTEMPT, "inert task", "worktree", "fake-engine")?);
    assert_eq!(store.claim(ATTEMPT)?, Claim::Granted);
    Ok(())
}

fn row(path: &Path) -> rusqlite::Result<(String, Option<String>)> {
    rusqlite::Connection::open(path)?.query_row(
        "SELECT a.state, o.reason FROM attempts a LEFT JOIN attempt_observations o USING (id)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

#[test]
fn a_new_attempt_never_starts_over_earlier_store_files() -> TestResult {
    let fixture = Fixture::new("stale-store")?;
    let reservation = fixture.reserve()?;
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let stale = beside(&reservation.db, suffix);
        fs::write(&stale, "")?;
        assert!(
            reservation.open_fresh_store().is_err(),
            "rule: a store file {suffix:?} from an earlier attempt refuses a new one"
        );
        fs::remove_file(stale)?;
    }
    assert!(reservation.open_fresh_store().is_ok());
    Ok(())
}

#[test]
fn recovery_holds_an_unresolved_claim_as_indeterminate() -> TestResult {
    let fixture = Fixture::new("recover")?;
    let reservation = fixture.reserve()?;
    leave_a_claim(&reservation)?;
    assert_eq!(row(&reservation.db)?, ("claimed".to_owned(), None));
    reservation.recover(HoldReason::Indeterminate)?;
    assert_eq!(
        row(&reservation.db)?,
        ("claimed".to_owned(), Some("indeterminate".to_owned())),
        "rule: a repeat run holds the claim and never reopens it"
    );
    Ok(())
}

#[test]
fn recovery_never_creates_a_missing_store() -> TestResult {
    let fixture = Fixture::new("recover-missing")?;
    let reservation = fixture.reserve()?;
    assert!(reservation.recover(HoldReason::Indeterminate).is_err());
    assert!(
        !reservation.db.exists(),
        "rule: recovery opens the existing store only"
    );
    Ok(())
}

#[test]
fn recovery_refuses_a_store_file_that_is_linked_elsewhere() -> TestResult {
    let fixture = Fixture::new("recover-linked")?;
    let reservation = fixture.reserve()?;
    leave_a_claim(&reservation)?;
    let elsewhere = fixture.base.join("elsewhere");
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let file = beside(&reservation.db, suffix);
        if !suffix.is_empty() {
            fs::write(&file, "")?;
        }
        fs::hard_link(&file, &elsewhere)?;
        assert!(
            reservation.recover(HoldReason::Indeterminate).is_err(),
            "rule: recovery needs a verified private store, and {suffix:?} has a second name"
        );
        fs::remove_file(&elsewhere)?;
        if !suffix.is_empty() {
            fs::remove_file(file)?;
        }
    }
    assert_eq!(
        row(&reservation.db)?,
        ("claimed".to_owned(), None),
        "rule: a refused recovery changes no evidence"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::super::verified_metadata;
    use super::{Fixture, Reservation, TestResult, within};
    use std::fs::{self, OpenOptions, Permissions};
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};

    fn refused(engine: &Path, directory: &Path) -> bool {
        within(directory, || {
            Reservation::acquire(engine, engine, &crate::lifecycle::Lifecycle::begin()?)
        })
        .is_err()
    }

    fn with_mode(path: &Path, mode: u32) -> io::Result<()> {
        fs::set_permissions(path, Permissions::from_mode(mode))
    }

    #[test]
    fn a_place_grants_one_fresh_reservation_for_ever() -> TestResult {
        let fixture = Fixture::new("reserve")?;
        let (held, fresh) = fixture.acquire()?;
        assert!(fresh);
        assert!(
            fixture.acquire().is_err(),
            "rule: a second reservation is refused while the first is held"
        );
        drop(held);
        let (_, fresh) = fixture.acquire()?;
        assert!(
            !fresh,
            "rule: a spent place is recovered, and it never dispatches again"
        );
        Ok(())
    }

    #[test]
    fn only_the_pinned_fixture_place_can_be_reserved() -> TestResult {
        let fixture = Fixture::new("place")?;
        let root = &fixture.root;
        let repo = root.join("repo");
        for (from, to, engine) in [
            ("bin/m0-fake-engine", "bin/other", "bin/other"),
            ("bin", "tools", "tools/m0-fake-engine"),
        ] {
            fs::rename(root.join(from), root.join(to))?;
            assert!(
                refused(&root.join(engine), &repo),
                "rule: {engine} is not the pinned path"
            );
            fs::rename(root.join(to), root.join(from))?;
        }
        let other = fixture.base.join("other");
        fs::rename(root, &other)?;
        assert!(refused(
            &other.join("bin/m0-fake-engine"),
            &other.join("repo")
        ));
        fs::rename(&other, root)?;
        assert!(
            refused(&fixture.engine, &root.join("home")),
            "rule: a run starts in the fixture seed only"
        );
        let (_, fresh) = fixture.acquire()?;
        assert!(fresh, "rule: a refusal does not spend the place");
        Ok(())
    }

    #[test]
    fn a_place_that_others_can_open_is_refused() -> TestResult {
        let fixture = Fixture::new("private")?;
        for name in ["", "bin", "home", "tmp", "repo", "bin/m0-fake-engine"] {
            let path = fixture.root.join(name);
            with_mode(&path, 0o755)?;
            assert!(
                fixture.acquire().is_err(),
                "rule: {name:?} is private to its owner"
            );
            with_mode(&path, 0o700)?;
        }
        assert!(fixture.acquire()?.1);
        Ok(())
    }

    #[test]
    fn only_a_regular_engine_with_one_name_is_admitted() -> TestResult {
        let fixture = Fixture::new("engine")?;
        let second = fixture.base.join("second");
        fs::hard_link(&fixture.engine, &second)?;
        assert!(
            fixture.acquire().is_err(),
            "rule: the engine has a single name"
        );
        fs::remove_file(second)?;
        assert!(fixture.acquire()?.1);

        fs::remove_file(&fixture.engine)?;
        let _socket = UnixListener::bind(&fixture.engine)?;
        with_mode(&fixture.engine, 0o700)?;
        assert!(
            fixture.acquire().is_err(),
            "rule: the engine is a regular file"
        );
        Ok(())
    }

    #[test]
    fn only_an_exact_reservation_marker_counts_as_spent() -> TestResult {
        let fixture = Fixture::new("marker")?;
        let marker = fixture.root.join("attempt.reserved");
        for content in ["offline-m0\nmore", "offline-m1\n", ""] {
            fs::write(&marker, content)?;
            assert!(
                fixture.acquire().is_err(),
                "rule: {content:?} is no reservation marker"
            );
        }
        fs::write(&marker, "offline-m0\n")?;
        let second = fixture.base.join("second");
        fs::hard_link(&marker, &second)?;
        assert!(
            fixture.acquire().is_err(),
            "rule: the marker has a single name"
        );
        fs::remove_file(second)?;
        assert!(!fixture.acquire()?.1);
        Ok(())
    }

    struct Foreign {
        path: PathBuf,
    }

    impl Foreign {
        fn new() -> io::Result<Self> {
            let parent = Path::new("/tmp");
            let path = parent.join(format!("adh-foreign-{}", std::process::id()));
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            let file = Self { path };
            if fs::metadata(&file.path)?.uid() == fs::metadata(parent)?.uid() {
                chown(&file.path, Some(65_534), None)?;
            }
            Ok(file)
        }
    }

    impl Drop for Foreign {
        fn drop(&mut self) {
            drop(fs::remove_file(&self.path));
        }
    }

    #[test]
    fn a_store_file_with_another_owner_than_its_folder_is_refused() -> TestResult {
        let file = Foreign::new()?;
        assert!(
            verified_metadata(&file.path).is_err(),
            "rule: the store and its folder have one owner"
        );
        Ok(())
    }
}
