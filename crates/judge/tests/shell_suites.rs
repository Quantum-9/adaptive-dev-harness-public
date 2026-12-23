#![cfg(target_os = "linux")]

use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{self, Command, ExitStatus, Stdio};

fn run_suite(name: &str) -> io::Result<ExitStatus> {
    let manifest = env::var_os("CARGO_MANIFEST_DIR")
        .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is not set"))?;
    let root = Path::new(&manifest)
        .ancestors()
        .nth(2)
        .ok_or_else(|| io::Error::other("the manifest folder has no checkout above it"))?;
    let built = Path::new(env!("CARGO_BIN_EXE_judge"));
    let folder = root.join("target/debug");
    let judge = folder.join("judge");
    if fs::canonicalize(&judge).ok() != Some(fs::canonicalize(built)?) {
        fs::create_dir_all(&folder)?;
        let staged = folder.join(format!("judge.{name}.{}", process::id()));
        fs::copy(built, &staged)?;
        fs::rename(&staged, &judge)?;
    }
    let mut suite = Command::new("sh");
    suite
        .arg(format!("tests/shell/{name}_test.sh"))
        .current_dir(root);
    for (variable, _) in env::vars_os() {
        let bytes = variable.as_encoded_bytes();
        let steers = [b"NEXTEST".as_slice(), b"RUST_", b"CARGO"]
            .iter()
            .any(|prefix| bytes.starts_with(prefix));
        if steers && variable != "CARGO_HOME" {
            suite.env_remove(variable);
        }
    }
    run_suite_command(suite)
}

fn run_suite_command(mut suite: Command) -> io::Result<ExitStatus> {
    let mut running = suite.stdout(Stdio::piped()).spawn()?;
    let output = running
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("the suite has no output"))?;
    let mut passed = false;
    for line in BufReader::new(output).split(b'\n') {
        let line = line?;
        passed |= line.starts_with(b"ok ");
        writeln!(io::stdout(), "{}", String::from_utf8_lossy(&line))?;
    }
    let status = running.wait()?;
    if status.success() && !passed {
        writeln!(io::stderr(), "no case of the suite passed")?;
        return Command::new("sh").args(["-c", "exit 1"]).status();
    }
    Ok(status)
}

#[test]
fn suite_that_only_skips_fails() -> io::Result<()> {
    let mut suite = Command::new("sh");
    suite.args([
        "-c",
        "printf '%s\\n' 'skip example: fixture unavailable' '0 passed, 0 failed, 1 skipped'",
    ]);
    let status = run_suite_command(suite)?;
    assert!(!status.success(), "all-skipped suite returned {status}");
    Ok(())
}

#[test]
fn suite_with_a_passing_case_and_a_skip_passes() -> io::Result<()> {
    let mut suite = Command::new("sh");
    suite.args(["-c", "printf '%s\\n' 'ok example' 'skip another: fixture unavailable' '1 passed, 0 failed, 1 skipped'"]);
    let status = run_suite_command(suite)?;
    assert!(
        status.success(),
        "suite with a passing case returned {status}"
    );
    Ok(())
}

#[test]
fn audit_suite_passes() {
    let status = run_suite("audit").unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn red_first_suite_passes() {
    let status = run_suite("red_first").unwrap();
    assert!(status.success(), "{status}");
}

#[test]
fn mutants_suite_passes() {
    let status = run_suite("mutants").unwrap();
    assert!(status.success(), "{status}");
}
