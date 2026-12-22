use crate::launch::check;
use crate::{
    Access, Adapter, Answer, Inventory, Launch, Probe, Result, State, Stop, Task, Usage, needed,
    text,
};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fake {
    pub program: PathBuf,
    pub marker: PathBuf,
}

impl Fake {
    fn launch(&self, task: &Task, session: Option<&str>) -> Result<Launch> {
        check(task, session)?;
        let marker = self
            .marker
            .to_str()
            .filter(|path| !path.is_empty())
            .ok_or("invalid marker path")?;
        let access = match task.access {
            Access::Read => "read",
            Access::Edit => "edit",
        };
        let mut args = vec![
            format!("--marker={marker}"),
            format!("--role={}", task.instructions),
            format!("--model={}", task.model),
            format!("--access={access}"),
        ];
        args.extend(session.map(|name| format!("--resume={name}")));
        Ok(Launch {
            program: self.program.clone(),
            args,
            set: Vec::new(),
            stdin: task.prompt.into(),
            stop: Stop::Marker(self.marker.clone()),
        })
    }
}

fn usage(line: &Value) -> Option<Usage> {
    let usage = line.get("usage")?;
    let count = |key| usage.get(key).and_then(Value::as_u64);
    Some(Usage {
        input: count("input")?,
        cache_read: count("cache_read")?,
        cache_written: count("cache_written")?,
        output: count("output")?,
        whole_session: false,
    })
}

impl Adapter for Fake {
    fn run(&self, task: &Task) -> Result<Launch> {
        self.launch(task, None)
    }

    fn resume(&self, task: &Task, session: &str) -> Result<Launch> {
        self.launch(task, Some(session))
    }

    fn read(&self, line: &Value, state: &mut State) -> Result<()> {
        match text(line, "type") {
            Some("session") => {
                state.session(needed(line, "id")?)?;
                state.turn();
            }
            Some("start") => state.start(needed(line, "id")?)?,
            Some("end") => state.finish(needed(line, "id")?)?,
            Some("done") => {
                let error = line
                    .get("error")
                    .map(|error| error.as_str().ok_or("invalid error"))
                    .transpose()?;
                state.end(error, usage(line));
            }
            _ => (),
        }
        Ok(())
    }

    fn probe(&self) -> Probe {
        Probe {
            program: self.program.clone(),
            version: &["--version"],
            login: &["--login"],
        }
    }

    fn inventory(&self, version: Answer, login: Answer) -> Inventory {
        Inventory {
            pinned: version.is_line("fake-engine 0.0.0"),
            signed_in: login.is_line("signed in"),
        }
    }
}
