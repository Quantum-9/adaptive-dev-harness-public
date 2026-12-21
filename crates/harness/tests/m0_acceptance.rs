use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TASK: &str = "offline acceptance task";

#[test]
fn run_dispatches_exact_task_to_pinned_fake_engine() -> io::Result<()> {
    let fixture = Fixture::load()?;
    let engine = fixture.root.join("bin/m0-fake-engine");
    assert_eq!(
        option_env!("ADH_BUILD_ENGINE_PIN").map(Path::new),
        Some(engine.as_path()),
        "fixture: build-time engine pin must point at the approved absolute executable"
    );
    assert!(
        fs::symlink_metadata(&engine)?.is_file() && engine.canonicalize()? == engine,
        "fixture: pinned fake Engine must be a regular file inside the private root"
    );

    let self_check = fixture
        .command(&engine)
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

    let output = fixture.harness().args(["run", TASK]).output()?;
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
    Ok(())
}

#[test]
fn run_rejects_malformed_task_arguments_as_usage() -> io::Result<()> {
    let fixture = Fixture::load()?;
    let cases: [&[&str]; 4] = [
        &["run"],
        &["run", ""],
        &["run", " \t"],
        &["run", TASK, "extra"],
    ];
    for args in cases {
        let output = fixture.harness().args(args).output()?;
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
    let fixture = Fixture::load()?;
    let output = fixture.harness().args(["run", TASK]).output()?;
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
    Ok(())
}

struct Fixture {
    root: PathBuf,
    witness: PathBuf,
}

impl Fixture {
    fn load() -> io::Result<Self> {
        let root = PathBuf::from(env::var_os("ADH_M0_TEST_ROOT").ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "fixture: ADH_M0_TEST_ROOT not set")
        })?);
        assert!(
            root.is_absolute() && root.canonicalize()? == root,
            "fixture: use the canonical absolute private root"
        );
        for directory in ["repo", "repo/.git", "home", "tmp"] {
            assert!(
                fs::symlink_metadata(root.join(directory))?.is_dir(),
                "fixture: expected a real directory at {directory}"
            );
        }
        let binary = Path::new(env!("CARGO_BIN_EXE_harness"));
        assert!(
            binary.is_absolute() && fs::symlink_metadata(binary)?.is_file(),
            "fixture: use the real absolute Cargo-built harness binary"
        );
        let fixture = Self {
            witness: root.join("task.witness"),
            root,
        };
        assert!(!fixture.witness_present()?, "fixture: stale task witness");
        Ok(fixture)
    }

    fn command(&self, executable: &Path) -> Command {
        let mut command = Command::new(executable);
        command
            .current_dir(self.root.join("repo"))
            .env_clear()
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        command
    }

    fn harness(&self) -> Command {
        self.command(Path::new(env!("CARGO_BIN_EXE_harness")))
    }

    fn witness_present(&self) -> io::Result<bool> {
        match fs::symlink_metadata(&self.witness) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

fn assert_rejected(output: &Output) {
    assert!(
        output.status.code().is_some_and(|code| code != 0),
        "real harness must reject the command with a normal nonzero exit; got {}",
        output.status
    );
}
