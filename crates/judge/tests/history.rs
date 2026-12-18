use judge::history::{Listing, declarations, decode};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

type Triple<'a> = (&'a str, &'a str, &'a str);

fn parsed(message: &str) -> Vec<Triple<'_>> {
    declarations(message)
        .into_iter()
        .map(|d| (d.kind, d.path, d.reason))
        .collect()
}

fn message(lines: &[&str]) -> String {
    format!("Subject\n\nWhy: because\n{}\n", lines.join("\n"))
}

#[test]
fn declaration_line_gives_its_kind_path_and_reason() {
    let text = message(&[
        "Audit: allow crates/harness/tests/smoke.rs — test-only panic is the assertion",
        "Audit: protected-path scripts/gate.sh — ADR-0003",
    ]);
    let expected = vec![
        (
            "allow",
            "crates/harness/tests/smoke.rs",
            "test-only panic is the assertion",
        ),
        ("protected-path", "scripts/gate.sh", "ADR-0003"),
    ];
    assert_eq!(parsed(&text), expected);
}

#[test]
fn declarations_keep_message_order_and_repeats() {
    let text = message(&[
        "Audit: expect b.rs — one",
        "Audit: allow a.rs — two",
        "Audit: expect b.rs — one",
    ]);
    let expected = vec![
        ("expect", "b.rs", "one"),
        ("allow", "a.rs", "two"),
        ("expect", "b.rs", "one"),
    ];
    assert_eq!(parsed(&text), expected);
}

#[test]
fn declaration_as_the_last_line_without_a_final_newline_is_read() {
    let text = "Subject\n\nWhy: because\nAudit: allow a.rs — reason";
    assert_eq!(parsed(text), vec![("allow", "a.rs", "reason")]);
}

#[test]
fn message_without_declaration_lines_has_none() {
    assert_eq!(parsed(""), vec![]);
    assert_eq!(parsed("Subject\n\nWhy: because\n"), vec![]);
    assert_eq!(parsed("Subject\n\nWhy: Audit is a word\n"), vec![]);
}

#[test]
fn path_may_hold_spaces() {
    let text = message(&["Audit: allow dir/my file.rs — reason"]);
    assert_eq!(parsed(&text), vec![("allow", "dir/my file.rs", "reason")]);
}

#[test]
fn reason_keeps_every_later_delimiter() {
    let text = message(&[
        "Audit: test-removed crates/a/src/lib.rs — judge::audit tests::a — it moved — twice",
    ]);
    let expected = vec![(
        "test-removed",
        "crates/a/src/lib.rs",
        "judge::audit tests::a — it moved — twice",
    )];
    assert_eq!(parsed(&text), expected);
}

#[test]
fn reason_may_hold_colons_punctuation_and_non_ascii_text() {
    let text = message(&["Audit: allow a.rs — see: https://x.y/z, ok (really) é"]);
    let expected = vec![("allow", "a.rs", "see: https://x.y/z, ok (really) é")];
    assert_eq!(parsed(&text), expected);
}

#[test]
fn blank_reason_is_not_a_declaration() {
    let blanks = [
        "Audit: allow a.rs — ",
        "Audit: allow a.rs —  ",
        "Audit: allow a.rs — \t",
        "Audit: allow a.rs —",
    ];
    for line in blanks {
        assert_eq!(parsed(&message(&[line])), vec![], "{line:?}");
    }
}

#[test]
fn blank_reason_does_not_hide_its_neighbours() {
    let text = message(&[
        "Audit: allow a.rs — one",
        "Audit: allow b.rs — ",
        "Audit: allow c.rs — three",
    ]);
    let expected = vec![("allow", "a.rs", "one"), ("allow", "c.rs", "three")];
    assert_eq!(parsed(&text), expected);
}

#[test]
fn other_dashes_are_not_the_delimiter() {
    let lines = [
        "Audit: allow a.rs - reason",
        "Audit: allow a.rs – reason",
        "Audit: allow a.rs -- reason",
        "Audit: allow a.rs —— reason",
        "Audit: allow a.rs − reason",
        "Audit: allow a.rs ― reason",
        "Audit: allow a.rs : reason",
        "Audit: allow a.rs reason",
    ];
    for line in lines {
        assert_eq!(parsed(&message(&[line])), vec![], "{line:?}");
    }
}

#[test]
fn delimiter_without_its_surrounding_spaces_is_not_the_delimiter() {
    let lines = [
        "Audit: allow a.rs—reason",
        "Audit: allow a.rs —reason",
        "Audit: allow a.rs— reason",
        "Audit: allow a.rs\t—\treason",
    ];
    for line in lines {
        assert_eq!(parsed(&message(&[line])), vec![], "{line:?}");
    }
}

#[test]
fn prefix_that_is_not_exactly_audit_colon_space_is_not_a_declaration() {
    let lines = [
        "audit: allow a.rs — reason",
        "AUDIT: allow a.rs — reason",
        "Audit:allow a.rs — reason",
        "Audit allow a.rs — reason",
        "Audit : allow a.rs — reason",
        "Audits: allow a.rs — reason",
    ];
    for line in lines {
        assert_eq!(parsed(&message(&[line])), vec![], "{line:?}");
    }
}

#[test]
fn line_without_a_path_or_a_delimiter_is_not_a_declaration() {
    for line in ["Audit: allow", "Audit: allow a.rs", "Audit: ", "Audit:"] {
        assert_eq!(parsed(&message(&[line])), vec![], "{line:?}");
    }
}

fn header(id: &str, status: &str) -> Value {
    json!({
        "package-name": "judge",
        "binary-id": id,
        "binary-name": "suite",
        "kind": "test",
        "status": status,
    })
}

fn suite(id: &str, status: &str, cases: &Value) -> Value {
    let mut value = header(id, status);
    if let Some(object) = value.as_object_mut() {
        object.insert("testcases".to_string(), cases.clone());
    }
    value
}

fn case(ignored: bool, matches: bool) -> Value {
    let filter = if matches {
        json!({"status": "matches"})
    } else {
        json!({"status": "mismatch", "reason": "ignored"})
    };
    json!({"kind": "test", "ignored": ignored, "filter-match": filter})
}

fn listing(suites: &[Value]) -> Vec<u8> {
    let mut map = serde_json::Map::new();
    for s in suites {
        let id = s.get("binary-id").and_then(Value::as_str).unwrap_or("");
        map.insert(id.to_string(), s.clone());
    }
    json!({
        "rust-build-meta": {"target-directory": "/x"},
        "test-count": 0,
        "rust-suites": map,
    })
    .to_string()
    .into_bytes()
}

fn listed(json: &[u8], full: bool) -> judge::Result<Listing> {
    decode(json, full)
}

fn compiled_of(pairs: &[(&str, bool)]) -> BTreeMap<String, bool> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

fn runnable_of(pairs: &[&str]) -> BTreeSet<String> {
    pairs.iter().map(|k| (*k).to_string()).collect()
}

#[test]
fn empty_rust_suites_decode_to_an_empty_listing() {
    let bytes = br#"{"rust-suites":{}}"#;
    for full in [false, true] {
        let got = listed(bytes, full).unwrap();
        assert_eq!(got.suites, BTreeMap::new(), "{full}");
        assert_eq!(got.compiled, BTreeMap::new(), "{full}");
        assert_eq!(got.runnable, BTreeSet::new(), "{full}");
    }
}

#[test]
fn pairs_are_binary_id_space_test_name() {
    let cases = json!({
        "a::t1": case(false, true),
        "b::deep::t2": case(false, true),
    });
    let bytes = listing(&[suite("judge::audit", "listed", &cases)]);
    let got = listed(&bytes, false).unwrap();
    let expected = runnable_of(&["judge::audit a::t1", "judge::audit b::deep::t2"]);
    assert_eq!(got.runnable, expected);
}

#[test]
fn only_unignored_matching_tests_are_runnable() {
    let cases = json!({
        "runs": case(false, true),
        "filtered": case(false, false),
        "ignored": case(true, false),
        "ignored_but_selected": case(true, true),
    });
    let bytes = listing(&[suite("b", "listed", &cases)]);
    for full in [false, true] {
        assert_eq!(
            listed(&bytes, full).unwrap().runnable,
            runnable_of(&["b runs"]),
            "{full}"
        );
    }
}

#[test]
fn full_listing_keeps_every_pair_with_its_ignored_flag() {
    let cases = json!({
        "runs": case(false, true),
        "filtered": case(false, false),
        "ignored": case(true, false),
        "ignored_but_selected": case(true, true),
    });
    let bytes = listing(&[suite("b", "listed", &cases)]);
    let expected = compiled_of(&[
        ("b runs", false),
        ("b filtered", false),
        ("b ignored", true),
        ("b ignored_but_selected", true),
    ]);
    assert_eq!(listed(&bytes, true).unwrap().compiled, expected);
}

#[test]
fn pairs_of_two_suites_with_the_same_test_name_stay_apart() {
    let cases = json!({"same": case(false, true)});
    let bytes = listing(&[
        suite("one", "listed", &cases),
        suite("two", "listed", &cases),
    ]);
    let got = listed(&bytes, true).unwrap();
    assert_eq!(got.runnable, runnable_of(&["one same", "two same"]));
    assert_eq!(
        got.compiled,
        compiled_of(&[("one same", false), ("two same", false)])
    );
}

#[test]
fn suite_object_is_kept_under_its_binary_id_without_its_testcases() {
    let cases = json!({"t": case(false, true)});
    let bytes = listing(&[
        suite("judge::audit", "listed", &cases),
        suite("empty", "listed", &json!({})),
    ]);
    for full in [false, true] {
        let got = listed(&bytes, full).unwrap();
        let expected = BTreeMap::from([
            ("judge::audit".to_string(), header("judge::audit", "listed")),
            ("empty".to_string(), header("empty", "listed")),
        ]);
        assert_eq!(got.suites, expected, "{full}");
    }
}

#[test]
fn skipped_default_filter_suite_is_dropped_when_not_full() {
    let cases = json!({"t": case(false, true)});
    let bytes = listing(&[
        suite("kept", "listed", &cases),
        suite("hidden", "skipped-default-filter", &json!({})),
    ]);
    let got = listed(&bytes, false).unwrap();
    let expected = BTreeMap::from([("kept".to_string(), header("kept", "listed"))]);
    assert_eq!(got.suites, expected);
    assert_eq!(got.runnable, runnable_of(&["kept t"]));
}

#[test]
fn skipped_default_filter_suite_is_rejected_when_full() {
    let bytes = listing(&[suite("hidden", "skipped-default-filter", &json!({}))]);
    assert!(decode(&bytes, true).is_err());
}

#[test]
fn skipped_default_filter_suite_among_listed_ones_is_rejected_when_full() {
    let cases = json!({"t": case(false, true)});
    let bytes = listing(&[
        suite("kept", "listed", &cases),
        suite("hidden", "skipped-default-filter", &json!({})),
    ]);
    assert!(decode(&bytes, true).is_err());
}

#[test]
fn input_that_is_not_one_json_value_is_rejected() {
    let bad: [&[u8]; 7] = [
        b"",
        b"   ",
        b"not json",
        b"{",
        br#"{"rust-suites":"#,
        br#"{"rust-suites":{}} trailing"#,
        br#"{"rust-suites":{}}{"rust-suites":{}}"#,
    ];
    for bytes in bad {
        for full in [false, true] {
            assert!(
                decode(bytes, full).is_err(),
                "{:?} {full}",
                String::from_utf8_lossy(bytes)
            );
        }
    }
}

#[test]
fn json_that_is_not_an_object_with_rust_suites_is_rejected() {
    let bad: [&[u8]; 9] = [
        b"[]",
        b"null",
        b"1",
        b"\"x\"",
        b"{}",
        br#"{"test-count":0}"#,
        br#"{"rust-suites":null}"#,
        br#"{"rust-suites":[]}"#,
        br#"{"rust-suites":"x"}"#,
    ];
    for bytes in bad {
        for full in [false, true] {
            assert!(
                decode(bytes, full).is_err(),
                "{:?} {full}",
                String::from_utf8_lossy(bytes)
            );
        }
    }
}

fn without(mut value: Value, key: &str) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.remove(key);
    }
    value
}

fn rejected_both_ways(suites: &[Value]) -> bool {
    let bytes = listing(suites);
    decode(&bytes, false).is_err() && decode(&bytes, true).is_err()
}

#[test]
fn listed_suite_missing_a_required_key_is_rejected() {
    let cases = json!({"t": case(false, true)});
    for key in ["binary-id", "status", "testcases"] {
        let broken = without(suite("b", "listed", &cases), key);
        let bytes = json!({"rust-suites": {"b": broken}})
            .to_string()
            .into_bytes();
        assert!(decode(&bytes, false).is_err(), "{key}");
        assert!(decode(&bytes, true).is_err(), "{key}");
    }
}

#[test]
fn test_case_missing_a_required_key_is_rejected() {
    for key in ["ignored", "filter-match"] {
        let cases = json!({"t": without(case(false, true), key)});
        assert!(rejected_both_ways(&[suite("b", "listed", &cases)]), "{key}");
    }
    let no_status = json!({"t": {"ignored": false, "filter-match": {}}});
    assert!(rejected_both_ways(&[suite("b", "listed", &no_status)]));
}

#[test]
fn test_case_that_is_not_an_object_is_rejected() {
    for bad in [json!(null), json!("t"), json!(1), json!([])] {
        let cases = json!({"t": bad});
        assert!(rejected_both_ways(&[suite("b", "listed", &cases)]));
    }
}

#[test]
fn testcases_that_are_not_an_object_are_rejected() {
    for bad in [json!(null), json!([]), json!("x")] {
        assert!(rejected_both_ways(&[suite("b", "listed", &bad)]));
    }
}

#[test]
fn unknown_filter_match_status_is_rejected() {
    for status in ["unknown", "match", "Matches", ""] {
        let odd = json!({"kind": "test", "ignored": false, "filter-match": {"status": status}});
        let cases = json!({"t": odd});
        assert!(
            rejected_both_ways(&[suite("b", "listed", &cases)]),
            "{status:?}"
        );
    }
}

#[test]
fn unknown_suite_status_is_rejected() {
    let cases = json!({"t": case(false, true)});
    for status in ["bogus", "Listed", "", "skipped-by-default"] {
        assert!(
            rejected_both_ways(&[suite("b", status, &cases)]),
            "{status:?}"
        );
    }
}

#[test]
fn ignored_flag_that_is_not_a_boolean_is_rejected() {
    for bad in [json!("false"), json!(0), json!(null)] {
        let odd = json!({"kind": "test", "ignored": bad, "filter-match": {"status": "matches"}});
        let cases = json!({"t": odd});
        assert!(rejected_both_ways(&[suite("b", "listed", &cases)]));
    }
}

#[test]
fn two_suites_with_one_binary_id_and_one_test_name_are_rejected() {
    let cases = json!({"t": case(false, true)});
    let one = suite("b", "listed", &cases);
    let two = suite("b", "listed", &cases);
    let bytes = json!({"rust-suites": {"first": one, "second": two}})
        .to_string()
        .into_bytes();
    assert!(decode(&bytes, false).is_err());
    assert!(decode(&bytes, true).is_err());
}

#[test]
fn test_name_repeated_inside_one_suite_is_rejected() {
    let text = r#"{"rust-suites":{"b":{"binary-id":"b","status":"listed","testcases":{
        "t":{"ignored":false,"filter-match":{"status":"matches"}},
        "t":{"ignored":false,"filter-match":{"status":"matches"}}}}}}"#;
    assert!(decode(text.as_bytes(), false).is_err());
    assert!(decode(text.as_bytes(), true).is_err());
}

#[test]
fn empty_binary_id_is_rejected() {
    let cases = json!({"t": case(false, true)});
    assert!(rejected_both_ways(&[suite("", "listed", &cases)]));
    assert!(rejected_both_ways(&[suite("", "listed", &json!({}))]));
}

#[test]
fn two_suites_with_one_binary_id_and_different_test_names_are_rejected() {
    let one = suite("b", "listed", &json!({"t": case(false, true)}));
    let two = suite("b", "listed", &json!({"u": case(false, true)}));
    let bytes = json!({"rust-suites": {"first": one, "second": two}})
        .to_string()
        .into_bytes();
    assert!(decode(&bytes, false).is_err());
    assert!(decode(&bytes, true).is_err());
}
