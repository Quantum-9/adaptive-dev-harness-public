use adapter::{Claude, Codex, Ending, Event, Fake, Report, Result, Transcript, Usage};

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
