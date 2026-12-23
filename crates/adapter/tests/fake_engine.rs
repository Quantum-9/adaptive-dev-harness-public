use adapter::Result;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

const BINARY: &str = env!("CARGO_BIN_EXE_fake-engine");
const DEADLINE: Duration = Duration::from_secs(5);
static NEXT_MARKER: AtomicUsize = AtomicUsize::new(0);

struct Marker(PathBuf);

impl Marker {
    fn new() -> Result<Self> {
        let folder = std::env::temp_dir().join(format!(
            "adapter-fake-{}-{}",
            std::process::id(),
            NEXT_MARKER.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&folder)?;
        Ok(Self(folder))
    }

    fn path(&self) -> PathBuf {
        self.0.join("stop")
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        drop(fs::remove_file(self.path()));
        drop(fs::remove_dir(&self.0));
    }
}

type Lines = Receiver<io::Result<Vec<u8>>>;

fn lines(stream: impl Read + Send + 'static) -> Lines {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = Vec::new();
            let item = match reader.read_until(b'\n', &mut line) {
                Ok(0) => return,
                Ok(_) => Ok(line),
                Err(error) => {
                    drop(sender.send(Err(error)));
                    return;
                }
            };
            if sender.send(item).is_err() {
                return;
            }
        }
    });
    receiver
}

struct Engine {
    child: Child,
    stdout: Lines,
    stderr: Lines,
}

impl Engine {
    fn start(marker: &Path, args: &[&str], prompt: &[u8]) -> Result<Self> {
        let mut marker_arg = std::ffi::OsString::from("--marker=");
        marker_arg.push(marker);
        let mut child = Command::new(BINARY)
            .arg(marker_arg)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or("no fake Engine stdin")?;
        let stdout = lines(child.stdout.take().ok_or("no fake Engine stdout")?);
        let stderr = lines(child.stderr.take().ok_or("no fake Engine stderr")?);
        let engine = Self {
            child,
            stdout,
            stderr,
        };
        stdin.write_all(prompt)?;
        drop(stdin);
        Ok(engine)
    }

    fn wait(&mut self, timeout: Duration) -> Result<Option<ExitStatus>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(Some(status));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            thread::sleep(left.min(Duration::from_millis(10)));
        }
    }

    fn output(&mut self) -> Result<(Option<i32>, Vec<Vec<u8>>, bool)> {
        let code = self
            .wait(DEADLINE)?
            .ok_or("fake Engine did not exit")?
            .code();
        let stdout = drain(&self.stdout)?;
        let stderr = drain(&self.stderr)?;
        Ok((code, stdout, !stderr.is_empty()))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            drop(self.child.kill());
            drop(self.child.wait());
        }
    }
}

fn drain(stream: &Lines) -> Result<Vec<Vec<u8>>> {
    let end = Instant::now() + DEADLINE;
    let mut output = Vec::new();
    loop {
        match stream.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(line) => output.push(line?),
            Err(RecvTimeoutError::Disconnected) => return Ok(output),
            Err(error @ RecvTimeoutError::Timeout) => return Err(error.into()),
        }
    }
}

fn done() -> Value {
    json!({"type":"done","usage":{"input":1,"cache_read":0,"cache_written":0,"output":1}})
}

fn session(id: &str) -> Value {
    json!({"type":"session","id":id})
}

fn json_lines(stdout: &[Vec<u8>]) -> Result<Vec<Value>> {
    stdout
        .iter()
        .map(|line| Ok(serde_json::from_slice(line)?))
        .collect()
}

#[test]
fn prompt_lines_emit_session_commands_model_text_and_verbatim_raw() -> Result<()> {
    let marker = Marker::new()?;
    let prompt = "start a b\r\nsay λ\rinside\nend a b\nsay\nraw  x\r\nraw";
    let (exit, stdout, stderr) = Engine::start(
        &marker.path(),
        &["--resume=old", "--resume=resumed"],
        prompt.as_bytes(),
    )?
    .output()?;
    let expected = vec![
        session("resumed"),
        json!({"type":"start","id":"a b"}),
        json!({"type":"say","text":"λ\rinside"}),
        json!({"type":"end","id":"a b"}),
        json!({"type":"say","text":""}),
        done(),
    ];
    let [first @ .., raw, empty, last] = stdout.as_slice() else {
        return Err(format!("missing output lines, got {stdout:?}").into());
    };
    let mut decoded = json_lines(first)?;
    decoded.push(serde_json::from_slice(last)?);
    assert_eq!(
        (exit, decoded, raw.as_slice(), empty.as_slice(), stderr),
        (
            Some(0),
            expected,
            b" x\n".as_slice(),
            b"\n".as_slice(),
            false
        )
    );
    Ok(())
}

#[test]
fn fail_and_exit_stop_prompt_without_processing_further_lines() -> Result<()> {
    let marker = Marker::new()?;
    let mut failure = done();
    failure["error"] = json!("refused");
    for (prompt, code, events) in [
        (
            "fail refused\nsay unreachable",
            1,
            vec![session("fake-session"), failure],
        ),
        (
            "exit 003\nsay unreachable",
            3,
            vec![session("fake-session")],
        ),
        ("", 0, vec![session("fake-session"), done()]),
    ] {
        let (actual_code, stdout, stderr) =
            Engine::start(&marker.path(), &[], prompt.as_bytes())?.output()?;
        assert_eq!(
            (actual_code, json_lines(&stdout)?, stderr),
            (Some(code), events, false),
            "{prompt:?}"
        );
    }
    Ok(())
}

#[test]
fn invalid_lines_and_non_utf8_stdin_exit_two() -> Result<()> {
    let marker = Marker::new()?;
    let announced = vec![session("fake-session")];
    for prompt in [
        b"start".as_slice(),
        b"end ",
        b"unknown word",
        b"\n",
        b"wait extra",
        b"hang extra",
        b"exit 256",
        b"exit +1",
        b"child 18446744073709551616",
    ] {
        let (code, stdout, stderr) = Engine::start(&marker.path(), &[], prompt)?.output()?;
        assert_eq!(
            (code, json_lines(&stdout)?, stderr),
            (Some(2), announced.clone(), true),
            "{prompt:?}"
        );
    }
    let (code, stdout, _) = Engine::start(&marker.path(), &[], b"say ok\n\xff")?.output()?;
    assert_eq!((code, stdout), (Some(2), vec![]));
    Ok(())
}

#[cfg(any(unix, windows))]
#[test]
fn non_unicode_argument_exits_two_before_printing_stdout() -> Result<()> {
    #[cfg(unix)]
    let invalid = {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(vec![0xff])
    };
    #[cfg(windows)]
    let invalid = {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&[0xd800])
    };
    let output = Command::new(BINARY)
        .arg("--marker=marker")
        .arg(invalid)
        .output()?;
    assert_eq!(
        (
            output.status.code(),
            output.stdout,
            !output.stderr.is_empty()
        ),
        (Some(2), Vec::new(), true),
    );
    Ok(())
}

#[test]
fn arguments_without_a_known_name_and_a_value_exit_two_before_printing_stdout() -> Result<()> {
    for args in [
        [].as_slice(),
        &["--marker="],
        &["--marker"],
        &["--marker=marker", "--marker="],
        &["--marker=marker", "--role="],
        &["--marker=marker", "--model="],
        &["--marker=marker", "--access="],
        &["--marker=marker", "--resume="],
        &["--marker=marker", "--role"],
        &["--marker=marker", "--unknown=value"],
    ] {
        let output = Command::new(BINARY).args(args).output()?;
        assert_eq!(
            (
                output.status.code(),
                output.stdout,
                !output.stderr.is_empty()
            ),
            (Some(2), Vec::new(), true),
            "{args:?}"
        );
    }
    Ok(())
}

#[test]
fn role_model_and_access_arguments_are_accepted_and_ignored() -> Result<()> {
    let marker = Marker::new()?;
    let role = "--role=-role \"quoted\" --marker=\nλ";
    for (args, id) in [
        ([role].as_slice(), "fake-session"),
        (&["--model=m-1._:/@"], "fake-session"),
        (&["--access=read"], "fake-session"),
        (&["--access=edit"], "fake-session"),
        (&[role, "--model=m", "--access=read"], "fake-session"),
        (&[role, "--model=m", "--access=edit", "--resume=old"], "old"),
        (
            &["--role=a", "--role=b", "--model=a", "--model=b"],
            "fake-session",
        ),
    ] {
        let (code, stdout, stderr) = Engine::start(&marker.path(), args, b"")?.output()?;
        assert_eq!(
            (code, json_lines(&stdout)?, stderr),
            (Some(0), vec![session(id), done()], false),
            "{args:?}"
        );
    }
    Ok(())
}

#[test]
fn invalid_prompt_line_exits_two_even_when_stderr_cannot_be_written() -> Result<()> {
    let scratch = Marker::new()?;
    let input = scratch.path();
    fs::write(&input, b"invalid\n")?;
    #[cfg(target_os = "linux")]
    let mut stderr = fs::OpenOptions::new().write(true).open("/dev/full")?;
    #[cfg(not(target_os = "linux"))]
    let mut stderr = fs::File::open(&input)?;
    assert!(
        stderr.write_all(b"probe").is_err(),
        "stderr destination accepts writes"
    );
    let output = Command::new(BINARY)
        .arg("--marker=marker")
        .stdin(Stdio::from(fs::File::open(&input)?))
        .stderr(Stdio::from(stderr))
        .output()?;
    assert_eq!(
        (
            output.status.code(),
            serde_json::Deserializer::from_slice(&output.stdout)
                .into_iter::<Value>()
                .collect::<serde_json::Result<Vec<_>>>()?
        ),
        (Some(2), vec![session("fake-session")]),
    );
    Ok(())
}

#[test]
fn wait_exits_only_when_the_marker_exists() -> Result<()> {
    let marker = Marker::new()?;
    let mut engine = Engine::start(&marker.path(), &[], b"wait\nsay unreachable")?;
    let first = engine.stdout.recv_timeout(DEADLINE)??;
    assert_eq!(
        serde_json::from_slice::<Value>(&first)?,
        session("fake-session")
    );
    assert_eq!(engine.wait(Duration::from_millis(150))?, None);
    fs::write(marker.path(), [])?;
    assert_eq!(engine.output()?, (Some(0), vec![], false));
    let (code, stdout, stderr) = Engine::start(&marker.path(), &[], b"wait")?.output()?;
    assert_eq!(
        (code, json_lines(&stdout)?, stderr),
        (Some(0), vec![session("fake-session")], false)
    );
    Ok(())
}

#[test]
fn hang_ignores_the_marker_until_killed() -> Result<()> {
    let marker = Marker::new()?;
    let mut engine = Engine::start(&marker.path(), &[], b"hang")?;
    let first = engine.stdout.recv_timeout(DEADLINE)??;
    assert_eq!(
        serde_json::from_slice::<Value>(&first)?,
        session("fake-session")
    );
    fs::write(marker.path(), [])?;
    assert_eq!(engine.wait(Duration::from_millis(250))?, None);
    engine.child.kill()?;
    assert!(
        engine.wait(DEADLINE)?.is_some(),
        "killed Engine did not exit"
    );
    assert_eq!(drain(&engine.stdout)?, Vec::<Vec<u8>>::new());
    Ok(())
}

#[test]
fn child_outlives_engine_and_keeps_both_pipes_open() -> Result<()> {
    let marker = Marker::new()?;
    let mut engine = Engine::start(&marker.path(), &[], b"child 3000\nsay parent")?;
    let code = engine
        .wait(Duration::from_secs(2))?
        .ok_or("parent waited for child")?
        .code();
    assert_eq!(code, Some(0));
    let mut stdout = Vec::new();
    for _ in 0..3 {
        stdout.push(engine.stdout.recv_timeout(Duration::from_millis(200))??);
    }
    for stream in [&engine.stdout, &engine.stderr] {
        assert!(
            matches!(
                stream.recv_timeout(Duration::from_millis(150)),
                Err(RecvTimeoutError::Timeout)
            ),
            "pipe did not remain open after parent exit"
        );
    }
    stdout.extend(drain(&engine.stdout)?);
    assert_eq!(
        json_lines(&stdout)?,
        vec![
            session("fake-session"),
            json!({"type":"say","text":"parent"}),
            done()
        ]
    );
    assert_eq!(drain(&engine.stderr)?, Vec::<Vec<u8>>::new());
    Ok(())
}
