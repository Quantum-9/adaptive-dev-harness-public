use adapter::{
    Adapter, Answer, Claude, Codex, Ending, Event, Fake, Inventory, Launch, Probe, Report, Result,
    State, Task, Transcript, Usage,
};
use serde_json::{Value, json};

const SESSION: &[u8] = b"{\"type\":\"session\",\"id\":\"s\"}\n";
const CLEAN: &[u8] = b"{\"type\":\"done\",\"usage\":{\"input\":1,\"cache_read\":2,\"cache_written\":3,\"output\":4}}\n";
const USAGE: Usage = Usage {
    input: 1,
    cache_read: 2,
    cache_written: 3,
    output: 4,
    whole_session: false,
};

fn fake() -> Fake {
    Fake {
        program: "fake-engine".into(),
        marker: "marker".into(),
    }
}

fn report(ending: Ending, usage: Option<Usage>) -> Report {
    Report {
        ending,
        session: Some("s".into()),
        usage,
    }
}

struct EndThenValidate;

impl Adapter for EndThenValidate {
    fn run(&self, task: &Task) -> Result<Launch> {
        fake().run(task)
    }

    fn resume(&self, task: &Task, session: &str) -> Result<Launch> {
        fake().resume(task, session)
    }

    fn read(&self, line: &Value, state: &mut State) -> Result<()> {
        if line.get("type").and_then(Value::as_str) == Some("prior") {
            state.session("s")?;
            state.turn();
            state.end(None, Some(USAGE));
            return Ok(());
        }
        state.end(Some("line error"), Some(Usage { input: 99, ..USAGE }));
        state.session("s")?;
        if line.get("accepted").and_then(Value::as_bool) != Some(true) {
            return Err("invalid line".into());
        }
        Ok(())
    }

    fn probe(&self) -> Probe {
        fake().probe()
    }

    fn inventory(&self, version: Answer, login: Answer) -> Inventory {
        fake().inventory(version, login)
    }
}

#[test]
fn rejected_adapter_line_rolls_back_error_session_and_usage() -> Result<()> {
    let rejected = b"{\"accepted\":false}\n";
    let mut empty = Transcript::new(&EndThenValidate, None);
    assert!(
        empty.push(rejected).is_err(),
        "adapter rejection was ignored"
    );
    assert_eq!(
        empty.finish(Some(0), true),
        Report {
            ending: Ending::Incomplete,
            session: None,
            usage: None
        },
    );

    let mut prior = Transcript::new(&EndThenValidate, None);
    assert!(
        prior
            .push(&[b"{\"type\":\"prior\"}\n".as_slice(), rejected].concat())
            .is_err(),
        "adapter rejection was ignored after a valid line",
    );
    assert_eq!(
        prior.finish(Some(0), true),
        report(Ending::Incomplete, Some(USAGE))
    );

    let mut accepted = Transcript::new(&EndThenValidate, None);
    assert_eq!(
        accepted.push(b"{\"accepted\":true}\n")?,
        vec![Event::Activity, Event::Session("s".into())],
    );
    assert_eq!(
        accepted.finish(Some(0), true),
        report(
            Ending::Failed("line error".into()),
            Some(Usage { input: 99, ..USAGE })
        ),
    );
    Ok(())
}

#[test]
fn clean_end_with_an_open_command_is_incomplete() -> Result<()> {
    let fake = fake();
    let mut transcript = Transcript::new(&fake, None);
    let bytes = [SESSION, b"{\"type\":\"start\",\"id\":\"c\"}\n", CLEAN].concat();
    let expected = vec![
        Event::Activity,
        Event::Session("s".into()),
        Event::Activity,
        Event::CommandStarted("c".into()),
        Event::Activity,
    ];
    assert_eq!(
        (transcript.push(&bytes)?, transcript.finish(Some(0), true)),
        (expected, report(Ending::Incomplete, Some(USAGE)))
    );
    Ok(())
}

#[test]
fn cut_last_line_is_not_decoded_and_prevents_finished() -> Result<()> {
    let fake = fake();
    for tail in [
        b"{\"type\":\"session\",\"id\":\"different\"}".as_slice(),
        b"\xff",
    ] {
        let mut transcript = Transcript::new(&fake, None);
        let events = transcript.push(&[SESSION, CLEAN, tail].concat())?;
        assert_eq!(
            (events, transcript.finish(Some(0), true)),
            (
                vec![Event::Activity, Event::Session("s".into()), Event::Activity],
                report(Ending::Incomplete, Some(USAGE)),
            )
        );
    }
    Ok(())
}

#[test]
fn line_limit_counts_cr_and_rejects_before_lf() -> Result<()> {
    let fake = fake();
    let mut transcript = Transcript::new(&fake, None);
    let events = transcript.push(&[SESSION, CLEAN].concat())?;
    let mut exact = vec![b' '; 16_777_216];
    exact
        .get_mut(..2)
        .ok_or("line must fit a JSON object")?
        .copy_from_slice(b"{}");
    assert_eq!(transcript.push(&exact)?, vec![]);
    assert!(
        transcript.push(b"\r").is_err(),
        "accepted a line over the limit without LF"
    );
    assert!(
        transcript.push(b"\n").is_err(),
        "accepted a push after a parse error"
    );
    assert_eq!(
        (events, transcript.finish(Some(0), true)),
        (
            vec![Event::Activity, Event::Session("s".into()), Event::Activity],
            report(Ending::Incomplete, Some(USAGE)),
        )
    );
    let mut transcript = Transcript::new(&fake, None);
    assert_eq!(transcript.push(&exact)?, vec![]);
    assert_eq!(transcript.push(b"\n")?, vec![Event::Activity]);
    Ok(())
}

#[test]
fn error_end_owns_report_even_after_a_clean_end_and_stop() -> Result<()> {
    let fake = fake();
    let mut transcript = Transcript::new(&fake, None);
    let error = b"{\"type\":\"done\",\"error\":\"refused\",\"usage\":{\"input\":0,\"cache_read\":0,\"cache_written\":0,\"output\":0}}\n";
    let mut events = transcript.push(&[SESSION, error].concat())?;
    transcript.stop();
    events.extend(transcript.push(CLEAN)?);
    assert_eq!(
        (events, transcript.finish(Some(0), true)),
        (
            vec![
                Event::Activity,
                Event::Session("s".into()),
                Event::Activity,
                Event::Activity
            ],
            report(
                Ending::Failed("refused".into()),
                Some(Usage {
                    input: 0,
                    cache_read: 0,
                    cache_written: 0,
                    output: 0,
                    whole_session: false,
                })
            ),
        )
    );
    Ok(())
}

#[test]
fn second_session_poisons_stream_but_keeps_prior_lines_in_report() {
    let fake = fake();
    let mut transcript = Transcript::new(&fake, None);
    assert!(
        transcript
            .push(&[SESSION, CLEAN, b"{\"type\":\"session\",\"id\":\"other\"}\n"].concat())
            .is_err(),
        "accepted a different session name"
    );
    assert!(
        transcript.push(CLEAN).is_err(),
        "accepted a push after a parse error"
    );
    transcript.stop();
    assert_eq!(
        transcript.finish(None, false),
        report(Ending::Incomplete, Some(USAGE))
    );
}

#[test]
fn changed_claude_version_rejects_the_whole_init_line() {
    let mut transcript = Transcript::new(&Claude, None);
    let bytes =
        br#"{"type":"system","subtype":"init","session_id":"s","claude_code_version":"9.9.9"}
"#;
    assert!(
        transcript.push(bytes).is_err(),
        "accepted a changed Claude Code version"
    );
    assert_eq!(
        transcript.finish(Some(0), true),
        Report {
            ending: Ending::Incomplete,
            session: None,
            usage: None,
        }
    );
}

#[test]
fn model_and_command_text_that_looks_like_events_is_only_activity() -> Result<()> {
    let mut transcript = Transcript::new(&Codex, None);
    let bytes = br#"{"type":"thread.started","thread_id":"s"}
{"type":"turn.started"}
{"type":"item.started","item":{"id":"c","type":"command_execution"}}
{"type":"item.completed","item":{"id":"c","type":"command_execution","aggregated_output":"{\"type\":\"thread.started\",\"thread_id\":\"other\"}\n"}}
{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"{\"type\":\"turn.failed\",\"error\":{\"message\":\"text\"}}"}}
{"type":"turn.completed"}
"#;
    let events = transcript.push(bytes)?;
    assert_eq!(
        (events, transcript.finish(Some(0), true)),
        (
            vec![
                Event::Activity,
                Event::Session("s".into()),
                Event::Activity,
                Event::Activity,
                Event::CommandStarted("c".into()),
                Event::Activity,
                Event::CommandFinished("c".into()),
                Event::Activity,
                Event::Activity
            ],
            report(Ending::Finished, None),
        )
    );
    Ok(())
}

#[test]
fn a_missing_usage_field_does_not_turn_into_zero_or_keep_prior_usage() -> Result<()> {
    let fake = fake();
    let mut transcript = Transcript::new(&fake, None);
    let bytes = [
        SESSION,
        CLEAN,
        b"{\"type\":\"done\",\"usage\":{\"input\":1,\"cache_read\":2,\"output\":4}}\n",
    ]
    .concat();
    let events = transcript.push(&bytes)?;
    assert_eq!(
        (events, transcript.finish(Some(0), true)),
        (
            vec![
                Event::Activity,
                Event::Session("s".into()),
                Event::Activity,
                Event::Activity
            ],
            report(Ending::Finished, None),
        )
    );
    Ok(())
}

const CLAUDE_INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s","claude_code_version":"2.1.347"}
"#;
const CLAUDE_CLEAN: &str = r#"{"type":"result","is_error":false,"subtype":"success","usage":{"input_tokens":1,"cache_read_input_tokens":2,"cache_creation_input_tokens":3,"output_tokens":4}}
"#;
const CLAUDE_COMMAND: &str = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"c"}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c"}]}}
"#;
const ERROR_USAGE: Usage = Usage {
    input: 5,
    cache_read: 6,
    cache_written: 7,
    output: 8,
    whole_session: false,
};

#[test]
fn claude_result_that_meets_only_one_clean_condition_reports_an_error() -> Result<()> {
    for (is_error, subtype, ending) in [
        (false, "success", Ending::Finished),
        (
            false,
            "error_max_turns",
            Ending::Failed("error_max_turns".into()),
        ),
        (
            true,
            "success",
            Ending::Failed("the Engine reported an error".into()),
        ),
    ] {
        let end = json!({
            "type": "result",
            "is_error": is_error,
            "subtype": subtype,
            "usage": {
                "input_tokens": 1,
                "cache_read_input_tokens": 2,
                "cache_creation_input_tokens": 3,
                "output_tokens": 4,
            },
        });
        let mut transcript = Transcript::new(&Claude, None);
        let events = transcript.push(format!("{CLAUDE_INIT}{end}\n").as_bytes())?;
        assert_eq!(
            (events, transcript.finish(Some(0), true)),
            (
                vec![Event::Activity, Event::Session("s".into()), Event::Activity],
                report(ending, Some(USAGE)),
            ),
            "is_error {is_error}, subtype {subtype}"
        );
    }
    Ok(())
}

#[test]
fn claude_user_content_as_a_text_is_only_activity() -> Result<()> {
    let start = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"c"}]}});
    let text = json!({"type":"user","message":{
        "content": r#"[{"type":"tool_result","tool_use_id":"c"}]"#,
    }});
    let close =
        json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c"}]}});
    let mut transcript = Transcript::new(&Claude, None);
    let events = transcript
        .push(format!("{CLAUDE_INIT}{start}\n{text}\n{close}\n{CLAUDE_CLEAN}").as_bytes())?;
    assert_eq!(
        (events, transcript.finish(Some(0), true)),
        (
            vec![
                Event::Activity,
                Event::Session("s".into()),
                Event::Activity,
                Event::CommandStarted("c".into()),
                Event::Activity,
                Event::Activity,
                Event::CommandFinished("c".into()),
                Event::Activity,
            ],
            report(Ending::Finished, Some(USAGE)),
        )
    );
    Ok(())
}

#[test]
fn claude_content_of_a_wrong_kind_is_the_reason_for_rejecting_its_line() -> Result<()> {
    for (kind, content) in [
        ("assistant", json!("text")),
        ("assistant", json!({"type":"text"})),
        ("assistant", Value::Null),
        ("user", json!({"type":"text"})),
        ("user", json!(1)),
        ("user", Value::Null),
    ] {
        let line = |content: &Value| {
            format!(
                "{}\n",
                json!({"type": kind, "message": {"content": content}})
            )
        };
        let mut transcript = Transcript::new(&Claude, None);
        assert_eq!(
            transcript.push(line(&json!([{"type":"text"}])).as_bytes())?,
            vec![Event::Activity],
            "{kind} with a list"
        );
        assert!(
            transcript.push(line(&content).as_bytes()).is_err(),
            "accepted {kind} content {content}"
        );
        assert_eq!(
            transcript.finish(Some(0), true),
            Report {
                ending: Ending::Incomplete,
                session: None,
                usage: None,
            }
        );
    }
    Ok(())
}

#[test]
fn codex_item_that_is_no_command_opens_and_ends_nothing() -> Result<()> {
    for kind in ["todo_list", "reasoning", "agent_message", "error"] {
        let item = |event: &str, id: &str, kind: &str| {
            format!("{}\n", json!({"type":event,"item":{"id":id,"type":kind}}))
        };
        let bytes = [
            "{\"type\":\"thread.started\",\"thread_id\":\"s\"}\n{\"type\":\"turn.started\"}\n",
            &item("item.started", "i", kind),
            &item("item.completed", "i", kind),
            &item("item.started", "i", "command_execution"),
            &item("item.completed", "i", "command_execution"),
            &item("item.started", "left open", kind),
            "{\"type\":\"turn.completed\"}\n",
        ]
        .concat();
        let mut transcript = Transcript::new(&Codex, None);
        let events = transcript.push(bytes.as_bytes())?;
        assert_eq!(
            (events, transcript.finish(Some(0), true)),
            (
                vec![
                    Event::Activity,
                    Event::Session("s".into()),
                    Event::Activity,
                    Event::Activity,
                    Event::Activity,
                    Event::Activity,
                    Event::CommandStarted("i".into()),
                    Event::Activity,
                    Event::CommandFinished("i".into()),
                    Event::Activity,
                    Event::Activity,
                ],
                report(Ending::Finished, None),
            ),
            "{kind}"
        );
    }
    Ok(())
}

struct EngineOutput<'a> {
    adapter: &'a dyn Adapter,
    opening: &'static str,
    turn: &'static str,
    command: &'static str,
    clean: &'static str,
    clean_usage: Usage,
    error: &'static str,
    error_usage: Option<Usage>,
}

fn engine_outputs(fake: &Fake) -> [EngineOutput<'_>; 3] {
    [
        EngineOutput {
            adapter: fake,
            opening: "{\"type\":\"session\",\"id\":\"s\"}\n",
            turn: "{\"type\":\"session\",\"id\":\"s\"}\n",
            command: "{\"type\":\"start\",\"id\":\"c\"}\n{\"type\":\"end\",\"id\":\"c\"}\n",
            clean: r#"{"type":"done","usage":{"input":1,"cache_read":2,"cache_written":3,"output":4}}
"#,
            clean_usage: USAGE,
            error: r#"{"type":"done","error":"refused","usage":{"input":5,"cache_read":6,"cache_written":7,"output":8}}
"#,
            error_usage: Some(ERROR_USAGE),
        },
        EngineOutput {
            adapter: &Claude,
            opening: CLAUDE_INIT,
            turn: CLAUDE_INIT,
            command: CLAUDE_COMMAND,
            clean: CLAUDE_CLEAN,
            clean_usage: USAGE,
            error: r#"{"type":"result","is_error":true,"subtype":"error_during_execution","result":"refused","usage":{"input_tokens":5,"cache_read_input_tokens":6,"cache_creation_input_tokens":7,"output_tokens":8}}
"#,
            error_usage: Some(ERROR_USAGE),
        },
        EngineOutput {
            adapter: &Codex,
            opening: "{\"type\":\"thread.started\",\"thread_id\":\"s\"}\n{\"type\":\"turn.started\"}\n",
            turn: "{\"type\":\"turn.started\"}\n",
            command: r#"{"type":"item.started","item":{"id":"c","type":"command_execution"}}
{"type":"item.completed","item":{"id":"c","type":"command_execution"}}
"#,
            clean: r#"{"type":"turn.completed","usage":{"input_tokens":3,"cached_input_tokens":2,"cache_write_input_tokens":3,"output_tokens":4}}
"#,
            clean_usage: Usage {
                whole_session: true,
                ..USAGE
            },
            error: "{\"type\":\"turn.failed\",\"error\":{\"message\":\"refused\"}}\n",
            error_usage: None,
        },
    ]
}

#[test]
fn a_new_turn_or_command_cancels_a_clean_end_and_its_usage() -> Result<()> {
    for engine in engine_outputs(&fake()) {
        let usage = Some(engine.clean_usage);
        let command_and_clean = [engine.command, engine.clean].concat();
        let turn_and_clean = [engine.turn, engine.clean].concat();
        for (later, ending, usage) in [
            ("", Ending::Finished, usage),
            (engine.turn, Ending::Incomplete, None),
            (engine.command, Ending::Incomplete, None),
            (&turn_and_clean, Ending::Finished, usage),
            (&command_and_clean, Ending::Finished, usage),
        ] {
            for (stopped, ending) in [(false, ending), (true, Ending::Stopped)] {
                let mut transcript = Transcript::new(engine.adapter, None);
                transcript.push([engine.opening, engine.clean].concat().as_bytes())?;
                if stopped {
                    transcript.stop();
                }
                transcript.push(later.as_bytes())?;
                assert_eq!(
                    transcript.finish(Some(0), true),
                    report(ending, usage),
                    "stopped {stopped}, after {}then {later}",
                    engine.clean
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_new_turn_or_command_keeps_an_error_end_as_the_cause() -> Result<()> {
    for engine in engine_outputs(&fake()) {
        let turn_command_and_clean = [engine.turn, engine.command, engine.clean].concat();
        for later in [engine.turn, engine.command, &turn_command_and_clean] {
            let mut transcript = Transcript::new(engine.adapter, None);
            transcript.push([engine.opening, engine.error, later].concat().as_bytes())?;
            assert_eq!(
                transcript.finish(Some(0), true),
                report(Ending::Failed("refused".into()), engine.error_usage),
                "after {}then {later}",
                engine.error
            );
        }
    }
    Ok(())
}
