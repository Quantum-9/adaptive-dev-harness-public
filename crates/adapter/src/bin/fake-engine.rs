use serde_json::{Value, json};
use std::error::Error;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::str::FromStr;
use std::thread;
use std::time::Duration;

const POLL: Duration = Duration::from_millis(10);

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Options {
    marker: PathBuf,
    session: String,
}

fn print(line: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")?;
    out.flush()
}

fn emit(event: &Value) -> io::Result<()> {
    print(&event.to_string())
}

fn done(error: Option<&str>) -> io::Result<()> {
    let mut event = json!({
        "type": "done",
        "usage": {"input": 1, "cache_read": 0, "cache_written": 0, "output": 1},
    });
    if let (Some(text), Some(fields)) = (error, event.as_object_mut()) {
        fields.insert("error".into(), text.into());
    }
    emit(&event)
}

fn number<T: FromStr<Err: Error + 'static>>(digits: &str) -> Result<T> {
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("not a number: {digits}").into());
    }
    Ok(digits.parse()?)
}

fn child(milliseconds: &str) -> Result<Child> {
    let time: u64 = number(milliseconds)?;
    Ok(Command::new(std::env::current_exe()?)
        .arg(format!("--sleep={time}"))
        .stdin(Stdio::null())
        .spawn()?)
}

fn obey(prompt: &str, marker: &Path) -> Result<u8> {
    let mut children = Vec::new();
    for line in prompt.lines() {
        match line.split_once(' ').unwrap_or((line, "")) {
            ("start", id) if !id.is_empty() => emit(&json!({"type": "start", "id": id}))?,
            ("end", id) if !id.is_empty() => emit(&json!({"type": "end", "id": id}))?,
            ("say", text) => emit(&json!({"type": "say", "text": text}))?,
            ("raw", text) => print(text)?,
            ("fail", text) => {
                done(Some(text))?;
                return Ok(1);
            }
            ("exit", code) => return number(code),
            ("wait", "") => {
                while !marker.try_exists()? {
                    thread::sleep(POLL);
                }
                return Ok(0);
            }
            ("hang", "") => loop {
                thread::sleep(Duration::from_secs(60));
            },
            ("child", milliseconds) => children.push(child(milliseconds)?),
            _ => return Err(format!("unknown line: {line}").into()),
        }
    }
    done(None)?;
    Ok(0)
}

fn options() -> Result<Option<Options>> {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|argument| {
            argument
                .into_string()
                .map_err(|_| "an argument is not UTF-8")
        })
        .collect::<std::result::Result<Vec<String>, _>>()?;
    if let [only] = arguments.as_slice() {
        if only == "--version" {
            print(concat!("fake-engine ", env!("CARGO_PKG_VERSION")))?;
            return Ok(None);
        }
        if only == "--login" {
            print("signed in")?;
            return Ok(None);
        }
        if let Some(time) = only.strip_prefix("--sleep=") {
            thread::sleep(Duration::from_millis(number(time)?));
            return Ok(None);
        }
    }
    let mut marker = None;
    let mut session = "fake-session".to_owned();
    for argument in &arguments {
        match argument.split_once('=').unwrap_or((argument, "")) {
            (_, "") => return Err(format!("no value: {argument}").into()),
            ("--marker", path) => marker = Some(PathBuf::from(path)),
            ("--resume", name) => name.clone_into(&mut session),
            ("--role" | "--model" | "--access", _) => (),
            _ => return Err(format!("unknown argument: {argument}").into()),
        }
    }
    let marker = marker.ok_or("missing --marker")?;
    Ok(Some(Options { marker, session }))
}

fn run() -> Result<u8> {
    let Some(options) = options()? else {
        return Ok(0);
    };
    let mut prompt = String::new();
    io::stdin().read_to_string(&mut prompt)?;
    emit(&json!({"type": "session", "id": options.session}))?;
    obey(&prompt, &options.marker)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            drop(writeln!(io::stderr().lock(), "fake-engine: {error}"));
            ExitCode::from(2)
        }
    }
}
