use crate::launch::check;
use crate::{
    Access, Adapter, Answer, Inventory, Launch, Probe, Result, State, Stop, Task, Usage, needed,
    text,
};
use serde_json::Value;

const VERSION: &str = "2.1.347";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Claude;

fn launch(task: &Task, session: Option<&str>) -> Result<Launch> {
    check(task, session)?;
    let tools = match task.access {
        Access::Read => "Read",
        Access::Edit => "Bash,Edit,Read,Write",
    };
    let mut args: Vec<String> = [
        "--print",
        "--output-format=stream-json",
        "--verbose",
        "--safe-mode",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--permission-mode=dontAsk",
        "--permission-prompts=none",
    ]
    .map(Into::into)
    .into();
    args.extend([
        format!("--tools={tools}"),
        format!("--allowed-tools={tools}"),
        format!("--model={}", task.model),
        format!("--append-system-prompt={}", task.instructions),
    ]);
    args.extend(session.map(|name| format!("--resume={name}")));
    Ok(Launch {
        program: "claude".into(),
        args,
        set: vec![
            ("DISABLE_AUTOUPDATER", "1"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ],
        stdin: task.prompt.into(),
        stop: Stop::Interrupt,
    })
}

fn content(line: &Value) -> Option<&Value> {
    line.get("message")?.get("content")
}

fn blocks<'a>(
    content: Option<&'a Value>,
    kind: &'a str,
) -> Result<impl Iterator<Item = &'a Value>> {
    let list = content
        .and_then(Value::as_array)
        .ok_or("missing or invalid message.content")?;
    Ok(list
        .iter()
        .filter(move |block| text(block, "type") == Some(kind)))
}

fn usage(result: &Value) -> Option<Usage> {
    let usage = result.get("usage")?;
    let count = |key| usage.get(key).and_then(Value::as_u64);
    Some(Usage {
        input: count("input_tokens")?,
        cache_read: count("cache_read_input_tokens")?,
        cache_written: count("cache_creation_input_tokens")?,
        output: count("output_tokens")?,
        whole_session: false,
    })
}

fn end(line: &Value, state: &mut State) -> Result<()> {
    let subtype = needed(line, "subtype")?;
    let failed = line
        .get("is_error")
        .and_then(Value::as_bool)
        .ok_or("missing or invalid is_error")?
        || subtype != "success";
    let reason = ["result", "terminal_reason", "subtype"]
        .into_iter()
        .filter_map(|key| text(line, key))
        .find(|reason| !reason.is_empty() && *reason != "success")
        .unwrap_or_default();
    state.end(failed.then_some(reason), usage(line));
    Ok(())
}

impl Adapter for Claude {
    fn run(&self, task: &Task) -> Result<Launch> {
        launch(task, None)
    }

    fn resume(&self, task: &Task, session: &str) -> Result<Launch> {
        launch(task, Some(session))
    }

    fn read(&self, line: &Value, state: &mut State) -> Result<()> {
        if let Some(id) = text(line, "session_id") {
            state.session(id)?;
        }
        match text(line, "type") {
            Some("system") if text(line, "subtype") == Some("init") => {
                needed(line, "session_id")?;
                if needed(line, "claude_code_version")? != VERSION {
                    return Err("Claude Code is not the pinned version".into());
                }
                state.turn();
            }
            Some("assistant") => {
                for block in blocks(content(line), "tool_use")? {
                    state.start(needed(block, "id")?)?;
                }
            }
            Some("user") if !content(line).is_some_and(Value::is_string) => {
                for block in blocks(content(line), "tool_result")? {
                    state.finish(needed(block, "tool_use_id")?)?;
                }
            }
            Some("result") => end(line, state)?,
            _ => (),
        }
        Ok(())
    }

    fn probe(&self) -> Probe {
        Probe {
            program: "claude".into(),
            version: &["--version"],
            login: &["auth", "status"],
        }
    }

    fn inventory(&self, version: Answer, login: Answer) -> Inventory {
        let answer = serde_json::from_str::<Value>(login.stdout).unwrap_or_default();
        Inventory {
            pinned: version.is_line(&format!("{VERSION} (Claude Code)")),
            signed_in: login.exit == Some(0) && answer.get("loggedIn") == Some(&Value::Bool(true)),
        }
    }
}
