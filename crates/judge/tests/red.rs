use judge::red::combine;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

const HEAD: &str = "1111111111111111111111111111111111111111";
const INTRO: &str = "2222222222222222222222222222222222222222";
const OSES: [&str; 3] = ["Linux", "Windows", "macOS"];

fn config(seed: u64, cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        ..Config::default()
    }
}

fn key(test: &str) -> String {
    format!("{INTRO} pkg::suite {test}")
}

fn wanted(tests: &[&str]) -> BTreeSet<String> {
    tests.iter().map(|test| key(test)).collect()
}

fn report_with(os: &str, head: &str, entries: &[(&str, &str)]) -> String {
    let results: Map<String, Value> = entries
        .iter()
        .map(|(test, outcome)| (key(test), json!(outcome)))
        .collect();
    json!({"head": head, "os": os, "results": results}).to_string()
}

fn report(os: &str, entries: &[(&str, &str)]) -> String {
    report_with(os, HEAD, entries)
}

fn run(expected: &BTreeSet<String>, reports: [&str; 3]) -> Vec<String> {
    combine(
        expected,
        HEAD,
        [
            (OSES[0], reports[0]),
            (OSES[1], reports[1]),
            (OSES[2], reports[2]),
        ],
    )
}

fn flagged(got: &[String]) -> bool {
    got.iter().next().is_some()
}

fn names(got: &[String], text: &str) -> bool {
    got.iter().any(|message| message.contains(text))
}

fn outcomes(tests: &[&str], linux: &str, windows: &str, macos: &str) -> Vec<String> {
    let entry = |outcome| {
        tests
            .iter()
            .map(|test| (*test, outcome))
            .collect::<Vec<_>>()
    };
    let reports = [
        report("Linux", &entry(linux)),
        report("Windows", &entry(windows)),
        report("macOS", &entry(macos)),
    ];
    run(&wanted(tests), [&reports[0], &reports[1], &reports[2]])
}

#[test]
fn three_passes_give_no_message() {
    assert_eq!(
        outcomes(&["a"], "pass", "pass", "pass"),
        Vec::<String>::new()
    );
}

#[test]
fn one_pass_and_two_skips_give_no_message_wherever_the_pass_is() {
    for (linux, windows, macos) in [
        ("pass", "not compiled", "not compiled"),
        ("not compiled", "pass", "not compiled"),
        ("not compiled", "not compiled", "pass"),
    ] {
        assert_eq!(
            outcomes(&["a"], linux, windows, macos),
            Vec::<String>::new()
        );
    }
}

#[test]
fn two_passes_and_one_skip_give_no_message() {
    assert_eq!(
        outcomes(&["a"], "pass", "pass", "not compiled"),
        Vec::<String>::new()
    );
}

#[test]
fn no_expected_selection_and_empty_results_give_no_message() {
    assert_eq!(outcomes(&[], "pass", "pass", "pass"), Vec::<String>::new());
}

#[test]
fn three_skips_name_the_selection() {
    let got = outcomes(&["a"], "not compiled", "not compiled", "not compiled");
    assert!(names(&got, &key("a")));
}

#[test]
fn three_skips_for_one_selection_do_not_name_another() {
    let linux = report("Linux", &[("a", "not compiled"), ("b", "pass")]);
    let windows = report("Windows", &[("a", "not compiled"), ("b", "not compiled")]);
    let macos = report("macOS", &[("a", "not compiled"), ("b", "not compiled")]);
    let got = run(&wanted(&["a", "b"]), [&linux, &windows, &macos]);
    assert!(names(&got, &key("a")));
    assert!(!names(&got, &key("b")));
}

#[test]
fn one_pass_beside_existing_controls_gives_no_message_wherever_the_pass_is() {
    for (linux, windows, macos) in [
        ("pass", "existing", "existing"),
        ("existing", "pass", "existing"),
        ("existing", "existing", "pass"),
        ("pass", "existing", "not compiled"),
        ("not compiled", "pass", "existing"),
        ("existing", "not compiled", "pass"),
    ] {
        assert_eq!(
            outcomes(&["a"], linux, windows, macos),
            Vec::<String>::new(),
            "{linux}, {windows}, {macos}"
        );
    }
}

#[test]
fn existing_controls_without_a_pass_name_the_selection() {
    for (linux, windows, macos) in [
        ("existing", "existing", "existing"),
        ("not compiled", "existing", "existing"),
        ("existing", "not compiled", "not compiled"),
        ("not compiled", "existing", "not compiled"),
        ("not compiled", "not compiled", "existing"),
    ] {
        let got = outcomes(&["a"], linux, windows, macos);
        assert!(names(&got, &key("a")), "{linux}, {windows}, {macos}");
    }
}

#[test]
fn existing_control_without_a_pass_does_not_name_another_that_has_one() {
    let linux = report("Linux", &[("a", "existing"), ("b", "existing")]);
    let windows = report("Windows", &[("a", "existing"), ("b", "existing")]);
    let macos = report("macOS", &[("a", "existing"), ("b", "pass")]);
    let got = run(&wanted(&["a", "b"]), [&linux, &windows, &macos]);
    assert!(names(&got, &key("a")), "{got:?}");
    assert!(!names(&got, &key("b")), "{got:?}");
}

#[test]
fn any_other_outcome_names_the_selection_and_not_another() {
    for outcome in [
        "fail",
        "skipped",
        "Pass",
        "PASS",
        "",
        "pass ",
        "not-compiled",
        "ok",
    ] {
        let linux = report("Linux", &[("a", "pass"), ("b", "pass")]);
        let windows = report("Windows", &[("a", outcome), ("b", "pass")]);
        let macos = report("macOS", &[("a", "pass"), ("b", "pass")]);
        let got = run(&wanted(&["a", "b"]), [&linux, &windows, &macos]);
        assert!(names(&got, &key("a")), "{outcome:?}");
        assert!(!names(&got, &key("b")), "{outcome:?}");
    }
}

#[test]
fn non_string_outcome_names_the_selection() {
    let windows = json!({"head": HEAD, "os": "Windows", "results": {key("a"): 1}}).to_string();
    let linux = report("Linux", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "pass")]);
    assert!(names(
        &run(&wanted(&["a"]), [&linux, &windows, &macos]),
        &key("a")
    ));
}

#[test]
fn missing_entry_names_the_selection_and_not_another() {
    let linux = report("Linux", &[("a", "pass"), ("b", "pass")]);
    let windows = report("Windows", &[("b", "pass")]);
    let macos = report("macOS", &[("a", "pass"), ("b", "pass")]);
    let got = run(&wanted(&["a", "b"]), [&linux, &windows, &macos]);
    assert!(names(&got, &key("a")));
    assert!(!names(&got, &key("b")));
}

#[test]
fn extra_entry_names_the_os_of_its_report_and_not_the_others() {
    let linux = report("Linux", &[("a", "pass"), ("extra", "pass")]);
    let windows = report("Windows", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "pass")]);
    let got = run(&wanted(&["a"]), [&linux, &windows, &macos]);
    assert!(names(&got, "Linux"));
    assert!(!names(&got, "Windows"));
    assert!(!names(&got, "macOS"));
}

#[test]
fn entry_under_another_intro_sha_names_the_missing_selection() {
    let other =
        json!({"head": HEAD, "os": "Linux", "results": {"3333 pkg::suite a": "pass"}}).to_string();
    let windows = report("Windows", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "pass")]);
    let got = run(&wanted(&["a"]), [&other, &windows, &macos]);
    assert!(names(&got, &key("a")));
}

#[test]
fn report_for_another_head_names_its_os_and_not_the_others() {
    let linux = report_with(
        "Linux",
        "9999999999999999999999999999999999999999",
        &[("a", "pass")],
    );
    let windows = report("Windows", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "pass")]);
    let got = run(&wanted(&["a"]), [&linux, &windows, &macos]);
    assert!(names(&got, "Linux"));
    assert!(!names(&got, "Windows"));
    assert!(!names(&got, "macOS"));
}

#[test]
fn report_for_another_os_names_the_os_of_its_slot() {
    let linux = report("Windows", &[("a", "pass")]);
    let windows = report("Windows", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "pass")]);
    assert!(names(
        &run(&wanted(&["a"]), [&linux, &windows, &macos]),
        "Linux"
    ));
}

#[test]
fn reports_in_the_wrong_slots_are_flagged() {
    let linux = report("Linux", &[("a", "pass")]);
    let windows = report("Windows", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "pass")]);
    assert!(flagged(&run(&wanted(&["a"]), [&macos, &windows, &linux])));
}

#[test]
fn missing_report_names_its_os_and_is_not_a_skip() {
    let windows = report("Windows", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "not compiled")]);
    assert!(names(
        &run(&wanted(&["a"]), ["", &windows, &macos]),
        "Linux"
    ));
}

#[test]
fn report_that_is_not_json_names_its_os() {
    let linux = report("Linux", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "pass")]);
    assert!(names(
        &run(&wanted(&["a"]), [&linux, "not json", &macos]),
        "Windows"
    ));
}

#[test]
fn report_with_an_extra_or_missing_field_names_its_os() {
    let linux = report("Linux", &[("a", "pass")]);
    let macos = report("macOS", &[("a", "pass")]);
    let extra = json!({"head": HEAD, "os": "Windows", "results": {key("a"): "pass"}, "more": 1})
        .to_string();
    assert!(names(
        &run(&wanted(&["a"]), [&linux, &extra, &macos]),
        "Windows"
    ));
    let headless = json!({"os": "Windows", "results": {key("a"): "pass"}}).to_string();
    assert!(names(
        &run(&wanted(&["a"]), [&linux, &headless, &macos]),
        "Windows"
    ));
    let resultless = json!({"head": HEAD, "os": "Windows"}).to_string();
    assert!(names(
        &run(&wanted(&["a"]), [&linux, &resultless, &macos]),
        "Windows"
    ));
}

#[derive(Clone, Copy, Debug)]
enum Cell {
    Pass,
    Skip,
    Bad,
    Missing,
}

#[derive(Clone, Copy, Debug)]
enum Alter {
    Keep,
    Head,
    Os,
    Field,
    Count,
}

fn cell() -> impl Strategy<Value = Cell> {
    prop_oneof![10 => Just(Cell::Pass), 5 => Just(Cell::Skip), 1 => Just(Cell::Bad), 1 => Just(Cell::Missing)]
}

fn alter() -> impl Strategy<Value = Alter> {
    prop_oneof![12 => Just(Alter::Keep), 1 => Just(Alter::Head), 1 => Just(Alter::Os), 1 => Just(Alter::Field), 1 => Just(Alter::Count)]
}

fn render(os: &str, tests: &[&str], cells: &[Cell], alter: Alter) -> String {
    let mut results: Map<String, Value> = tests
        .iter()
        .zip(cells)
        .filter_map(|(test, cell)| match cell {
            Cell::Pass => Some((key(test), json!("pass"))),
            Cell::Skip => Some((key(test), json!("not compiled"))),
            Cell::Bad => Some((key(test), json!("failed"))),
            Cell::Missing => None,
        })
        .collect();
    if matches!(alter, Alter::Count) {
        results.insert(key("extra"), json!("pass"));
    }
    let head = if matches!(alter, Alter::Head) {
        "9999"
    } else {
        HEAD
    };
    let named = if matches!(alter, Alter::Os) {
        "Elsewhere"
    } else {
        os
    };
    let more = if matches!(alter, Alter::Field) {
        Some(1)
    } else {
        None
    };
    let mut fields = Map::new();
    fields.insert("head".to_string(), json!(head));
    fields.insert("os".to_string(), json!(named));
    fields.insert("results".to_string(), Value::Object(results));
    if let Some(extra) = more {
        fields.insert("more".to_string(), json!(extra));
    }
    Value::Object(fields).to_string()
}

fn has_problem(cells: &[Cell]) -> bool {
    cells
        .iter()
        .any(|cell| matches!(cell, Cell::Bad | Cell::Missing))
        || cells.iter().all(|cell| matches!(cell, Cell::Skip))
}

fn selection_cells(columns: &[Vec<Cell>], index: usize) -> Vec<Cell> {
    columns
        .iter()
        .filter_map(|column| column.get(index).copied())
        .collect()
}

fn check_selections(
    got: &[String],
    tests: &[&str],
    columns: &[Vec<Cell>],
    clean: bool,
) -> Result<(), TestCaseError> {
    for (index, test) in tests.iter().enumerate() {
        let cells = selection_cells(columns, index);
        if has_problem(&cells) && clean {
            prop_assert!(names(got, &key(test)), "{test} should be named");
        }
        if !has_problem(&cells) && clean {
            prop_assert!(!names(got, &key(test)), "{test} should not be named");
        }
    }
    Ok(())
}

fn check_matrix(columns: &[Vec<Cell>], alters: &[Alter]) -> Result<(), TestCaseError> {
    let tests = ["a", "b", "c"];
    let reports: Vec<String> = OSES
        .iter()
        .zip(columns.iter().zip(alters))
        .map(|(os, (cells, alter))| render(os, &tests, cells, *alter))
        .collect();
    let [linux, windows, macos] = reports.as_slice() else {
        return Err(TestCaseError::fail("three reports"));
    };
    let got = run(&wanted(&tests), [linux, windows, macos]);
    let altered = alters.iter().any(|alter| !matches!(alter, Alter::Keep));
    let broken = (0..tests.len()).any(|index| has_problem(&selection_cells(columns, index)));
    prop_assert_eq!(flagged(&got), altered || broken);
    for (os, alter) in OSES.iter().zip(alters) {
        if !matches!(alter, Alter::Keep) {
            prop_assert!(names(&got, os), "{os} should be named");
        }
    }
    check_selections(&got, &tests, columns, !altered)
}

proptest! {
    #![proptest_config(config(301, 300))]
    #[test]
    fn random_reports_are_flagged_exactly_when_they_break_the_matrix_and_name_the_culprits(
        columns in prop::collection::vec(prop::collection::vec(cell(), 3), 3),
        alters in prop::collection::vec(alter(), 3),
    ) {
        check_matrix(&columns, &alters)?;
    }
}
