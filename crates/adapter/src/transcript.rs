use crate::{Adapter, Ending, Event, Report, Result, Usage};
use serde_json::Value;
use std::collections::BTreeSet;

const LINE_LIMIT: usize = 16 * 1024 * 1024;
const REASON_LIMIT: usize = 500;

#[derive(Clone)]
enum Cause {
    Failed(String),
    Unreadable,
    Stopped,
}

#[derive(Default)]
pub struct State {
    resumed: Option<String>,
    session: Option<String>,
    open: BTreeSet<String>,
    started: BTreeSet<String>,
    cause: Option<Cause>,
    begun: bool,
    clean: bool,
    usage: Option<Usage>,
    events: Vec<Event>,
}

impl State {
    pub fn session(&mut self, id: &str) -> Result<()> {
        let expected = self.session.as_deref().or(self.resumed.as_deref());
        if id.is_empty() || expected.is_some_and(|known| known != id) {
            return Err("the Engine named another session".into());
        }
        if self.session.is_none() {
            self.session = Some(id.into());
            self.events.push(Event::Session(id.into()));
        }
        Ok(())
    }

    pub fn turn(&mut self) {
        self.begun = true;
        self.cancel();
    }

    fn has_failed(&self) -> bool {
        matches!(self.cause, Some(Cause::Failed(_)))
    }

    fn cancel(&mut self) {
        if !self.has_failed() {
            self.clean = false;
            self.usage = None;
        }
    }

    pub fn start(&mut self, id: &str) -> Result<()> {
        if !self.started.insert(id.into()) {
            return Err("a command started twice".into());
        }
        self.open.insert(id.into());
        self.cancel();
        self.events.push(Event::CommandStarted(id.into()));
        Ok(())
    }

    #[must_use]
    pub fn has_started(&self, id: &str) -> bool {
        self.started.contains(id)
    }

    pub fn finish(&mut self, id: &str) -> Result<()> {
        if !self.open.remove(id) {
            return Err("a command ended that was not open".into());
        }
        self.events.push(Event::CommandFinished(id.into()));
        Ok(())
    }

    pub fn end(&mut self, error: Option<&str>, usage: Option<Usage>) {
        if self.has_failed() || (error.is_none() && !self.begun) {
            return;
        }
        self.usage = usage;
        self.clean = error.is_none();
        if let Some(reason) = error {
            self.cause.get_or_insert_with(|| {
                let reason = if reason.is_empty() {
                    "the Engine reported an error"
                } else {
                    reason
                };
                Cause::Failed(reason.chars().take(REASON_LIMIT).collect())
            });
        }
    }
}

pub struct Transcript<'a> {
    adapter: &'a dyn Adapter,
    state: State,
    line: Vec<u8>,
    broken: bool,
}

impl<'a> Transcript<'a> {
    #[must_use]
    pub fn new(adapter: &'a dyn Adapter, resumed: Option<&str>) -> Self {
        Self {
            adapter,
            state: State {
                resumed: resumed.map(Into::into),
                ..State::default()
            },
            line: Vec::new(),
            broken: false,
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Event>> {
        if self.broken {
            return Err("the output was unreadable before".into());
        }
        if let Err(error) = self.split(bytes) {
            self.broken = true;
            self.state.cause.get_or_insert(Cause::Unreadable);
            return Err(error);
        }
        Ok(std::mem::take(&mut self.state.events))
    }

    pub fn stop(&mut self) {
        self.state.cause.get_or_insert(Cause::Stopped);
    }

    fn split(&mut self, bytes: &[u8]) -> Result<()> {
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            let (part, whole) = match piece.strip_suffix(b"\n") {
                Some(part) => (part, true),
                None => (piece, false),
            };
            if part.len() > LINE_LIMIT.saturating_sub(self.line.len()) {
                return Err("an output line is too long".into());
            }
            self.line.extend_from_slice(part);
            if whole {
                self.read()?;
                self.line.clear();
            }
        }
        Ok(())
    }

    fn read(&mut self) -> Result<()> {
        let line: Value = serde_json::from_slice(&self.line)?;
        if !line.is_object() {
            return Err("an output line is not a JSON object".into());
        }
        self.state.events.push(Event::Activity);
        let session = self.state.session.clone();
        let cause = self.state.cause.clone();
        let usage = self.state.usage;
        self.adapter.read(&line, &mut self.state).inspect_err(|_| {
            self.state.session = session;
            self.state.cause = cause;
            self.state.usage = usage;
        })
    }

    #[must_use]
    pub fn finish(self, exit: Option<i32>, whole: bool) -> Report {
        let State {
            session,
            open,
            cause,
            clean,
            usage,
            ..
        } = self.state;
        let whole = whole && self.line.is_empty() && open.is_empty() && session.is_some();
        let ending = match (cause, exit) {
            (Some(Cause::Failed(reason)), _) => Ending::Failed(reason),
            (Some(Cause::Stopped), _) => Ending::Stopped,
            (None, None) => Ending::Failed("ended by a signal".into()),
            (None, Some(0)) if clean && whole => Ending::Finished,
            (Some(Cause::Unreadable), _) | (None, Some(0)) => Ending::Incomplete,
            (None, Some(code)) => Ending::Failed(format!("exit code {code}")),
        };
        Report {
            ending,
            session,
            usage,
        }
    }
}
