mod claude;
mod codex;
mod fake;
mod launch;
mod transcript;

use serde_json::Value;
use std::path::PathBuf;

pub use claude::Claude;
pub use codex::Codex;
pub use fake::Fake;
pub use transcript::{State, Transcript};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Edit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Task<'a> {
    pub prompt: &'a str,
    pub model: &'a str,
    pub instructions: &'a str,
    pub access: Access,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Stop {
    Interrupt,
    Marker(PathBuf),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub set: Vec<(&'static str, &'static str)>,
    pub stdin: String,
    pub stop: Stop,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Probe {
    pub program: PathBuf,
    pub version: &'static [&'static str],
    pub login: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Answer<'a> {
    pub exit: Option<i32>,
    pub stdout: &'a str,
    pub stderr: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Inventory {
    pub pinned: bool,
    pub signed_in: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    Session(String),
    CommandStarted(String),
    CommandFinished(String),
    Activity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub cache_read: u64,
    pub cache_written: u64,
    pub output: u64,
    pub whole_session: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Ending {
    Finished,
    Failed(String),
    Stopped,
    Incomplete,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Report {
    pub ending: Ending,
    pub session: Option<String>,
    pub usage: Option<Usage>,
}

pub trait Adapter: Sync {
    fn run(&self, task: &Task) -> Result<Launch>;
    fn resume(&self, task: &Task, session: &str) -> Result<Launch>;
    fn read(&self, line: &Value, state: &mut State) -> Result<()>;
    fn probe(&self) -> Probe;
    fn inventory(&self, version: Answer, login: Answer) -> Inventory;
}

pub fn by_name(name: &str) -> Result<&'static dyn Adapter> {
    match name {
        "claude-code" => Ok(&Claude),
        "codex" => Ok(&Codex),
        other => Err(format!("unknown Engine: {other}").into()),
    }
}

impl Answer<'_> {
    fn is_line(&self, expected: &str) -> bool {
        self.exit == Some(0) && self.stdout.lines().eq([expected])
    }
}

fn text<'a>(object: &'a Value, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

fn needed<'a>(object: &'a Value, key: &str) -> Result<&'a str> {
    text(object, key)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("missing or invalid {key}").into())
}
