use crate::fixture_stream::{FixtureStream, monitor};
use crate::lifecycle::Lifecycle;
use crate::storage::HoldReason;
use crate::supervisor::{Decision, Process, cleanup, start_helper};
use crate::timeout_policy::Policy;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const MINUTE: Duration = Duration::from_secs(60);
const GONE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug)]
pub(super) struct Exit {
    pub(super) after_seconds: u8,
    pub(super) code: u8,
}

#[derive(Debug)]
pub(super) struct Report {
    pub(super) outcome: Result<String, io::Error>,
    pub(super) decision: Decision,
    pub(super) wrote_for: Duration,
    pub(super) silent_for: Duration,
}

const ENGINE: &str = r#"
use std::io::{self, Write};
use std::{env, fs, process, thread, time};

fn main() -> io::Result<()> {
    let transcript = fs::read("transcript")?;
    let mut events = fs::OpenOptions::new().append(true).open("engine.events")?;
    events.write_all(&transcript)?;
    fs::write("written", "")?;
    let number = |index| env::args().nth(index).and_then(|word| word.parse::<u8>().ok());
    let (Some(pause), Some(code)) = (number(1), number(2)) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    thread::sleep(time::Duration::from_secs(pause.into()));
    process::exit(code.into())
}
"#;

pub(super) fn observe(policy: Policy, dir: &Path, text: &str, exit: Exit) -> io::Result<Report> {
    fs::write(dir.join("transcript"), text)?;
    let engine = compiled(dir)?;
    let output = OpenOptions::new()
        .append(true)
        .create_new(true)
        .open(dir.join("engine.output"))?;
    let run = Lifecycle::with_policy(Instant::now(), policy)?;
    let events = dir.join("engine.events");
    let stream = FixtureStream::create(&events, &run)?;
    let child = run.launch(None, |deadline| spawn(&engine, dir, output, exit, deadline))?;
    let launched = SystemTime::now();
    let outcome = monitor(stream, child, &run).map(|outcome| format!("{outcome:?}"));
    let decision = run.state().observed(run.started);
    cleanup(
        &run,
        None,
        HoldReason::Indeterminate,
        false,
        None,
        start_helper,
    )?;
    let ended = gone(&engine)?;
    if fs::read_to_string(events)? != text {
        return Err(io::Error::other("fixture: the Engine wrote no transcript"));
    }
    let written = fs::metadata(dir.join("written"))?.modified()?;
    Ok(Report {
        outcome,
        decision,
        wrote_for: written.duration_since(launched).unwrap_or_default(),
        silent_for: ended.duration_since(written).unwrap_or_default(),
    })
}

fn gone(engine: &Path) -> io::Result<SystemTime> {
    let limit = Instant::now() + GONE;
    while OpenOptions::new().write(true).open(engine).is_err() {
        if Instant::now() >= limit {
            return Err(io::Error::other("fixture: the Engine is still alive"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(SystemTime::now())
}

fn compiled(dir: &Path) -> io::Result<PathBuf> {
    let source = dir.join("engine.rs");
    let program = dir.join(format!("engine{}", std::env::consts::EXE_SUFFIX));
    fs::write(&source, ENGINE)?;
    let output = Command::new("rustc")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--edition", "2024", "-o"])
        .args([&program, &source])
        .output()?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(io::Error::other(reason));
    }
    Ok(program)
}

#[cfg(windows)]
fn spawn(engine: &Path, dir: &Path, output: File, exit: Exit, _: Instant) -> io::Result<Process> {
    fn wide(path: &Path) -> Vec<u16> {
        let text = path.to_string_lossy();
        let plain = text.strip_prefix(r"\\?\").unwrap_or(&text);
        plain.encode_utf16().chain([0]).collect()
    }
    let root = std::env::var("SystemRoot").map_err(io::Error::other)?;
    let epoch = File::create_new(dir.join("engine.epoch"))?;
    let arguments = format!("engine.exe {} {}", exit.after_seconds, exit.code);
    harness_os::start_windows_wide(
        &wide(engine),
        &mut wide(Path::new(&arguments)),
        &wide(dir),
        &wide(Path::new(&format!("SystemRoot={root}\0"))),
        Some(output.into()),
        &epoch,
        || Ok(()),
    )
}

#[cfg(target_os = "linux")]
fn spawn(
    engine: &Path,
    dir: &Path,
    output: File,
    exit: Exit,
    deadline: Instant,
) -> io::Result<Process> {
    let mut command = Command::new(engine);
    command
        .args([exit.after_seconds, exit.code].map(|number| number.to_string()))
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(output)
        .stderr(std::process::Stdio::null());
    Process::spawn(&mut command, deadline)
}

fn exited(case: &str, text: &str, code: u8) -> io::Result<Report> {
    super::in_scratch(&format!("transcript-{case}-{code}"), |root| {
        let policy = Policy {
            command: MINUTE,
            inactivity: MINUTE,
            wall: MINUTE,
            grace: Duration::from_millis(200),
        };
        observe(
            policy,
            root,
            text,
            Exit {
                after_seconds: 0,
                code,
            },
        )
    })
}

const COMPLETE: &str = "CMD+\nEVENT\nCMD-\n";
const UNFINISHED: [(&str, &str); 3] = [
    ("open-command", "CMD+\nEVENT\n"),
    ("cut-line", "CMD+\nCMD-\nEVE"),
    ("cut-command", "CMD+\nCM"),
];

fn assert_the_exit_code_is_kept(case: &str) -> TestResult {
    let expected = exited(&format!("before-{case}"), COMPLETE, 7)?.outcome?;
    let text = UNFINISHED
        .iter()
        .find_map(|(name, text)| (*name == case).then_some(*text))
        .ok_or("unknown case")?;
    let Report {
        outcome, decision, ..
    } = exited(case, text, 7)?;
    assert!(
        outcome.as_ref().is_ok_and(|outcome| *outcome == expected)
            || decision == Decision::EngineExit(7),
        "rule: a nonzero Engine exit is the cause after {case}, \
         not {outcome:?} with {decision:?}; a complete transcript gives {expected}"
    );
    Ok(())
}

#[test]
fn a_nonzero_exit_with_an_open_command_is_an_engine_failure() -> TestResult {
    assert_the_exit_code_is_kept("open-command")
}

#[test]
fn a_nonzero_exit_after_a_cut_line_is_an_engine_failure() -> TestResult {
    assert_the_exit_code_is_kept("cut-line")
}

#[test]
fn a_nonzero_exit_after_a_cut_line_in_a_command_is_an_engine_failure() -> TestResult {
    assert_the_exit_code_is_kept("cut-command")
}

#[test]
fn control_an_unfinished_transcript_is_never_a_success() -> TestResult {
    let success = exited("complete", COMPLETE, 0)?.outcome?;
    let failure = exited("complete", COMPLETE, 7)?.outcome?;
    assert_ne!(success, failure, "fixture: the exit code is visible");
    for (case, text) in UNFINISHED {
        let Report {
            outcome, decision, ..
        } = exited(case, text, 0)?;
        assert!(
            outcome.is_err(),
            "rule: ambiguous evidence is no success after {case}: {outcome:?}"
        );
        assert!(
            matches!(decision, Decision::Pending | Decision::Indeterminate),
            "rule: exit code 0 is no Engine failure after {case}: {decision:?}"
        );
    }
    Ok(())
}
