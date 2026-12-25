use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output};

#[cfg(any(windows, target_os = "linux"))]
#[path = "m0_acceptance/hidden_changes.rs"]
mod hidden_changes;

#[cfg(any(windows, target_os = "linux"))]
#[path = "m0_acceptance/planted_programs.rs"]
mod planted_programs;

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
    if cfg!(target_os = "macos") {
        assert_pinned_refusal(&fixture)?;
        return fixture.complete();
    }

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

fn assert_pinned_refusal(fixture: &Fixture) -> io::Result<()> {
    let output = fixture.harness()?.args(["run", TASK]).output()?;
    assert_eq!(
        (
            output.status.code(),
            output.stdout.as_slice(),
            output.stderr.as_slice()
        ),
        (
            Some(1),
            b"".as_slice(),
            b"harness: execution unavailable\n".as_slice()
        ),
        "pinned harness without a controller must refuse execution"
    );
    for name in ["task.witness", "worktree", "attempts.sqlite3"] {
        assert!(
            !present(&fixture.root.join(name))?,
            "pinned refusal created {name}"
        );
    }
    Ok(())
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
    fixture.close()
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

#[cfg(windows)]
#[test]
fn preparation_uses_the_pinned_toolchain_when_path_names_other_programs() -> io::Result<()> {
    let leaf = format!("adh-other-programs-{}", std::process::id());
    let programs = env::temp_dir().join(&leaf);
    let mut planted = Base {
        path: env::temp_dir().canonicalize()?.join(leaf),
        owned: false,
    };
    fs::create_dir(&planted.path)?;
    planted.owned = true;
    for name in ["cargo.exe", "rustc.exe"] {
        let program = programs.join(name);
        fs::copy(env!("CARGO_BIN_EXE_harness"), &program)?;
        let version = Command::new(&program).arg("-vV").output()?;
        assert!(
            !version.status.success(),
            "fixture: {name} on PATH must not be a Rust tool"
        );
    }

    let mut base = Base::prepare(Mode::Positive, Some(&programs))?;
    let root = base.path.join(Mode::Positive.directory());
    require_seed(&base.path, &root, Mode::Positive)?;
    pinned_executable(&root.join("bin/m0-fake-engine.exe"))?;
    pinned_harness(&base.path, &root)?;
    base.remove()?;
    planted.remove()
}

#[derive(Clone, Copy, PartialEq, Eq)]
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

struct Base {
    path: PathBuf,
    owned: bool,
}

impl Base {
    fn prepare(mode: Mode, first_on_path: Option<&Path>) -> io::Result<Self> {
        let package = env::var_os("CARGO_MANIFEST_DIR")
            .map(PathBuf::from)
            .ok_or_else(|| invalid_fixture("runtime CARGO_MANIFEST_DIR is not set"))?;
        require_absolute(&package)?;
        let workspace = package
            .ancestors()
            .nth(2)
            .filter(|_| package.ends_with("crates/harness"))
            .ok_or_else(|| invalid_fixture("unexpected harness package location"))?;
        let mut command = Command::new("sh");
        command
            .args(["scripts/m0-acceptance-prepare.sh", mode.directory()])
            .current_dir(workspace);
        for name in [
            "ADH_M0_RECEIPTS",
            "ADH_BUILD_ENGINE_PIN",
            "ADH_M0_BUILD_GIT",
            "ADH_M0_BUILD_INNER_RUSTFMT",
            "ADH_M0_BUILD_NATIVE_EPOCH",
        ] {
            command.env_remove(name);
        }
        if let Some(programs) = first_on_path {
            let inherited = env::var_os("PATH").unwrap_or_default();
            let entries =
                std::iter::once(programs.to_path_buf()).chain(env::split_paths(&inherited));
            command.env("PATH", env::join_paths(entries).map_err(io::Error::other)?);
        }
        let output = command.output().map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("fixture: cannot start sh for the preparer: {error}"),
            )
        })?;
        if !output.status.success() {
            return Err(invalid_fixture(&format!(
                "{} preparation failed with {}: {}",
                mode.directory(),
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Self::adopt(&output.stdout)
    }

    fn adopt(stdout: &[u8]) -> io::Result<Self> {
        let line = std::str::from_utf8(stdout)
            .ok()
            .and_then(|text| text.strip_suffix('\n'))
            .filter(|line| !line.is_empty() && !line.contains(['\r', '\n', '\0']))
            .ok_or_else(|| invalid_fixture("preparer must print one LF-terminated path"))?;
        let raw = Path::new(line);
        require_absolute(raw)?;
        let leaf = raw
            .file_name()
            .and_then(OsStr::to_str)
            .filter(|leaf| private_name(leaf, "adh-m0-"))
            .ok_or_else(|| invalid_fixture("preparer returned an unexpected base name"))?;
        let path = env::temp_dir().canonicalize()?.join(leaf);
        require_private_directory(raw)?;
        if raw.canonicalize()? != path {
            return Err(invalid_fixture(
                "prepared base is not a direct child of the scratch directory",
            ));
        }
        Ok(Self { path, owned: true })
    }

    fn remove(&mut self) -> io::Result<()> {
        if !self.owned {
            return Ok(());
        }
        self.owned = false;
        require_directories(&self.path)?;
        fs::remove_dir_all(&self.path)?;
        if present(&self.path)? {
            return Err(invalid_fixture("prepared base survived its removal"));
        }
        Ok(())
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        if let Err(error) = self.remove() {
            writeln!(
                io::stderr().lock(),
                "fixture: cleanup of {} failed: {error}",
                self.path.display()
            )
            .unwrap_or_default();
        }
    }
}

struct Fixture {
    base: Base,
    root: PathBuf,
    witness: PathBuf,
    harness: PathBuf,
    git_config: PathBuf,
    receipt: Option<&'static str>,
}

impl Fixture {
    fn load(mode: Mode) -> io::Result<Self> {
        if option_env!("ADH_BUILD_ENGINE_PIN").is_some() {
            return Err(invalid_fixture(
                "normal acceptance suite was compiled with an Engine pin",
            ));
        }
        let base = Base::prepare(mode, None)?;
        let root = base.path.join(mode.directory());
        require_seed(&base.path, &root, mode)?;
        let harness = match mode {
            Mode::Positive => pinned_harness(&base.path, &root)?,
            Mode::Usage | Mode::Refusal => {
                regular_executable(Path::new(env!("CARGO_BIN_EXE_harness")))?
            }
        };
        let fixture = Self {
            base,
            witness: root.join("task.witness"),
            git_config: root.join("home/m0-test.gitconfig"),
            receipt: mode.receipt(),
            root,
            harness,
        };
        assert!(!fixture.witness_present()?, "fixture: stale task witness");
        if let Some(name) = fixture.receipt
            && present(&receipt_directory(&fixture.root)?.join(name))?
        {
            return Err(invalid_fixture("stale terminal receipt"));
        }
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

    fn complete(self) -> io::Result<()> {
        let name = self
            .receipt
            .ok_or_else(|| invalid_fixture("this mode does not publish a terminal receipt"))?;
        let path = receipt_directory(&self.root)?.join(name);
        let mut receipt = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        receipt.write_all(b"ok\n")?;
        receipt.sync_all()?;
        drop(receipt);
        if !owned_file(&fs::symlink_metadata(&path)?) || fs::read(&path)? != b"ok\n" {
            return Err(invalid_fixture("terminal receipt failed verification"));
        }
        self.close()
    }

    fn close(mut self) -> io::Result<()> {
        self.base.remove()
    }
}

fn require_seed(base: &Path, root: &Path, mode: Mode) -> io::Result<()> {
    for other in [Mode::Positive, Mode::Usage, Mode::Refusal] {
        if other != mode {
            require_absent(&base.join(other.directory()))?;
        }
    }
    require_private_directory(root)?;
    for name in ["repo", "home", "home/hooks", "tmp"] {
        require_private_directory(&root.join(name))?;
    }
    for name in ["home/hooks", "tmp"] {
        if fs::read_dir(root.join(name))?.next().is_some() {
            return Err(invalid_fixture("expected empty hooks and tmp directories"));
        }
    }
    for name in ["worktree", "attempts.sqlite3"] {
        require_absent(&root.join(name))?;
    }
    require_directories(&root.join("repo/.git"))?;
    if fs::read_to_string(root.join("repo/.git/HEAD"))?.trim_end() != "ref: refs/heads/main" {
        return Err(invalid_fixture("seed repository is not on main"));
    }
    for name in ["repo/.git/refs/heads/main", "repo/src/lib.rs"] {
        if !owned_file(&fs::symlink_metadata(root.join(name))?) {
            return Err(invalid_fixture("seed repository is incomplete"));
        }
    }
    let config = fs::symlink_metadata(root.join("home/m0-test.gitconfig"))?;
    if !owned_file(&config) || config.len() != 0 {
        return Err(invalid_fixture("Git configuration must be an empty file"));
    }
    let epoch = root.join("native-epoch.slot");
    if mode == Mode::Positive {
        require_private_directory(&root.join("bin"))?;
        if cfg!(windows) {
            if !owned_file(&fs::symlink_metadata(&epoch)?) || fs::read(&epoch)? != b"F" {
                return Err(invalid_fixture("native epoch slot is not fresh"));
            }
            return Ok(());
        }
    } else {
        require_absent(&root.join("bin"))?;
        require_absent(&root.join("pinned-harness.path"))?;
    }
    require_absent(&epoch)
}

fn receipt_directory(local: &Path) -> io::Result<PathBuf> {
    let Some(name) = env::var_os("ADH_M0_RECEIPTS") else {
        return Ok(local.to_path_buf());
    };
    let name = name
        .to_str()
        .filter(|name| private_name(name, "adh-results-"))
        .ok_or_else(|| invalid_fixture("malformed ADH_M0_RECEIPTS basename"))?;
    let directory = env::temp_dir().canonicalize()?.join(name);
    require_private_directory(&directory)?;
    if directory.canonicalize()? != directory {
        return Err(invalid_fixture("receipt directory is redirected"));
    }
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let expected = matches!(entry.file_name().to_str(), Some("task.ok" | "refusal.ok"));
        if !expected || !owned_file(&fs::symlink_metadata(entry.path())?) {
            return Err(invalid_fixture("unexpected entry in the receipt directory"));
        }
    }
    Ok(directory)
}

fn private_name(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix).is_some_and(|suffix| {
        suffix.len() == 16
            && suffix
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn pinned_harness(base: &Path, positive: &Path) -> io::Result<PathBuf> {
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
    let path = pinned_executable(Path::new(line))?;
    if !path.starts_with(base) {
        return Err(invalid_fixture(
            "pinned harness resolves outside the prepared base",
        ));
    }
    if path.file_name() != Some(OsStr::new(&format!("harness{}", env::consts::EXE_SUFFIX))) {
        return Err(invalid_fixture(
            "descriptor does not name a native harness executable",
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

fn require_private_directory(path: &Path) -> io::Result<()> {
    require_directories(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::symlink_metadata(path)?.permissions().mode() & 0o777 != 0o700 {
            return Err(invalid_fixture("private directory must have mode 0700"));
        }
    }
    Ok(())
}

fn require_absent(path: &Path) -> io::Result<()> {
    if present(path)? {
        return Err(invalid_fixture(&format!(
            "unexpected fixture entry {}",
            path.display()
        )));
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
    let metadata = fs::symlink_metadata(&path)?;
    if !owned_file(&metadata) {
        return Err(invalid_fixture(
            "pinned executable is not an ordinary owned file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o777 != 0o700 {
            return Err(invalid_fixture("pinned executable must have mode 0700"));
        }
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
