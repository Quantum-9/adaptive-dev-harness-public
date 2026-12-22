use crate::launch::check;
use crate::{
    Access, Adapter, Answer, Inventory, Launch, Probe, Result, State, Stop, Task, Usage, needed,
    text,
};
use serde_json::Value;

const VERSION: &str = "0.179.0";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Codex;

fn toml_string(text: &str) -> Result<String> {
    Ok(serde_json::to_string(text)?.replace('\u{7f}', "\\u007f"))
}

fn launch(task: &Task, session: Option<&str>) -> Result<Launch> {
    check(task, session)?;
    let sandbox = match task.access {
        Access::Read => "read-only",
        Access::Edit => "workspace-write",
    };
    let mut args: Vec<String> = [
        "exec",
        "--json",
        "--color=never",
        "--strict-config",
        "--ignore-user-config",
        "--ignore-rules",
        "--disable=plugins",
        "--disable=apps",
        "--config=approval_policy=\"never\"",
        "--config=web_search=\"disabled\"",
        "--config=project_doc_max_bytes=0",
    ]
    .map(Into::into)
    .into();
    args.extend([
        format!(
            "--config=developer_instructions={}",
            toml_string(task.instructions)?
        ),
        format!("--model={}", task.model),
        format!("--sandbox={sandbox}"),
    ]);
    match session {
        Some(name) => args.extend(["resume".into(), name.into()]),
        None => args.push("--no-subagents".into()),
    }
    args.push("-".into());
    Ok(Launch {
        program: "codex".into(),
        args,
        set: Vec::new(),
        stdin: task.prompt.into(),
        stop: Stop::Interrupt,
    })
}

fn item(line: &Value) -> Result<(&str, &str)> {
    let item = line.get("item").ok_or("missing item")?;
    Ok((needed(item, "id")?, needed(item, "type")?))
}

fn is_command(kind: &str) -> bool {
    !matches!(kind, "todo_list" | "reasoning" | "agent_message" | "error")
}

fn usage(line: &Value) -> Option<Usage> {
    let usage = line.get("usage")?;
    let count = |key| usage.get(key).and_then(Value::as_u64);
    let cached = count("cached_input_tokens")?;
    Some(Usage {
        input: count("input_tokens")?.checked_sub(cached)?,
        cache_read: cached,
        cache_written: count("cache_write_input_tokens")?,
        output: count("output_tokens")?,
        whole_session: true,
    })
}

impl Adapter for Codex {
    fn run(&self, task: &Task) -> Result<Launch> {
        launch(task, None)
    }

    fn resume(&self, task: &Task, session: &str) -> Result<Launch> {
        launch(task, Some(session))
    }

    fn read(&self, line: &Value, state: &mut State) -> Result<()> {
        match text(line, "type") {
            Some("thread.started") => state.session(needed(line, "thread_id")?)?,
            Some("turn.started") => state.turn(),
            Some("item.started") => {
                let (id, kind) = item(line)?;
                if is_command(kind) {
                    state.start(id)?;
                }
            }
            Some("item.completed") => {
                let (id, _) = item(line)?;
                if state.has_started(id) {
                    state.finish(id)?;
                }
            }
            Some("turn.completed") => state.end(None, usage(line)),
            Some("turn.failed") => {
                let error = line.get("error").ok_or("missing error")?;
                let message = text(error, "message").ok_or("missing or invalid message")?;
                state.end(Some(message), usage(line));
            }
            _ => (),
        }
        Ok(())
    }

    fn probe(&self) -> Probe {
        Probe {
            program: "codex".into(),
            version: &["--version"],
            login: &["login", "status"],
        }
    }

    fn inventory(&self, version: Answer, login: Answer) -> Inventory {
        let mut lines = login.stdout.lines().chain(login.stderr.lines());
        Inventory {
            pinned: version.is_line(&format!("codex-cli {VERSION}")),
            signed_in: login.exit == Some(0)
                && lines.any(|line| {
                    line.strip_prefix("Logged in using ")
                        .is_some_and(|way| !way.trim().is_empty())
                }),
        }
    }
}
