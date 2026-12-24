use judge::events::{Run, failed_as_a_test, validate};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Value, json};

const REAL_FAILING_OUT: &str = r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"pkg","test_binary":"suite","kind":"test"}}
{"type":"test","event":"started","name":"pkg::suite$failing"}
{"type":"test","event":"failed","name":"pkg::suite$failing","exec_time":0.0121245,"stdout":"\nthread 'failing' (100) panicked at tests/suite.rs:6:12:\nassertion `left == right` failed: timeout: abort cancel\n  left: 1\n right: 2\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n"}
{"type":"suite","event":"failed","passed":0,"failed":1,"ignored":0,"measured":0,"filtered_out":3,"exec_time":0.0121245,"nextest":{"crate":"pkg","test_binary":"suite","kind":"test"}}
"#;
const REAL_FAILING_ERR: &str = r"   Compiling pkg v0.1.0 (/fixture)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.45s
────────────
 Nextest run ID 00000000-0000-4000-8000-000000000001 with nextest profile: default
    Starting 1 test across 1 binary (3 tests and 1 binary skipped)
        FAIL [   0.012s] (1/1) pkg::suite failing
────────────
     Summary [   0.013s] 1 test run: 0 passed, 1 failed, 3 skipped
        FAIL [   0.012s] (1/1) pkg::suite failing
error: test run failed
";
const REAL_PASSING_OUT: &str = r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"pkg","test_binary":"suite","kind":"test"}}
{"type":"test","event":"started","name":"pkg::suite$passing"}
{"type":"test","event":"ok","name":"pkg::suite$passing","exec_time":0.007021}
{"type":"suite","event":"ok","passed":1,"failed":0,"ignored":0,"measured":0,"filtered_out":3,"exec_time":0.007021,"nextest":{"crate":"pkg","test_binary":"suite","kind":"test"}}
"#;
const REAL_PASSING_ERR: &str = r"    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.01s
────────────
 Nextest run ID 00000000-0000-4000-8000-000000000002 with nextest profile: default
    Starting 1 test across 1 binary (3 tests and 1 binary skipped)
        PASS [   0.007s] (1/1) pkg::suite passing
────────────
     Summary [   0.007s] 1 test run: 1 passed, 3 skipped
";
const REAL_ABORTING_OUT: &str = r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"pkg","test_binary":"suite","kind":"test"}}
{"type":"test","event":"started","name":"pkg::suite$aborting"}
{"type":"test","event":"failed","name":"pkg::suite$aborting","exec_time":0.0091234,"stdout":""}
{"type":"suite","event":"failed","passed":0,"failed":1,"ignored":0,"measured":0,"filtered_out":3,"exec_time":0.0091234,"nextest":{"crate":"pkg","test_binary":"suite","kind":"test"}}
"#;
const REAL_ABORTING_ERR: &str = r"    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.01s
────────────
 Nextest run ID 00000000-0000-4000-8000-000000000003 with nextest profile: default
    Starting 1 test across 1 binary (3 tests and 1 binary skipped)
     SIGABRT [   0.009s] (1/1) pkg::suite aborting
────────────
     Summary [   0.010s] 1 test run: 0 passed, 1 failed, 3 skipped
     SIGABRT [   0.009s] (1/1) pkg::suite aborting
error: test run failed
";
const REAL_SLEEPING_OUT: &str = r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"pkg","test_binary":"suite","kind":"test"}}
{"type":"test","event":"started","name":"pkg::suite$sleeping"}
{"type":"test","event":"failed","name":"pkg::suite$sleeping","exec_time":1.0230012,"reason":"time limit exceeded"}
{"type":"suite","event":"failed","passed":0,"failed":1,"ignored":0,"measured":0,"filtered_out":3,"exec_time":1.0230012,"nextest":{"crate":"pkg","test_binary":"suite","kind":"test"}}
"#;
const REAL_SLEEPING_ERR: &str = r"    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.01s
────────────
 Nextest run ID 00000000-0000-4000-8000-000000000004 with nextest profile: default
    Starting 1 test across 1 binary (3 tests and 1 binary skipped)
 TERMINATING [>  1.000s] (───) pkg::suite sleeping
     TIMEOUT [   1.023s] (1/1) pkg::suite sleeping
────────────
     Summary [   1.025s] 1 test run: 0 passed, 1 timed out, 3 skipped
     TIMEOUT [   1.023s] (1/1) pkg::suite sleeping
error: test run failed
";

fn config(seed: u64, cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        ..Config::default()
    }
}

fn suite_object() -> Value {
    json!({
        "package-name": "pkg",
        "binary-id": "pkg::suite",
        "package-id": "path+file:///fixture#pkg@0.1.0",
        "kind": "test",
        "binary-name": "suite",
        "binary-path": "/fixture/target/debug/deps/suite",
        "build-platform": "target",
        "cwd": "/fixture",
        "status": "listed"
    })
}

fn nextest() -> Value {
    json!({"crate": "pkg", "test_binary": "suite", "kind": "test"})
}

fn events(red: bool, text: &str) -> Vec<Value> {
    let name = "pkg::suite$case";
    let (event, passed, failed) = if red { ("failed", 0, 1) } else { ("ok", 1, 0) };
    let result = if red {
        json!({"type": "test", "event": event, "name": name, "exec_time": 0.001, "stdout": text})
    } else {
        json!({"type": "test", "event": event, "name": name, "exec_time": 0.001})
    };
    vec![
        json!({"type": "suite", "event": "started", "test_count": 1, "nextest": nextest()}),
        json!({"type": "test", "event": "started", "name": name}),
        result,
        json!({"type": "suite", "event": event, "passed": passed, "failed": failed,
               "ignored": 0, "measured": 0, "filtered_out": 3, "exec_time": 0.001,
               "nextest": nextest()}),
    ]
}

fn event_line(event: &Value) -> String {
    let mut rest = event.clone();
    let kind = rest
        .as_object_mut()
        .and_then(|fields| fields.remove("type"));
    kind.map_or_else(
        || event.to_string(),
        |kind| {
            rest.to_string()
                .replacen('{', &format!("{{\"type\":{kind},"), 1)
        },
    )
}

fn bytes(events: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for event in events {
        out.extend_from_slice(event_line(event).as_bytes());
        out.push(b'\n');
    }
    out
}

fn status_line(status: &str) -> String {
    format!("{status:>11} [   0.005s] (1/1) pkg::suite case\n")
}

fn stderr_of(statuses: &[&str]) -> Vec<u8> {
    let mut text = String::from("────────────\n Nextest run ID x with nextest profile: default\n");
    text.push_str("    Starting 1 test across 1 binary (3 tests and 1 binary skipped)\n");
    for status in statuses {
        text.push_str(&status_line(status));
    }
    text.push_str("────────────\n     Summary [   0.006s] 1 test run: 1 failed, 3 skipped\nerror: test run failed\n");
    text.into_bytes()
}

fn judge(code: Option<i32>, stdout: &[u8], stderr: &[u8], red: bool) -> Result<(), String> {
    let run = Run {
        code,
        stdout,
        stderr,
    };
    validate(&run, &suite_object(), "case", red).map_err(|error| error.to_string())
}

fn red_with(statuses: &[&str]) -> Result<(), String> {
    judge(
        Some(100),
        &bytes(&events(true, "boom")),
        &stderr_of(statuses),
        true,
    )
}

fn control_with(statuses: &[&str]) -> Result<(), String> {
    judge(
        Some(0),
        &bytes(&events(false, "")),
        &stderr_of(statuses),
        false,
    )
}

fn red_stream(stream: &[Value]) -> Result<(), String> {
    judge(Some(100), &bytes(stream), &stderr_of(&["FAIL"]), true)
}

fn control_stream(stream: &[Value]) -> Result<(), String> {
    judge(Some(0), &bytes(stream), &stderr_of(&["PASS"]), false)
}

const OTHER_STATUSES: [&str; 6] = [
    "TIMEOUT",
    "XFAIL",
    "ABORT",
    "ABORT SIG 35",
    "SIGABRT",
    "SIGSEGV",
];

#[test]
fn red_run_with_a_failed_event_exit_100_and_a_fail_line_is_accepted() {
    assert_eq!(red_with(&["FAIL"]), Ok(()));
}

#[test]
fn red_run_accepts_fail_and_leak() {
    assert_eq!(red_with(&["FAIL + LEAK"]), Ok(()));
}

#[test]
fn red_run_accepts_slow_beside_fail() {
    assert_eq!(red_with(&["SLOW", "FAIL"]), Ok(()));
    assert_eq!(red_with(&["FAIL", "SLOW", "FAIL"]), Ok(()));
}

#[test]
fn red_run_accepts_the_fail_line_twice() {
    assert_eq!(red_with(&["FAIL", "FAIL"]), Ok(()));
}

#[test]
fn setup_script_status_does_not_reject_a_red_test() {
    let stderr = REAL_FAILING_ERR.replacen(
        "        FAIL [",
        concat!(
            "       SETUP [      1/2] warmup: rustc --version\n",
            "  SETUP LEAK [   0.020s] warmup: rustc --version\n",
            "       SETUP [      2/2] prepare: rustc --version\n",
            "  SETUP SLOW [>  0.010s] prepare: rustc --version\n",
            "  SETUP PASS [   0.032s] prepare: rustc --version\n",
            "        FAIL ["
        ),
        1,
    );
    let run = Run {
        code: Some(100),
        stdout: REAL_FAILING_OUT.as_bytes(),
        stderr: stderr.as_bytes(),
    };
    assert_eq!(
        validate(&run, &suite_object(), "failing", true).map_err(|error| error.to_string()),
        Ok(())
    );
}

#[test]
fn failing_setup_status_or_setup_only_cannot_be_red_evidence() {
    let failed = "  SETUP FAIL [   0.005s] prepare: rustc --version\n";
    let only_slow = "  SETUP PASS [   0.005s] prepare: rustc --version\n        SLOW [>  0.005s] (1/1) pkg::suite case\n";
    for (code, stdout, stderr) in [
        (105, Vec::new(), failed),
        (105, bytes(&events(true, "boom")), failed),
        (100, bytes(&events(true, "boom")), failed),
        (100, bytes(&events(true, "boom")), only_slow),
    ] {
        let got = judge(Some(code), &stdout, stderr.as_bytes(), true);
        assert!(got.is_err(), "{code} {stderr}");
    }
}

const SETUP_STDOUT: [&[u8]; 4] = [
    b"preparing the database\n",
    b"{\"level\":\"info\"}\n",
    b"caf\xe9\n",
    b"no line end",
];

const SETUP_STDERR: [&str; 3] = [
    "INFO [db] ready",
    "ERROR [   0.005s] x",
    "  SETUP FAIL [   0.005s] prepare: rustc --version",
];

fn judge_either(red: bool, stdout: &[u8], extra: &str) -> Result<(), String> {
    let (code, status) = if red { (100, "FAIL") } else { (0, "PASS") };
    let mut stderr = extra.as_bytes().to_vec();
    stderr.extend(stderr_of(&[status]));
    judge(Some(code), stdout, &stderr, red)
}

fn events_with(red: bool, position: usize, text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (index, event) in events(red, "boom").iter().enumerate() {
        if index == position {
            out.extend_from_slice(text);
        }
        out.extend(bytes(std::slice::from_ref(event)));
    }
    if position == 4 {
        out.extend_from_slice(text);
    }
    out
}

#[test]
fn setup_script_output_on_stdout_does_not_reject_a_test() {
    for red in [true, false] {
        for text in SETUP_STDOUT {
            for position in 0..=4 {
                let got = judge_either(red, &events_with(red, position, text), "");
                assert_eq!(got, Ok(()), "{red} {position} {text:?}");
            }
        }
        let all = events_with(red, 0, &SETUP_STDOUT.concat());
        assert_eq!(judge_either(red, &all, ""), Ok(()), "{red}");
    }
}

#[test]
fn setup_script_output_on_stderr_does_not_reject_a_test() {
    for red in [true, false] {
        let stdout = bytes(&events(red, "boom"));
        for line in SETUP_STDERR {
            let got = judge_either(red, &stdout, &format!("{line}\n"));
            assert_eq!(got, Ok(()), "{red} {line}");
        }
    }
}

#[test]
fn status_line_for_another_pair_is_ignored() {
    for end in [
        "(1/1) pkg::suite other",
        "(1/1) pkg::suite case extra",
        "(1/1) other-pkg::suite case",
        "(1/1) pkg::suite  case",
    ] {
        for red in [true, false] {
            let line = format!("     TIMEOUT [   0.005s] {end}\n");
            let got = judge_either(red, &bytes(&events(red, "boom")), &line);
            assert_eq!(got, Ok(()), "{red} {end}");
        }
    }
}

#[test]
fn status_line_for_another_pair_is_no_evidence() {
    let stderr = b"        FAIL [   0.005s] (1/1) pkg::suite other\n";
    assert!(judge(Some(100), &bytes(&events(true, "x")), stderr, true).is_err());
}

#[test]
fn bad_status_that_ends_with_the_pair_rejects_the_run() {
    for status in ["ABORT", "TIMEOUT", "TERMINATING", "TIMEOUT-PASS"] {
        for red in [true, false] {
            let got = judge_either(red, &bytes(&events(red, "boom")), &status_line(status));
            assert!(got.is_err(), "{red} {status}");
        }
    }
}

#[test]
fn setup_script_line_with_a_type_counts_as_an_event() {
    for text in [
        "{\"type\":\"info\"}\n",
        "{\"type\":\n",
        "ready {\"type\":\"info\"}\n",
        "{\"type\":\"test\",\"event\":\"ok\",\"name\":\"pkg::suite$case\"}\n",
    ] {
        for red in [true, false] {
            for position in 0..=4 {
                let got = judge_either(red, &events_with(red, position, text.as_bytes()), "");
                assert!(got.is_err(), "{red} {position} {text}");
            }
        }
    }
}

#[test]
fn json_line_that_does_not_begin_with_its_type_is_no_event() {
    for red in [true, false] {
        for text in [
            "{\"event\":\"ok\",\"name\":\"pkg::suite$case\",\"type\":\"test\"}\n",
            "{\"exec_time\":0.001,\"event\":\"failed\",\"name\":\"pkg::suite$case\",\"type\":\"test\"}\n",
            "{ \"type\":\"test\",\"event\":\"ok\",\"name\":\"pkg::suite$case\"}\n",
            "{\"type\" :\"test\",\"event\":\"ok\",\"name\":\"pkg::suite$case\"}\n",
        ] {
            for position in 0..=4 {
                let got = judge_either(red, &events_with(red, position, text.as_bytes()), "");
                assert_eq!(got, Ok(()), "{red} {position} {text}");
            }
        }
        for index in 0..4 {
            let mut stdout = Vec::new();
            for (place, event) in events(red, "boom").iter().enumerate() {
                if place == index {
                    stdout.extend_from_slice(format!("{event}\n").as_bytes());
                } else {
                    stdout.extend(bytes(std::slice::from_ref(event)));
                }
            }
            assert!(judge_either(red, &stdout, "").is_err(), "{red} {index}");
        }
    }
}

#[test]
fn text_after_an_event_on_its_line_rejects_the_run() {
    for red in [true, false] {
        let mut stdout = bytes(&events(red, "boom"));
        stdout.pop();
        stdout.extend_from_slice(b" trailing\n");
        assert!(judge_either(red, &stdout, "").is_err(), "{red}");
    }
}

fn testcase(name: &str, failure: Option<&str>) -> String {
    let inner = failure.map_or(String::new(), |reason| {
        format!("<failure type=\"{reason}\">boom</failure>")
    });
    format!("<testcase name=\"{name}\" classname=\"pkg::suite\" time=\"0.005\">{inner}</testcase>")
}

fn junit(cases: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites name=\"nextest-run\"><testsuite name=\"pkg::suite\">{cases}</testsuite></testsuites>\n"
    )
}

fn failed(report: &str) -> bool {
    failed_as_a_test(report, "pkg::suite", "case").is_ok()
}

#[test]
fn report_with_exit_code_101_is_a_failed_test() {
    for reason in [
        "test failure with exit code 101",
        "test failure with exit code 101 (leaked handles)",
    ] {
        assert!(failed(&junit(&testcase("case", Some(reason)))), "{reason}");
    }
}

#[test]
fn report_with_another_ending_is_not_a_failed_test() {
    for reason in [
        "test failure with exit code 3",
        "test failure with exit code 70",
        "test failure with exit code 1010",
        "test abort with signal 6",
        "test timeout",
        "",
    ] {
        assert!(!failed(&junit(&testcase("case", Some(reason)))), "{reason}");
    }
    assert!(!failed(&junit(&testcase("case", None))));
}

#[test]
fn report_without_exactly_one_selected_testcase_is_not_a_failed_test() {
    let good = testcase("case", Some("test failure with exit code 101"));
    let other = testcase("other", Some("test failure with exit code 101"));
    assert!(!failed(""));
    assert!(!failed(&junit("")));
    assert!(!failed(&junit(&other)));
    assert!(!failed(&junit(&format!("{good}{good}"))));
    assert!(failed(&junit(&format!("{other}{good}"))));
}

#[test]
fn junit_tags_inside_the_assertion_text_change_nothing() {
    let text = "&lt;testcase name=&quot;case&quot; classname=&quot;pkg::suite&quot;&gt;&lt;failure type=&quot;test failure with exit code 101&quot;/&gt;&lt;/testcase&gt;";
    let with = |code: u8| {
        junit(&format!(
            "<testcase name=\"case\" classname=\"pkg::suite\"><failure type=\"test failure with exit code {code}\">{text}</failure><system-out>{text}</system-out></testcase>"
        ))
    };
    assert!(failed(&with(101)));
    assert!(!failed(&with(3)));
}

#[test]
fn control_run_with_an_ok_event_exit_0_and_a_pass_line_is_accepted() {
    assert_eq!(control_with(&["PASS"]), Ok(()));
}

#[test]
fn control_run_accepts_leak() {
    assert_eq!(control_with(&["LEAK"]), Ok(()));
}

#[test]
fn control_run_accepts_slow_beside_pass() {
    assert_eq!(control_with(&["SLOW", "PASS"]), Ok(()));
}

#[test]
fn status_line_may_start_with_no_spaces_or_many() {
    for lead in ["", "  ", "                    "] {
        let stderr = format!("{lead}FAIL [   0.005s] (1/1) pkg::suite case\n");
        let got = judge(
            Some(100),
            &bytes(&events(true, "x")),
            stderr.as_bytes(),
            true,
        );
        assert_eq!(got, Ok(()), "{lead:?}");
    }
}

#[test]
fn red_run_rejects_every_status_but_fail_and_fail_and_leak() {
    for status in OTHER_STATUSES.into_iter().chain(["PASS", "LEAK"]) {
        assert!(red_with(&[status]).is_err(), "{status}");
    }
}

#[test]
fn control_run_rejects_every_status_but_pass_and_leak() {
    for status in OTHER_STATUSES.into_iter().chain(["FAIL", "FAIL + LEAK"]) {
        assert!(control_with(&[status]).is_err(), "{status}");
    }
}

#[test]
fn another_status_beside_the_accepted_one_rejects_the_run() {
    for status in OTHER_STATUSES {
        assert!(red_with(&["FAIL", status]).is_err(), "{status}");
        assert!(red_with(&[status, "FAIL"]).is_err(), "{status}");
        assert!(control_with(&["PASS", status]).is_err(), "{status}");
    }
}

#[test]
fn run_with_only_slow_lines_is_rejected() {
    for lines in [&["SLOW"][..], &["SLOW", "SLOW"][..]] {
        assert!(red_with(lines).is_err(), "{lines:?}");
        assert!(control_with(lines).is_err(), "{lines:?}");
    }
}

#[test]
fn terminating_alone_or_beside_an_accepted_status_is_rejected() {
    assert!(red_with(&["TERMINATING"]).is_err());
    assert!(red_with(&["FAIL", "TERMINATING"]).is_err());
    assert!(red_with(&["TERMINATING", "FAIL"]).is_err());
    assert!(control_with(&["TERMINATING"]).is_err());
    assert!(control_with(&["PASS", "TERMINATING"]).is_err());
}

#[test]
fn red_failed_event_with_a_reason_is_rejected() {
    let mut stream = events(true, "x");
    stream[2]["reason"] = json!("time limit exceeded");
    assert!(red_stream(&stream).is_err());
}

#[test]
fn control_ok_event_with_a_reason_is_rejected() {
    let mut stream = events(false, "");
    stream[2]["reason"] = json!("time limit exceeded");
    assert!(control_stream(&stream).is_err());
}

#[test]
fn run_without_any_status_line_is_rejected() {
    assert!(red_with(&[]).is_err());
    assert!(control_with(&[]).is_err());
    assert!(judge(Some(100), &bytes(&events(true, "x")), b"", true).is_err());
    assert!(judge(Some(0), &bytes(&events(false, "")), b"", false).is_err());
}

#[test]
fn lowercase_or_unbracketed_words_are_not_status_lines() {
    let stderr = b"fail [   0.005s] (1/1) pkg::suite case\nFAIL\nFAIL: [x]\n";
    assert!(judge(Some(100), &bytes(&events(true, "x")), stderr, true).is_err());
}

#[test]
fn status_word_inside_the_failure_text_is_not_a_status_line() {
    let text = "\n        FAIL [   0.005s] (1/1) pkg::suite case\n";
    let stderr = stderr_of(&[]);
    assert!(judge(Some(100), &bytes(&events(true, text)), &stderr, true).is_err());
}

#[test]
fn status_line_on_stdout_does_not_count() {
    let mut stdout = bytes(&events(true, "x"));
    stdout.extend_from_slice(status_line("FAIL").as_bytes());
    assert!(judge(Some(100), &stdout, &stderr_of(&[]), true).is_err());
}

#[test]
fn assertion_text_that_names_statuses_does_not_change_the_verdict() {
    let texts = [
        "timeout: waited too long",
        "abort requested",
        "cancel the job",
        "TIMEOUT [  60.003s] (1/1) pkg::suite case",
        "\n     SIGABRT [   0.003s] (1/1) pkg::suite case\n",
        "XFAIL ABORT SIG 35",
    ];
    for text in texts {
        let got = judge(
            Some(100),
            &bytes(&events(true, text)),
            &stderr_of(&["FAIL"]),
            true,
        );
        assert_eq!(got, Ok(()), "{text:?}");
    }
}

#[test]
fn run_words_that_are_not_status_lines_are_ignored() {
    let noise = [
        "error: test run failed",
        "note: ABORT [x]",
        "x TIMEOUT [  1.0s]",
        "TIMEOUT",
        "TIMEOUT[  1.0s]",
        "timeout [  1.0s]",
        "thread 'case' panicked at: SIGSEGV [ y",
        "abort",
    ];
    for line in noise {
        let mut stderr = stderr_of(&["FAIL"]);
        stderr.extend_from_slice(format!("{line}\n").as_bytes());
        assert_eq!(
            judge(Some(100), &bytes(&events(true, "x")), &stderr, true),
            Ok(()),
            "{line}"
        );
    }
}

#[test]
fn red_run_needs_exit_100() {
    for code in [
        Some(0),
        Some(1),
        Some(2),
        Some(4),
        Some(101),
        Some(102),
        None,
    ] {
        let got = judge(
            code,
            &bytes(&events(true, "x")),
            &stderr_of(&["FAIL"]),
            true,
        );
        assert!(got.is_err(), "{code:?}");
    }
}

#[test]
fn control_run_needs_exit_0() {
    for code in [Some(1), Some(4), Some(100), Some(101), None] {
        let got = judge(
            code,
            &bytes(&events(false, "")),
            &stderr_of(&["PASS"]),
            false,
        );
        assert!(got.is_err(), "{code:?}");
    }
}

#[test]
fn red_run_needs_its_own_failed_event() {
    let mut stream = events(true, "x");
    stream[2] =
        json!({"type": "test", "event": "ok", "name": "pkg::suite$case", "exec_time": 0.001});
    assert!(red_stream(&stream).is_err());
}

#[test]
fn control_run_needs_its_own_ok_event() {
    let mut stream = events(false, "");
    stream[2] =
        json!({"type": "test", "event": "failed", "name": "pkg::suite$case", "exec_time": 0.001});
    assert!(control_stream(&stream).is_err());
}

#[test]
fn skipped_test_event_is_not_a_result() {
    let mut stream = events(true, "x");
    stream[2] = json!({"type": "test", "event": "ignored", "name": "pkg::suite$case"});
    assert!(red_stream(&stream).is_err());
    let mut stream = events(false, "");
    stream[2] = json!({"type": "test", "event": "ignored", "name": "pkg::suite$case"});
    assert!(control_stream(&stream).is_err());
}

#[test]
fn result_for_another_test_name_is_rejected() {
    let names = [
        "pkg::suite$other",
        "pkg::suite$cas",
        "pkg::suite$case2",
        "pkg::other$case",
        "other::suite$case",
        "pkg::suite case",
        "pkg::suite$",
        "case",
    ];
    for name in names {
        let mut stream = events(true, "x");
        stream[2]["name"] = json!(name);
        assert!(red_stream(&stream).is_err(), "{name}");
    }
}

#[test]
fn result_for_the_right_test_with_a_wrong_started_name_is_rejected() {
    let mut stream = events(true, "x");
    stream[1]["name"] = json!("pkg::suite$other");
    assert!(red_stream(&stream).is_err());
}

#[test]
fn wrong_suite_identity_is_rejected_on_start_and_finish() {
    for index in [0, 3] {
        for (key, value) in [
            ("crate", "other"),
            ("test_binary", "other"),
            ("kind", "lib"),
            ("kind", "bin"),
        ] {
            let mut stream = events(true, "x");
            stream[index]["nextest"][key] = json!(value);
            assert!(red_stream(&stream).is_err(), "{index} {key} {value}");
        }
    }
}

#[test]
fn missing_suite_identity_is_rejected_on_start_and_finish() {
    for index in [0, 3] {
        for key in ["crate", "test_binary", "kind"] {
            let mut stream = events(true, "x");
            if let Some(object) = stream[index]["nextest"].as_object_mut() {
                object.remove(key);
            }
            assert!(red_stream(&stream).is_err(), "{index} {key}");
        }
        let mut stream = events(true, "x");
        if let Some(object) = stream[index].as_object_mut() {
            object.remove("nextest");
        }
        assert!(red_stream(&stream).is_err(), "{index} nextest");
    }
}

#[test]
fn missing_event_fields_are_rejected() {
    let fields = [
        (0, "type"),
        (0, "event"),
        (1, "type"),
        (1, "event"),
        (2, "type"),
        (2, "event"),
        (2, "name"),
        (3, "type"),
        (3, "event"),
        (3, "passed"),
        (3, "failed"),
    ];
    for (index, key) in fields {
        let mut stream = events(true, "x");
        if let Some(object) = stream[index].as_object_mut() {
            object.remove(key);
        }
        assert!(red_stream(&stream).is_err(), "{index} {key}");
    }
}

#[test]
fn wrong_event_types_are_rejected() {
    for index in [0, 2, 3] {
        let mut stream = events(true, "x");
        stream[index]["type"] = json!("bench");
        assert!(red_stream(&stream).is_err(), "{index}");
    }
}

#[test]
fn red_run_needs_suite_totals_of_one_failure() {
    for (passed, failed) in [(1, 0), (0, 0), (0, 2), (1, 1)] {
        let mut stream = events(true, "x");
        stream[3]["passed"] = json!(passed);
        stream[3]["failed"] = json!(failed);
        assert!(red_stream(&stream).is_err(), "{passed} {failed}");
    }
}

#[test]
fn control_run_needs_suite_totals_of_one_pass() {
    for (passed, failed) in [(0, 1), (0, 0), (2, 0), (1, 1)] {
        let mut stream = events(false, "");
        stream[3]["passed"] = json!(passed);
        stream[3]["failed"] = json!(failed);
        assert!(control_stream(&stream).is_err(), "{passed} {failed}");
    }
}

#[test]
fn missing_suite_start_is_rejected() {
    let mut stream = events(true, "x");
    stream.remove(0);
    assert!(red_stream(&stream).is_err());
}

#[test]
fn missing_suite_finish_is_rejected() {
    let mut stream = events(true, "x");
    stream.pop();
    assert!(red_stream(&stream).is_err());
}

#[test]
fn missing_terminal_result_is_rejected() {
    let mut stream = events(true, "x");
    stream.remove(2);
    assert!(red_stream(&stream).is_err());
}

#[test]
fn empty_output_is_rejected() {
    assert!(judge(Some(100), b"", &stderr_of(&["FAIL"]), true).is_err());
    assert!(judge(Some(0), b"", &stderr_of(&["PASS"]), false).is_err());
}

#[test]
fn duplicate_terminal_result_is_rejected() {
    let mut stream = events(true, "x");
    let again = stream[2].clone();
    stream.insert(3, again);
    assert!(red_stream(&stream).is_err());
}

#[test]
fn failed_and_ok_results_for_one_test_are_rejected() {
    let mut stream = events(true, "x");
    stream.insert(
        3,
        json!({"type": "test", "event": "ok", "name": "pkg::suite$case", "exec_time": 0.001}),
    );
    assert!(red_stream(&stream).is_err());
}

#[test]
fn extra_result_for_another_test_is_rejected() {
    let mut stream = events(true, "x");
    stream.insert(
        3,
        json!({"type": "test", "event": "started", "name": "pkg::suite$other"}),
    );
    stream.insert(
        4,
        json!({"type": "test", "event": "failed", "name": "pkg::suite$other", "exec_time": 0.001}),
    );
    assert!(red_stream(&stream).is_err());
}

#[test]
fn second_suite_finish_is_rejected() {
    let mut stream = events(false, "");
    let again = stream[3].clone();
    stream.push(again);
    assert!(control_stream(&stream).is_err());
}

#[test]
fn second_suite_start_is_rejected() {
    let mut stream = events(false, "");
    let again = stream[0].clone();
    stream.insert(1, again);
    assert!(control_stream(&stream).is_err());
}

#[test]
fn duplicate_json_keys_are_rejected() {
    let name = "pkg::suite$case";
    let lines = [
        format!(
            r#"{{"type":"test","event":"ok","event":"failed","name":"{name}","exec_time":0.001}}"#
        ),
        format!(
            r#"{{"type":"test","event":"failed","event":"ok","name":"{name}","exec_time":0.001}}"#
        ),
    ];
    for line in lines {
        let mut stream = events(true, "x");
        stream.remove(2);
        let mut stdout = Vec::new();
        for (index, event) in stream.iter().enumerate() {
            if index == 2 {
                stdout.extend_from_slice(format!("{line}\n").as_bytes());
            }
            stdout.extend(bytes(std::slice::from_ref(event)));
        }
        assert!(judge(Some(100), &stdout, &stderr_of(&["FAIL"]), true).is_err());
    }
}

#[test]
fn real_failing_test_is_red_evidence() {
    let run = Run {
        code: Some(100),
        stdout: REAL_FAILING_OUT.as_bytes(),
        stderr: REAL_FAILING_ERR.as_bytes(),
    };
    assert!(validate(&run, &suite_object(), "failing", true).is_ok());
    assert!(validate(&run, &suite_object(), "failing", false).is_err());
}

#[test]
fn real_passing_test_is_control_evidence() {
    let run = Run {
        code: Some(0),
        stdout: REAL_PASSING_OUT.as_bytes(),
        stderr: REAL_PASSING_ERR.as_bytes(),
    };
    assert!(validate(&run, &suite_object(), "passing", false).is_ok());
    assert!(validate(&run, &suite_object(), "passing", true).is_err());
}

#[test]
fn real_failing_test_with_status_words_in_its_assertion_is_still_red() {
    assert!(REAL_FAILING_OUT.contains("timeout: abort cancel"));
    let run = Run {
        code: Some(100),
        stdout: REAL_FAILING_OUT.as_bytes(),
        stderr: REAL_FAILING_ERR.as_bytes(),
    };
    assert!(validate(&run, &suite_object(), "failing", true).is_ok());
}

#[test]
fn real_aborted_test_is_not_red_evidence() {
    let run = Run {
        code: Some(100),
        stdout: REAL_ABORTING_OUT.as_bytes(),
        stderr: REAL_ABORTING_ERR.as_bytes(),
    };
    assert!(REAL_ABORTING_ERR.contains("SIGABRT ["));
    assert!(validate(&run, &suite_object(), "aborting", true).is_err());
}

#[test]
fn real_timed_out_test_is_not_red_evidence() {
    let run = Run {
        code: Some(100),
        stdout: REAL_SLEEPING_OUT.as_bytes(),
        stderr: REAL_SLEEPING_ERR.as_bytes(),
    };
    assert!(REAL_SLEEPING_ERR.contains("TIMEOUT ["));
    assert!(validate(&run, &suite_object(), "sleeping", true).is_err());
}

fn text_piece() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => prop::sample::select(vec![
            "timeout", "abort", "cancel", "TIMEOUT [  1s]", "SIGABRT [ x", "FAIL [", "ABORT SIG 35",
            "XFAIL", "\n", "\n   TIMEOUT [  60.0s] (1/1) pkg::suite case\n", "\"", "\\", "  ", "$", "—",
        ]).prop_map(str::to_string),
        2 => "[ -~]{0,6}",
        1 => "\\PC{0,4}",
    ]
}

fn assertion_text() -> impl Strategy<Value = String> {
    prop::collection::vec(text_piece(), 0..8).prop_map(|pieces| pieces.concat())
}

proptest! {
    #![proptest_config(config(201, 200))]
    #[test]
    fn random_assertion_text_never_changes_a_red_verdict(text in assertion_text()) {
        let stdout = bytes(&events(true, &text));
        let got = judge(Some(100), &stdout, &stderr_of(&["FAIL"]), true);
        prop_assert_eq!(got, Ok(()));
        let silent = judge(Some(100), &stdout, &stderr_of(&[]), true);
        prop_assert!(silent.is_err());
    }
}

fn noise_line() -> impl Strategy<Value = String> {
    let prefix = prop::sample::select(vec![
        "x ",
        "note: ",
        "error: ",
        "thread 'a' panicked: ",
        "timeout ",
        "Abort ",
        "(1/1) ",
    ]);
    let word = prop::sample::select(vec![
        "TIMEOUT",
        "ABORT",
        "SIGABRT",
        "SIGSEGV",
        "XFAIL",
        "FAIL",
        "PASS",
        "ABORT SIG 35",
    ]);
    let tail = prop::sample::select(vec![" [  1s] extra", " [", "", ": text", " ["]);
    (prefix, word, tail).prop_map(|(prefix, word, tail)| format!("{prefix}{word}{tail}"))
}

proptest! {
    #![proptest_config(config(202, 200))]
    #[test]
    fn random_run_words_that_are_not_status_lines_never_change_a_verdict(
        lines in prop::collection::vec(noise_line(), 0..6),
        red in any::<bool>(),
    ) {
        let word = if red { "FAIL" } else { "PASS" };
        let mut stderr = stderr_of(&[word]);
        for line in &lines {
            stderr.extend_from_slice(format!("{line}\n").as_bytes());
        }
        let (code, stream) = if red { (100, events(true, "x")) } else { (0, events(false, "")) };
        let got = judge(Some(code), &bytes(&stream), &stderr, red);
        prop_assert_eq!(got, Ok(()));
    }
}

const POOL: [&str; 13] = [
    "FAIL",
    "FAIL + LEAK",
    "PASS",
    "LEAK",
    "SLOW",
    "TIMEOUT",
    "XFAIL",
    "ABORT",
    "ABORT SIG 35",
    "SIGABRT",
    "SIGSEGV",
    "SIGKILL",
    "TERMINATING",
];

fn statuses(red: bool) -> impl Strategy<Value = Vec<&'static str>> {
    let accepted: Vec<&'static str> = if red {
        vec!["FAIL", "FAIL + LEAK", "SLOW"]
    } else {
        vec!["PASS", "LEAK", "SLOW"]
    };
    let one =
        prop_oneof![3 => prop::sample::select(accepted), 1 => prop::sample::select(POOL.to_vec())];
    prop::collection::vec(one, 1..5)
}

fn reference_accepts(red: bool, found: &[&str]) -> Option<bool> {
    let good: &[&str] = if red {
        &["FAIL", "FAIL + LEAK"]
    } else {
        &["PASS", "LEAK"]
    };
    if found.iter().all(|status| *status == "SLOW") {
        return None;
    }
    Some(
        found
            .iter()
            .all(|status| *status == "SLOW" || good.contains(status)),
    )
}

proptest! {
    #![proptest_config(config(203, 300))]
    #[test]
    fn random_status_words_are_judged_by_the_accepted_sets(
        pick in any::<bool>().prop_flat_map(|red| (Just(red), statuses(red))),
    ) {
        let (red, found) = pick;
        let verdict = if red { red_with(&found) } else { control_with(&found) };
        match reference_accepts(red, &found) {
            Some(true) => prop_assert_eq!(verdict, Ok(())),
            Some(false) => prop_assert!(verdict.is_err()),
            None => {}
        }
    }
}
