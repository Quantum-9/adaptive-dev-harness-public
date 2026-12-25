use super::preflight;
use std::env;
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SYSTEM: &str = "/usr/bin/bwrap";
const LIMIT: Duration = Duration::from_secs(20);
const SETUID: u32 = 0o4000;

struct Scratch(PathBuf);

impl Scratch {
    fn new(case: &str) -> io::Result<Self> {
        let name = format!("adh-preflight-{case}-{}", std::process::id());
        let folder = env::temp_dir().canonicalize()?.join(name);
        fs::create_dir(&folder)?;
        Ok(Self(folder))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn refusal(sandbox: &Path) -> Option<String> {
    preflight(sandbox, Instant::now() + LIMIT)
        .err()
        .map(|error| error.to_string())
}

fn message(sandbox: &Path, cause: &str, fix: &str) -> String {
    format!("{} {cause}; {fix}", sandbox.display())
}

fn setuid_of_root(path: &Path) -> io::Result<bool> {
    let metadata: Metadata = fs::symlink_metadata(path)?;
    Ok(metadata.is_file() && metadata.uid() == 0 && metadata.mode() & SETUID != 0)
}

#[test]
fn the_sandbox_of_the_system_is_accepted() {
    assert_eq!(refusal(Path::new(SYSTEM)), None);
}

#[test]
fn a_missing_sandbox_is_named() -> TestResult {
    let scratch = Scratch::new("missing")?;
    let path = scratch.0.join("bwrap");
    assert_eq!(
        refusal(&path),
        Some(message(
            &path,
            "is missing",
            "install the package bubblewrap"
        ))
    );
    Ok(())
}

#[test]
fn a_symbolic_link_to_the_sandbox_is_refused() -> TestResult {
    let scratch = Scratch::new("link")?;
    let path = scratch.0.join("bwrap");
    symlink(SYSTEM, &path)?;
    assert_eq!(
        refusal(&path),
        Some(message(
            &path,
            "is not a regular file",
            "reinstall the package bubblewrap"
        ))
    );
    Ok(())
}

#[test]
fn a_folder_is_refused() -> TestResult {
    let scratch = Scratch::new("folder")?;
    let path = scratch.0.join("bwrap");
    fs::create_dir(&path)?;
    assert_eq!(
        refusal(&path),
        Some(message(
            &path,
            "is not a regular file",
            "reinstall the package bubblewrap"
        ))
    );
    Ok(())
}

#[test]
fn a_copy_that_belongs_to_the_user_is_refused() -> TestResult {
    let scratch = Scratch::new("copy")?;
    let path = scratch.0.join("bwrap");
    fs::copy(SYSTEM, &path)?;
    assert_ne!(
        fs::metadata(&path)?.uid(),
        0,
        "fixture: this test runs as an ordinary user"
    );
    assert_eq!(
        refusal(&path),
        Some(message(
            &path,
            "does not belong to root",
            "reinstall the package bubblewrap"
        ))
    );
    Ok(())
}

#[test]
fn a_setuid_program_is_refused() -> TestResult {
    let mut programs = fs::read_dir("/usr/bin")?
        .map(|entry| Ok(entry?.path()))
        .collect::<io::Result<Vec<_>>>()?;
    programs.sort();
    let mut setuid = None;
    for program in programs {
        if setuid_of_root(&program)? {
            setuid = Some(program);
            break;
        }
    }
    let path = setuid.ok_or("fixture: /usr/bin has no setuid program of root")?;
    assert_eq!(
        refusal(&path),
        Some(message(
            &path,
            "is setuid",
            &format!("an administrator must run \"chmod u-s {}\"", path.display())
        ))
    );
    Ok(())
}

#[test]
fn a_program_that_starts_no_sandbox_is_refused() -> TestResult {
    let path = fs::canonicalize("/usr/bin/false")?;
    assert_eq!(
        refusal(&path),
        Some(message(
            &path,
            "cannot start a sandbox (no message)",
            "run \"sh scripts/setup.sh\" and follow its steps"
        ))
    );
    Ok(())
}
