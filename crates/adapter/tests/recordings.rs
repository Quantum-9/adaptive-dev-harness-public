use adapter::{Adapter, Claude, Codex, Ending, Event, Report, Result, Transcript, Usage};

const CLAUDE_FINISHED: &str = "6adc031f-87dd-447e-a181-e633900e4f34";
const CLAUDE_READ: &str = "dfa9bcd8-81e3-403a-bea9-2ea4ee61ae37";
const CODEX_FINISHED: &str = "01a29ac9-36fe-73a1-993e-da97daa364c4";
const CODEX_READ: &str = "01a29e46-6968-7e60-b0a0-6294546d2c19";
const REFUSAL: &str =
    r#"{"type":"error","error":{"type":"invalid_request_error","message":"mock refusal"}}"#;

macro_rules! recording {
    ($file:literal) => {
        include_bytes!(concat!(
            "../../../docs/adapters/recordings/",
            $file,
            ".jsonl"
        ))
    };
}

fn usage(
    input: u64,
    cache_read: u64,
    cache_written: u64,
    output: u64,
    whole_session: bool,
) -> Usage {
    Usage {
        input,
        cache_read,
        cache_written,
        output,
        whole_session,
    }
}

const CLAUDE_FULL: Usage = Usage {
    input: 20,
    cache_read: 6,
    cache_written: 4,
    output: 10,
    whole_session: false,
};
const CODEX_FULL: Usage = Usage {
    input: 14,
    cache_read: 6,
    cache_written: 0,
    output: 10,
    whole_session: true,
};

fn expected_events(session: &str, lines: &[Option<Event>]) -> Vec<Event> {
    let mut events = vec![Event::Activity, Event::Session(session.into())];
    for event in lines {
        events.push(Event::Activity);
        events.extend(event.clone());
    }
    events
}

fn command(id: &str) -> [Option<Event>; 2] {
    [
        Some(Event::CommandStarted(id.into())),
        Some(Event::CommandFinished(id.into())),
    ]
}

fn replay(
    adapter: &dyn Adapter,
    bytes: &[u8],
    resumed: Option<&str>,
    exit: i32,
    expected: &(Vec<Event>, Report),
) -> Result<()> {
    let mut transcript = Transcript::new(adapter, resumed);
    let whole = (transcript.push(bytes)?, transcript.finish(Some(exit), true));
    for split in 0..=bytes.len() {
        let (first, second) = bytes.split_at(split);
        let mut transcript = Transcript::new(adapter, resumed);
        let mut events = transcript.push(first)?;
        events.extend(transcript.push(second)?);
        let actual = (events, transcript.finish(Some(exit), true));
        assert_eq!(actual, whole, "split at byte {split}");
    }
    assert_eq!(&whole, expected, "whole recording");
    Ok(())
}

macro_rules! replay_case {
    ($test:ident, $file:literal, $adapter:expr, $resumed:expr, $exit:expr,
        $session:expr, $ending:expr, $usage:expr, $lines:expr) => {
        #[test]
        fn $test() -> Result<()> {
            let expected = (
                expected_events($session, &$lines),
                Report {
                    ending: $ending,
                    session: Some($session.into()),
                    usage: $usage,
                },
            );
            replay(&$adapter, recording!($file), $resumed, $exit, &expected)
        }
    };
}

fn claude_command(id: &str, resumed: bool) -> Vec<Option<Event>> {
    let mut lines = Vec::new();
    lines.extend((!resumed).then_some(None));
    lines.extend(command(id));
    lines.extend([None, None]);
    lines
}

fn codex_command() -> Vec<Option<Event>> {
    let mut lines = vec![None, None];
    lines.extend(command("item_1"));
    lines.extend([None, None]);
    lines
}

replay_case!(
    claude_finished,
    "claude-finished",
    Claude,
    None,
    0,
    CLAUDE_FINISHED,
    Ending::Finished,
    Some(CLAUDE_FULL),
    claude_command("toolu_1", false)
);
replay_case!(
    claude_command_failed,
    "claude-command-failed",
    Claude,
    None,
    0,
    "0b867f90-7a90-4723-8aff-d0296459dbce",
    Ending::Finished,
    Some(CLAUDE_FULL),
    claude_command("toolu_1", false)
);
replay_case!(
    claude_refusal_with_success_subtype,
    "claude-failed",
    Claude,
    None,
    1,
    "d3009ad3-0b96-4d95-8bcb-1757627a961f",
    Ending::Failed("API Error: 400 mock refusal".into()),
    Some(usage(0, 0, 0, 0, false)),
    [None, None, None]
);
replay_case!(
    claude_interrupted_with_zero_exit,
    "claude-interrupted",
    Claude,
    None,
    0,
    "7b7d1d52-87c1-4fa7-b752-ce66b29ec280",
    Ending::Failed("aborted_tools".into()),
    Some(usage(10, 3, 2, 5, false)),
    [
        None,
        Some(Event::CommandStarted("toolu_1".into())),
        None,
        None,
        Some(Event::CommandFinished("toolu_1".into())),
        None,
        None
    ]
);
replay_case!(
    claude_resumed,
    "claude-resumed",
    Claude,
    Some(CLAUDE_FINISHED),
    0,
    CLAUDE_FINISHED,
    Ending::Finished,
    Some(usage(10, 3, 2, 5, false)),
    [None, None]
);
replay_case!(
    claude_read,
    "claude-read",
    Claude,
    None,
    0,
    CLAUDE_READ,
    Ending::Finished,
    Some(CLAUDE_FULL),
    claude_command("toolu_0", false)
);
replay_case!(
    claude_read_resumed,
    "claude-read-resumed",
    Claude,
    Some(CLAUDE_READ),
    0,
    CLAUDE_READ,
    Ending::Finished,
    Some(CLAUDE_FULL),
    claude_command("toolu_1", true)
);

replay_case!(
    codex_finished,
    "codex-finished",
    Codex,
    None,
    0,
    CODEX_FINISHED,
    Ending::Finished,
    Some(CODEX_FULL),
    codex_command()
);
replay_case!(
    codex_command_failed,
    "codex-command-failed",
    Codex,
    None,
    0,
    "01a29ac9-370a-76a3-84d0-f1271e335665",
    Ending::Finished,
    Some(CODEX_FULL),
    codex_command()
);
replay_case!(
    codex_failed,
    "codex-failed",
    Codex,
    None,
    1,
    "01a29ac9-3707-77d0-997a-53c79f96025b",
    Ending::Failed(REFUSAL.into()),
    None,
    [None, None, None, None]
);
replay_case!(
    codex_interrupted_without_end,
    "codex-interrupted",
    Codex,
    None,
    1,
    "01a29ac9-36fc-7921-8a2a-b2a6e0db9793",
    Ending::Failed("exit code 1".into()),
    None,
    [None, None, Some(Event::CommandStarted("item_1".into()))]
);
replay_case!(
    codex_resumed,
    "codex-resumed",
    Codex,
    Some(CODEX_FINISHED),
    0,
    CODEX_FINISHED,
    Ending::Finished,
    Some(usage(21, 9, 0, 15, true)),
    [None, None, None, None]
);
replay_case!(
    codex_read,
    "codex-read",
    Codex,
    None,
    0,
    CODEX_READ,
    Ending::Finished,
    Some(CODEX_FULL),
    codex_command()
);
replay_case!(
    codex_read_resumed,
    "codex-read-resumed",
    Codex,
    Some(CODEX_READ),
    0,
    CODEX_READ,
    Ending::Finished,
    Some(usage(28, 12, 0, 20, true)),
    codex_command()
);

#[test]
fn wrong_resume_session_is_rejected_without_claiming_it() {
    let cases: [(&dyn Adapter, &[u8]); 4] = [
        (&Claude, recording!("claude-resumed")),
        (&Claude, recording!("claude-read-resumed")),
        (&Codex, recording!("codex-resumed")),
        (&Codex, recording!("codex-read-resumed")),
    ];
    for (adapter, bytes) in cases {
        let mut transcript = Transcript::new(adapter, Some("different-session"));
        assert!(
            transcript.push(bytes).is_err(),
            "accepted wrong resume session"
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
}

fn stop_on_command(adapter: &dyn Adapter, bytes: &[u8], exit: i32) -> Result<Report> {
    let mut transcript = Transcript::new(adapter, None);
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        let events = transcript.push(line)?;
        if events
            .iter()
            .any(|event| matches!(event, Event::CommandStarted(_)))
        {
            transcript.stop();
        }
    }
    Ok(transcript.finish(Some(exit), true))
}

#[test]
fn recorded_interrupts_are_stopped_when_controller_acts_at_command_start() -> Result<()> {
    assert_eq!(
        stop_on_command(&Claude, recording!("claude-interrupted"), 0)?,
        Report {
            ending: Ending::Stopped,
            session: Some("7b7d1d52-87c1-4fa7-b752-ce66b29ec280".into()),
            usage: Some(usage(10, 3, 2, 5, false)),
        }
    );
    assert_eq!(
        stop_on_command(&Codex, recording!("codex-interrupted"), 1)?,
        Report {
            ending: Ending::Stopped,
            session: Some("01a29ac9-36fc-7921-8a2a-b2a6e0db9793".into()),
            usage: None,
        }
    );
    Ok(())
}
