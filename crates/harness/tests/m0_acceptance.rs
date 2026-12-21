use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output};

const TASK: &str = "offline acceptance task";

#[test]
fn run_dispatches_exact_task_to_pinned_fake_engine() -> io::Result<()> {
    let fixture = Fixture::load(Mode::Positive)?;
    let engine = pinned_executable(
        &fixture
            .root
            .join(format!("bin/m0-fake-engine{}", env::consts::EXE_SUFFIX)),
    )?;
    assert!(
        fs::symlink_metadata(&engine)?.is_file() && engine.canonicalize()? == engine,
        "fixture: pinned fake Engine must be a regular file inside the private root"
    );

    let self_check = fixture
        .command(&engine)?
        .arg("--m0-fixture-self-check")
        .output()?;
    assert_eq!(
        (
            self_check.status.code(),
            self_check.stdout.as_slice(),
            self_check.stderr.as_slice()
        ),
        (
            Some(0),
            b"m0-fake-engine:self-check:ok\n".as_slice(),
            b"".as_slice()
        ),
        "fixture: inert fake Engine self-check failed"
    );
    assert!(
        !fixture.witness_present()?,
        "fixture: fake Engine self-check wrote a task witness"
    );

    let output = fixture.harness()?.args(["run", TASK]).output()?;
    let status = output.status;
    assert!(
        status.code().is_some(),
        "fixture: real harness did not exit normally: {status}"
    );
    assert!(
        fixture.witness_present()?,
        "M0_TASK_WITNESS_MISSING: real harness started and exited with {status}"
    );
    assert!(
        fs::symlink_metadata(&fixture.witness)?.is_file(),
        "invalid task witness: expected regular file"
    );
    assert_eq!(
        fs::read(&fixture.witness)?.as_slice(),
        format!("1\0{TASK}\0").as_bytes(),
        "pinned fake Engine must receive the exact task as one argument"
    );
    assert!(
        status.success(),
        "real harness failed after dispatch: {status}"
    );
    assert_durable_worktree_and_no_replay(&fixture)?;
    fixture.complete()
}

fn assert_durable_worktree_and_no_replay(fixture: &Fixture) -> io::Result<()> {
    let worktree = fixture.root.join("worktree").canonicalize()?;
    let entry = worktree.join(".git");
    let pointer = fs::read_to_string(&entry)?;
    let linked = pointer
        .trim_end()
        .strip_prefix("gitdir: ")
        .ok_or_else(|| invalid_fixture("expected a linked Git worktree"))?;
    let linked = worktree.join(linked).canonicalize()?;
    let common = linked.join(fs::read_to_string(linked.join("commondir"))?.trim_end());
    assert_eq!(
        common.canonicalize()?,
        fixture.root.join("repo/.git").canonicalize()?
    );
    let head = linked.join("HEAD");
    let commit = fs::read_to_string(fixture.root.join("repo/.git/refs/heads/main"))?;
    assert_eq!(fs::read_to_string(&head)?.trim_end(), commit.trim_end());

    let store = rusqlite::Connection::open_with_flags(
        fixture.root.join("attempts.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(io::Error::other)?;
    let outcome = || {
        store.query_row(
            "SELECT id, task, state, (SELECT count(*) FROM attempts) FROM attempts WHERE id = ?1",
            ["offline-m0"], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?,
                row.get::<_, String>(2)?, row.get::<_, i64>(3)?)),
        ).map_err(io::Error::other)
    };
    let expected = (
        "offline-m0".to_owned(),
        TASK.to_owned(),
        "succeeded".to_owned(),
        1,
    );
    assert_eq!(outcome()?, expected);
    let saved = fixture.root.join("first-task.witness");
    fs::rename(&fixture.witness, &saved)?;
    let replay = fixture.harness()?.args(["run", TASK]).output()?;
    assert_rejected(&replay);
    assert!(
        !fixture.witness_present()?,
        "replay produced a second task witness"
    );
    fs::rename(saved, &fixture.witness)?;
    assert_eq!(outcome()?, expected);
    assert_eq!(fs::read_to_string(&head)?.trim_end(), commit.trim_end());
    assert_eq!(fs::read_to_string(entry)?, pointer);
    Ok(())
}

#[test]
fn run_rejects_malformed_task_arguments_as_usage() -> io::Result<()> {
    let fixture = Fixture::load(Mode::Usage)?;
    let cases: [&[&str]; 4] = [
        &["run"],
        &["run", ""],
        &["run", " \t"],
        &["run", TASK, "extra"],
    ];
    for args in cases {
        let output = fixture.harness()?.args(args).output()?;
        assert_rejected(&output);
        let diagnostic = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
        assert!(
            diagnostic.contains("usage") && !diagnostic.contains("unavailable"),
            "expected a usage error for {args:?}, not an execution refusal"
        );
        assert!(!fixture.witness_present()?, "usage error dispatched a task");
    }
    Ok(())
}

#[test]
fn run_refuses_a_valid_task_without_an_engine_pin() -> io::Result<()> {
    assert_eq!(
        option_env!("ADH_BUILD_ENGINE_PIN"),
        None,
        "fixture: this control requires a separately built unpinned harness"
    );
    let fixture = Fixture::load(Mode::Refusal)?;
    let output = fixture.harness()?.args(["run", TASK]).output()?;
    assert_rejected(&output);
    let diagnostic = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
    assert!(
        diagnostic.contains("unavailable") && !diagnostic.contains("usage"),
        "expected an execution-unavailable refusal, not a usage error"
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains(TASK)
            && !String::from_utf8_lossy(&output.stderr).contains(TASK),
        "execution refusal echoed the task"
    );
    assert!(
        !fixture.witness_present()?,
        "execution refusal dispatched a task"
    );
    fixture.complete()
}

#[derive(Clone, Copy)]
enum Mode {
    Positive,
    Usage,
    Refusal,
}

impl Mode {
    fn directory(self) -> &'static str {
        match self {
            Self::Positive => "positive",
            Self::Usage => "usage",
            Self::Refusal => "refusal",
        }
    }

    fn receipt(self) -> Option<&'static str> {
        match self {
            Self::Positive => Some("task.ok"),
            Self::Usage => None,
            Self::Refusal => Some("refusal.ok"),
        }
    }
}

struct Fixture {
    root: PathBuf,
    witness: PathBuf,
    harness: PathBuf,
    git_config: PathBuf,
    receipt: Option<PathBuf>,
}

impl Fixture {
    fn load(mode: Mode) -> io::Result<Self> {
        if option_env!("ADH_BUILD_ENGINE_PIN").is_some() {
            return Err(invalid_fixture(
                "normal acceptance suite was compiled with an Engine pin",
            ));
        }
        let raw = Path::new(
            option_env!("ADH_M0_JUDGE_ROOT")
                .ok_or_else(|| invalid_fixture("compile-time ADH_M0_JUDGE_ROOT is not set"))?,
        );
        require_absolute(raw)?;
        require_directories(raw)?;
        let prep = raw.canonicalize()?;
        let root = prep.join(mode.directory());
        for directory in [root.join("repo/.git"), root.join("home"), root.join("tmp")] {
            require_directories(&directory)?;
        }
        let harness = match mode {
            Mode::Positive => pinned_harness(raw, &prep, &root)?,
            Mode::Usage | Mode::Refusal => {
                regular_executable(Path::new(env!("CARGO_BIN_EXE_harness")))?
            }
        };
        let fixture = Self {
            witness: root.join("task.witness"),
            git_config: root.join("home/m0-test.gitconfig"),
            receipt: mode.receipt().map(|name| root.join(name)),
            root,
            harness,
        };
        assert!(!fixture.witness_present()?, "fixture: stale task witness");
        if let Some(receipt) = &fixture.receipt
            && present(receipt)?
        {
            return Err(invalid_fixture("stale terminal receipt"));
        }
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&fixture.git_config)?;
        Ok(fixture)
    }

    fn command(&self, executable: &Path) -> io::Result<Command> {
        let mut command = Command::new(executable);
        let home = self.root.join("home");
        let tmp = self.root.join("tmp");
        command
            .current_dir(self.root.join("repo"))
            .env_clear()
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.git_config);
        if cfg!(windows) {
            let system_root = PathBuf::from(
                env::var_os("SystemRoot")
                    .ok_or_else(|| invalid_fixture("native SystemRoot is not set"))?,
            );
            require_absolute(&system_root)?;
            let path = env::join_paths([system_root.join("System32"), system_root.clone()])
                .map_err(io::Error::other)?;
            command
                .env("SystemRoot", system_root)
                .env("USERPROFILE", &home)
                .env("TEMP", &tmp)
                .env("TMP", &tmp)
                .env("PATH", path);
        } else {
            command.env("PATH", "/usr/bin:/bin");
        }
        Ok(command)
    }

    fn harness(&self) -> io::Result<Command> {
        self.command(&self.harness)
    }

    fn witness_present(&self) -> io::Result<bool> {
        present(&self.witness)
    }

    fn complete(&self) -> io::Result<()> {
        let path = self
            .receipt
            .as_ref()
            .ok_or_else(|| invalid_fixture("this mode does not publish a terminal receipt"))?;
        let mut receipt = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        receipt.write_all(b"ok\n")
    }
}

fn pinned_harness(raw: &Path, prep: &Path, positive: &Path) -> io::Result<PathBuf> {
    let path = positive.join("pinned-harness.path");
    let metadata = fs::symlink_metadata(&path)?;
    if !owned_file(&metadata) {
        return Err(invalid_fixture(
            "pinned harness descriptor is not an ordinary owned file",
        ));
    }
    let descriptor = fs::read_to_string(&path)?;
    let line = descriptor
        .strip_suffix("\r\n")
        .or_else(|| descriptor.strip_suffix('\n'))
        .unwrap_or(&descriptor);
    if line.is_empty() || line.contains(['\r', '\n', '\0']) {
        return Err(invalid_fixture(
            "pinned harness descriptor must contain one native path",
        ));
    }
    let candidate = Path::new(line);
    require_absolute(candidate)?;
    let relative = candidate
        .strip_prefix(prep)
        .or_else(|_| candidate.strip_prefix(raw))
        .map_err(|_| invalid_fixture("pinned harness is outside the prep root"))?;
    if relative.file_name() != Some(OsStr::new(&format!("harness{}", env::consts::EXE_SUFFIX))) {
        return Err(invalid_fixture(
            "descriptor does not name a native harness executable",
        ));
    }
    let path = pinned_executable(&prep.join(relative))?;
    if !path.starts_with(prep) {
        return Err(invalid_fixture(
            "pinned harness resolves outside the prep root",
        ));
    }
    Ok(path)
}

fn invalid_fixture(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("fixture: {reason}"))
}

fn require_absolute(path: &Path) -> io::Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
    {
        return Err(invalid_fixture(
            "expected an absolute path without traversal",
        ));
    }
    Ok(())
}

fn require_directories(path: &Path) -> io::Result<()> {
    for directory in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let metadata = fs::symlink_metadata(directory)?;
        if !metadata.is_dir() || linked(&metadata) {
            return Err(invalid_fixture(
                "expected ordinary fixture directories without links",
            ));
        }
    }
    Ok(())
}

fn regular_executable(path: &Path) -> io::Result<PathBuf> {
    require_absolute(path)?;
    let parent = path
        .parent()
        .ok_or_else(|| invalid_fixture("executable has no parent"))?;
    require_directories(parent)?;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || linked(&metadata) {
        return Err(invalid_fixture("expected a regular, non-linked executable"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err(invalid_fixture(
                "fixture executable has no execute permission",
            ));
        }
    }
    path.canonicalize()
}

fn pinned_executable(path: &Path) -> io::Result<PathBuf> {
    let path = regular_executable(path)?;
    if !owned_file(&fs::symlink_metadata(&path)?) {
        return Err(invalid_fixture(
            "pinned executable is not an ordinary owned file",
        ));
    }
    Ok(path)
}

fn owned_file(metadata: &fs::Metadata) -> bool {
    let ordinary = metadata.is_file() && !linked(metadata);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ordinary && metadata.nlink() == 1
    }
    #[cfg(not(unix))]
    {
        ordinary
    }
}

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn assert_rejected(output: &Output) {
    assert!(
        output.status.code().is_some_and(|code| code != 0),
        "real harness must reject the command with a normal nonzero exit; got {}",
        output.status
    );
}
