use adapter::{Adapter, Claude, Codex, Ending, Fake, Transcript};
use proptest::{collection, prelude::*, test_runner::TestCaseError};
use serde_json::json;
use std::collections::BTreeSet;

fn fake() -> Fake {
    Fake {
        program: "fake-engine".into(),
        marker: "marker".into(),
    }
}

type SessionSequence<'a> = (&'a dyn Adapter, &'static [u8], &'static [u8]);

fn session_sequences(fake: &Fake) -> [SessionSequence<'_>; 3] {
    [
        (fake, b"{\"type\":\"session\",\"id\":\"s\"}\n", b"{\"type\":\"done\"}\n"),
        (&Claude, b"{\"type\":\"system\",\"subtype\":\"init\",\"claude_code_version\":\"2.1.347\",\"session_id\":\"s\"}\n",
            b"{\"type\":\"result\",\"is_error\":false,\"subtype\":\"success\"}\n"),
        (&Codex, b"{\"type\":\"thread.started\",\"thread_id\":\"s\"}\n{\"type\":\"turn.started\"}\n",
            b"{\"type\":\"turn.completed\"}\n"),
    ]
}

fn valid_middle(text: &[String]) -> Vec<u8> {
    let mut middle = Vec::new();
    for text in text {
        middle.extend(
            json!({"type":"future.event","text":text})
                .to_string()
                .bytes(),
        );
        middle.extend(b"\r\n");
    }
    middle
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Start(u8),
    Close(u8),
    Turn,
    Error,
    Clean,
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        (0..4u8).prop_map(Action::Start),
        (0..4u8).prop_map(Action::Close),
        Just(Action::Turn),
        Just(Action::Error),
        Just(Action::Clean),
    ]
}

fn action_line(action: Action) -> serde_json::Value {
    match action {
        Action::Start(id) => json!({"type":"start","id":id.to_string()}),
        Action::Close(id) => json!({"type":"end","id":id.to_string()}),
        Action::Turn => json!({"type":"session","id":"s"}),
        Action::Error => json!({"type":"done","error":"refused"}),
        Action::Clean => json!({"type":"done"}),
    }
}

fn observe_order(actions: &[Action]) -> (Vec<u8>, bool) {
    let mut bytes = b"{\"type\":\"session\",\"id\":\"s\"}\n".to_vec();
    let mut open = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut has_error = false;
    let mut invalid = false;
    for &action in actions {
        bytes.extend(action_line(action).to_string().bytes());
        bytes.push(b'\n');
        match action {
            Action::Start(id) => {
                invalid |= !seen.insert(id);
                open.insert(id);
            }
            Action::Close(id) => invalid |= !open.remove(&id),
            Action::Error => has_error = true,
            Action::Turn | Action::Clean => {}
        }
    }
    bytes.extend(b"{\"type\":\"done\"}\n");
    (bytes, invalid || has_error || !open.is_empty())
}

proptest! {
    #[test]
    fn control_arbitrary_splits_preserve_events_and_report(
        text in collection::vec(collection::vec(any::<char>(), 0..20).prop_map(|chars| chars.into_iter().collect::<String>()), 0..12),
        sizes in collection::vec(0..250_usize, 0..30),
    ) {
        let fake = fake();
        let middle = valid_middle(&text);
        for (adapter, start, end) in session_sequences(&fake) {
            let bytes = [start, &middle, end].concat();
            let mut whole = Transcript::new(adapter, None);
            let flat = whole.push(&bytes).map_err(|error| TestCaseError::fail(error.to_string()))?;
            let expected = (flat, whole.finish(Some(0), true));

            let mut split = Transcript::new(adapter, None);
            let mut events = Vec::new();
            let mut remaining = bytes.as_slice();
            for size in &sizes {
                let (chunk, tail) = remaining.split_at((*size).min(remaining.len()));
                events.extend(split.push(chunk).map_err(|error| TestCaseError::fail(error.to_string()))?);
                remaining = tail;
            }
            events.extend(split.push(remaining).map_err(|error| TestCaseError::fail(error.to_string()))?);
            prop_assert_eq!((events, split.finish(Some(0), true)), expected);
        }
    }

    #[test]
    fn control_no_order_finishes_with_open_commands_or_an_error(actions in collection::vec(action(), 0..48)) {
        let fake = fake();
        let (bytes, blocked) = observe_order(&actions);
        let mut transcript = Transcript::new(&fake, None);
        let accepted = transcript.push(&bytes).is_ok();
        let ending = transcript.finish(Some(0), true).ending;
        if blocked || !accepted {
            prop_assert_ne!(ending, Ending::Finished);
        }
    }
}
