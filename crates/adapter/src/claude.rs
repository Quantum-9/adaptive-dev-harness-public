use crate::{Adapter, Answer, Inventory, Launch, Probe, Result, State, Task};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Claude;

impl Adapter for Claude {
    fn run(&self, _task: &Task) -> Result<Launch> {
        Err("not built".into())
    }

    fn resume(&self, _task: &Task, _session: &str) -> Result<Launch> {
        Err("not built".into())
    }

    fn read(&self, _line: &Value, _state: &mut State) -> Result<()> {
        Ok(())
    }

    fn probe(&self) -> Probe {
        Probe {
            program: PathBuf::new(),
            version: &[],
            login: &[],
        }
    }

    fn inventory(&self, _version: Answer, _login: Answer) -> Inventory {
        Inventory {
            pinned: false,
            signed_in: false,
        }
    }
}
