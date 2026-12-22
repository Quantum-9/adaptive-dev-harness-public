use adapter::{
    Access, Adapter, Answer, Claude, Codex, Ending, Event, Fake, Inventory, Launch, Probe, Result,
    Stop, Task, Transcript, Usage, by_name,
};
use std::path::PathBuf;

const PROMPT: &str = "-p \"quoted\"\nλ";
const ROLE: &str = "-role \"quoted\" \\\n\r\t\u{8}\u{c}\u{1f}\u{7f} λ";
const TOML_ROLE: &str = r#""-role \"quoted\" \\\n\r\t\b\f\u001f\u007f λ""#;
const MODEL: &str = "m-1._:/@";
const SESSION: &str = "s-1._:/@";

type LaunchCase<'a> = (
    &'a dyn Adapter,
    Launch,
    &'static [&'static str],
    &'static [&'static str],
);

fn fake() -> Fake {
    Fake {
        program: "fake-engine".into(),
        marker: "stop marker".into(),
    }
}

fn claude_args(access: Access) -> Vec<String> {
    let tools = match access {
        Access::Read => "Read",
        Access::Edit => "Bash,Edit,Read,Write",
    };
    [
        "--print",
        "--output-format=stream-json",
        "--verbose",
        "--safe-mode",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--permission-mode=dontAsk",
        "--permission-prompts=none",
        &format!("--tools={tools}"),
        &format!("--allowed-tools={tools}"),
        &format!("--model={MODEL}"),
        &format!("--append-system-prompt={ROLE}"),
    ]
    .map(str::to_owned)
    .to_vec()
}

fn codex_args(access: Access) -> Vec<String> {
    let sandbox = match access {
        Access::Read => "read-only",
        Access::Edit => "workspace-write",
    };
    [
        "exec",
        "--json",
        "--color=never",
        "--strict-config",
        "--ignore-user-config",
        "--ignore-rules",
        "--disable=plugins",
        "--disable=apps",
        r#"--config=approval_policy="never""#,
        r#"--config=web_search="disabled""#,
        "--config=project_doc_max_bytes=0",
        &format!("--config=developer_instructions={TOML_ROLE}"),
        &format!("--model={MODEL}"),
        &format!("--sandbox={sandbox}"),
    ]
    .map(str::to_owned)
    .to_vec()
}

fn fake_args(access: Access) -> Vec<String> {
    let mode = match access {
        Access::Read => "--access=read",
        Access::Edit => "--access=edit",
    };
    [
        "--marker=stop marker",
        &format!("--role={ROLE}"),
        &format!("--model={MODEL}"),
        mode,
    ]
    .map(str::to_owned)
    .to_vec()
}

#[test]
fn launch_and_resume_preserve_prompt_and_role_with_both_access_modes() {
    let fake = fake();
    for access in [Access::Read, Access::Edit] {
        let task = Task {
            prompt: PROMPT,
            model: MODEL,
            instructions: ROLE,
            access,
        };
        let claude = Launch {
            program: "claude".into(),
            args: claude_args(access),
            set: vec![
                ("DISABLE_AUTOUPDATER", "1"),
                ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
            ],
            stdin: PROMPT.into(),
            stop: Stop::Interrupt,
        };
        let codex = Launch {
            program: "codex".into(),
            args: codex_args(access),
            set: vec![],
            stdin: PROMPT.into(),
            stop: Stop::Interrupt,
        };
        let fake_launch = Launch {
            program: fake.program.clone(),
            args: fake_args(access),
            set: vec![],
            stdin: PROMPT.into(),
            stop: Stop::Marker(fake.marker.clone()),
        };
        let cases: [LaunchCase<'_>; 3] = [
            (&Claude, claude, &[], &["--resume=s-1._:/@"]),
            (
                &Codex,
                codex,
                &["--no-subagents", "-"],
                &["resume", SESSION, "-"],
            ),
            (&fake, fake_launch, &[], &["--resume=s-1._:/@"]),
        ];
        for (adapter, base, run_suffix, resume_suffix) in cases {
            for (session, suffix) in [(None, run_suffix), (Some(SESSION), resume_suffix)] {
                let mut expected = base.clone();
                expected
                    .args
                    .extend(suffix.iter().copied().map(str::to_owned));
                let actual = match session {
                    None => adapter.run(&task),
                    Some(name) => adapter.resume(&task, name),
                };
                assert_eq!(actual.map_err(|error| error.to_string()), Ok(expected));
            }
        }
    }
}

#[test]
fn control_rejects_invalid_names_and_empty_or_invalid_text() {
    let fake = fake();
    let adapters: [&dyn Adapter; 3] = [&fake, &Claude, &Codex];
    let task = Task {
        prompt: PROMPT,
        model: MODEL,
        instructions: ROLE,
        access: Access::Read,
    };
    for adapter in adapters {
        for invalid in [
            "", "-x", ".x", "/x", "@x", "_x", "m β", "β", "m\n", "m\"", "m=x", "m\0",
        ] {
            let invalid_task = Task {
                model: invalid,
                ..task
            };
            assert!(adapter.run(&invalid_task).is_err(), "model {invalid:?}");
            assert!(
                adapter.resume(&invalid_task, SESSION).is_err(),
                "model {invalid:?}"
            );
            assert!(
                adapter.resume(&task, invalid).is_err(),
                "session {invalid:?}"
            );
        }
        for invalid_task in [
            Task { prompt: "", ..task },
            Task {
                prompt: " \u{85}\u{2003}\r",
                ..task
            },
            Task {
                instructions: "",
                ..task
            },
            Task {
                instructions: "\u{a0}\n",
                ..task
            },
            Task {
                instructions: "role\0text",
                ..task
            },
        ] {
            assert!(adapter.run(&invalid_task).is_err(), "{invalid_task:?}");
            assert!(
                adapter.resume(&invalid_task, SESSION).is_err(),
                "{invalid_task:?}"
            );
        }
    }
    let empty_marker = Fake {
        marker: PathBuf::new(),
        ..fake
    };
    assert!(empty_marker.run(&task).is_err());
    assert!(empty_marker.resume(&task, SESSION).is_err());
}

#[test]
fn registry_names_only_the_real_adapters() -> Result<()> {
    assert_eq!(by_name("claude-code")?.probe(), Claude.probe());
    assert_eq!(by_name("codex")?.probe(), Codex.probe());
    for name in ["fake", "claude", "CODEX", "codex ", ""] {
        assert!(by_name(name).is_err(), "{name}");
    }
    Ok(())
}

struct InventoryCase<'a> {
    adapter: &'a dyn Adapter,
    program: PathBuf,
    login_args: &'static [&'static str],
    version: &'static str,
    signed_in: Answer<'static>,
    signed_out: Answer<'static>,
}

fn inventory_cases(fake: &Fake) -> [InventoryCase<'_>; 3] {
    [
        InventoryCase {
            adapter: fake,
            program: fake.program.clone(),
            login_args: &["--login"],
            version: "fake-engine 0.0.0",
            signed_in: Answer {
                exit: Some(0),
                stdout: "signed in\r\n",
                stderr: "",
            },
            signed_out: Answer {
                exit: Some(0),
                stdout: "signed in\n\n",
                stderr: "signed in",
            },
        },
        InventoryCase {
            adapter: &Claude,
            program: "claude".into(),
            login_args: &["auth", "status"],
            version: "2.1.347 (Claude Code)",
            signed_in: Answer {
                exit: Some(0),
                stdout: "{\"loggedIn\":true}\n",
                stderr: "",
            },
            signed_out: Answer {
                exit: Some(0),
                stdout: "{\"loggedIn\":true",
                stderr: "{\"loggedIn\":true}",
            },
        },
        InventoryCase {
            adapter: &Codex,
            program: "codex".into(),
            login_args: &["login", "status"],
            version: "codex-cli 0.179.0",
            signed_in: Answer {
                exit: Some(0),
                stdout: "",
                stderr: "notice\nLogged in using a test account\r\n",
            },
            signed_out: Answer {
                exit: Some(0),
                stdout: " Logged in using test",
                stderr: "Logged in using \u{2003}\n",
            },
        },
    ]
}

#[test]
fn probe_names_the_program_and_inventory_arguments() {
    for case in inventory_cases(&fake()) {
        let probe = Probe {
            program: case.program,
            version: &["--version"],
            login: case.login_args,
        };
        assert_eq!(case.adapter.probe(), probe);
    }
}

#[test]
fn inventory_requires_exact_version_and_positive_login() {
    for case in inventory_cases(&fake()) {
        for (suffix, pinned) in [
            ("", true),
            ("\n", true),
            ("\r\n", true),
            ("\n\n", false),
            (" ", false),
        ] {
            let stdout = format!("{}{suffix}", case.version);
            let version = Answer {
                exit: Some(0),
                stdout: &stdout,
                stderr: "diagnostic",
            };
            assert_eq!(
                case.adapter.inventory(version, case.signed_in),
                Inventory {
                    pinned,
                    signed_in: true
                }
            );
            assert_eq!(
                case.adapter.inventory(version, case.signed_out),
                Inventory {
                    pinned,
                    signed_in: false
                }
            );
        }
        let version = Answer {
            exit: Some(0),
            stdout: case.version,
            stderr: "",
        };
        for exit in [None, Some(1)] {
            assert_eq!(
                case.adapter
                    .inventory(Answer { exit, ..version }, case.signed_in),
                Inventory {
                    pinned: false,
                    signed_in: true
                }
            );
            assert_eq!(
                case.adapter.inventory(
                    version,
                    Answer {
                        exit,
                        ..case.signed_in
                    }
                ),
                Inventory {
                    pinned: true,
                    signed_in: false
                }
            );
        }
    }
}

#[test]
fn shared_events_and_report_include_normalized_usage() -> Result<()> {
    let fake = fake();
    let cases: [(&dyn Adapter, &[u8], bool); 3] = [
        (&fake, br#"{"type":"session","id":"s"}
{"type":"start","id":"c"}
{"type":"end","id":"c"}
{"type":"done","usage":{"input":5,"cache_read":2,"cache_written":3,"output":7}}
"#, false),
        (&Claude, br#"{"type":"system","subtype":"init","session_id":"s","claude_code_version":"2.1.347"}
{"type":"assistant","message":{"content":[{"type":"tool_use","id":"c"}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c"}]}}
{"type":"result","is_error":false,"subtype":"success","usage":{"input_tokens":5,"cache_read_input_tokens":2,"cache_creation_input_tokens":3,"output_tokens":7}}
"#, false),
        (&Codex, br#"{"type":"thread.started","thread_id":"s"}
{"type":"turn.started"}
{"type":"item.started","item":{"id":"c","type":"command_execution"}}
{"type":"item.completed","item":{"id":"c","type":"agent_message"}}
{"type":"turn.completed","usage":{"input_tokens":7,"cached_input_tokens":2,"cache_write_input_tokens":3,"output_tokens":7}}
"#, true),
    ];
    for (adapter, bytes, whole_session) in cases {
        let mut transcript = Transcript::new(adapter, None);
        let mut events = vec![Event::Activity, Event::Session("s".into())];
        events.extend(whole_session.then_some(Event::Activity));
        events.extend([
            Event::Activity,
            Event::CommandStarted("c".into()),
            Event::Activity,
            Event::CommandFinished("c".into()),
            Event::Activity,
        ]);
        let expected = adapter::Report {
            ending: Ending::Finished,
            session: Some("s".into()),
            usage: Some(Usage {
                input: 5,
                cache_read: 2,
                cache_written: 3,
                output: 7,
                whole_session,
            }),
        };
        assert_eq!(
            (transcript.push(bytes)?, transcript.finish(Some(0), true)),
            (events, expected)
        );
    }
    Ok(())
}
