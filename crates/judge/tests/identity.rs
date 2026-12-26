use judge::history::Listing;
use judge::identity::{Map, Mode, Selections, Transition, previous, renames, selections};
use judge::red::combine;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use serde_json::json;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

const SHA: &str = "abc1234";

fn config(seed: u64, cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        ..Config::default()
    }
}

fn pick(message: &str) -> (Selections, Vec<String>) {
    let mut errors = Vec::new();
    let chosen = selections(SHA, message, &mut errors);
    (chosen, errors)
}

fn chosen(entries: &[(&str, Mode)]) -> Selections {
    entries
        .iter()
        .map(|(pair, mode)| ((*pair).to_string(), *mode))
        .collect()
}

fn map(entries: &[(&str, &str)]) -> Map {
    entries
        .iter()
        .map(|(from, to)| ((*from).to_string(), (*to).to_string()))
        .collect()
}

#[derive(Clone, Copy)]
enum State {
    Run,
    Filtered,
    Ignored,
}

fn listing(entries: &[(&str, State)]) -> Listing {
    let mut found = Listing::default();
    for (pair, state) in entries {
        let ignored = matches!(state, State::Ignored);
        found.compiled.insert((*pair).to_string(), ignored);
        if matches!(state, State::Run) {
            found.runnable.insert((*pair).to_string());
        }
    }
    found
}

fn changed() -> BTreeMap<String, String> {
    map(&[("tests/s.rs", "M")])
}

fn rename_line(path: &str, old: &str, new: &str, reason: &str) -> String {
    format!("Audit: test-removed {path} — {old} — rename to {new} — {reason}")
}

fn rename_message(lines: &[String]) -> String {
    format!(
        "Rename tests\n\n{}\nWhy: clearer names.\n",
        lines.join("\n")
    )
}

fn one_rename(old: &str, new: &str) -> String {
    rename_message(&[rename_line("tests/s.rs", old, new, "clearer")])
}

fn rename_result(message: &str, before: &Listing, after: &Listing) -> Result<Map, String> {
    renames(message, &changed(), before, after).map_err(|error| error.to_string())
}

#[test]
fn red_marker_with_two_fields_selects_its_pair() {
    let (found, errors) = pick("Add a case\n\nRed: pkg::s case\nWhy: it fails.\n");
    assert_eq!(found, chosen(&[("pkg::s case", Mode::Red)]));
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn every_red_marker_selects_its_own_pair() {
    let (found, errors) = pick("Red: pkg::s one\nSubject\nRed: pkg::t two\nWhy: both fail.");
    let expected = chosen(&[("pkg::s one", Mode::Red), ("pkg::t two", Mode::Red)]);
    assert_eq!(found, expected);
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn control_declaration_selects_its_pair_as_control() {
    let (found, errors) =
        pick("Add\n\nWhy: control pkg::s case — the stub already passes it\nWhy: more.");
    assert_eq!(found, chosen(&[("pkg::s case", Mode::Control)]));
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn availability_declaration_selects_its_pair_as_availability() {
    let (found, errors) =
        pick("Run\n\nWhy: availability pkg::s case — the filter no longer hides it");
    assert_eq!(found, chosen(&[("pkg::s case", Mode::Availability)]));
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn control_reason_may_hold_the_delimiter_again() {
    let (found, errors) = pick("Why: control pkg::s case — first — second");
    assert_eq!(found, chosen(&[("pkg::s case", Mode::Control)]));
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn message_without_declarations_selects_nothing() {
    let (found, errors) = pick("Plain change\n\nWhy: nothing to declare.\nAudit: allow x — y\n");
    assert_eq!(found, Selections::new());
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn red_marker_with_one_field_is_malformed() {
    let (found, errors) = pick("Red: smoke\nWhy: x.");
    assert_eq!(found, Selections::new());
    assert_eq!(errors.len(), 1);
    assert!(errors.iter().all(|error| error.starts_with(SHA)));
}

#[test]
fn red_marker_with_three_fields_is_malformed() {
    let (found, errors) = pick("Red: a b c\nWhy: x.");
    assert_eq!(found, Selections::new());
    assert_eq!(errors.len(), 1);
    assert!(errors.iter().all(|error| error.starts_with(SHA)));
}

#[test]
fn red_marker_with_an_empty_field_is_malformed() {
    for line in ["Red:  a b", "Red: a  b", "Red: a b ", "Red: ", "Red:"] {
        let (found, errors) = pick(&format!("Subject\n{line}\nWhy: x."));
        assert!(found.is_empty(), "{line:?}");
        assert_eq!(errors.len(), 1, "{line:?}");
        assert!(
            errors.iter().all(|error| error.starts_with(SHA)),
            "{line:?}"
        );
    }
}

#[test]
fn red_marker_without_the_space_after_the_colon_is_malformed() {
    let (found, errors) = pick("Red:a b\nWhy: x.");
    assert_eq!(found, Selections::new());
    assert_eq!(errors.len(), 1);
}

#[test]
fn text_that_only_resembles_a_marker_is_ignored() {
    let lines = [
        " Red: a b",
        "red: a b",
        "RED: a b",
        "Redo: a b",
        "Reds: a b",
        "xRed: a b",
        "Why: Red: a b",
        "Subject mentions Red: a b",
    ];
    for line in lines {
        let (found, errors) = pick(&format!("Subject\n\n{line}\nWhy: x."));
        assert!(found.is_empty(), "{line:?}");
        assert!(errors.is_empty(), "{line:?}");
    }
}

#[test]
fn marker_on_the_first_line_counts() {
    let (found, errors) = pick("Red: a b\nWhy: x.");
    assert_eq!(found, chosen(&[("a b", Mode::Red)]));
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn repeated_red_line_adds_one_error_and_keeps_the_pair() {
    let (found, errors) = pick("Red: a b\nRed: a b\nWhy: x.");
    assert_eq!(found, chosen(&[("a b", Mode::Red)]));
    assert_eq!(errors.len(), 1);
    assert!(errors.iter().all(|error| error.starts_with(SHA)));
}

#[test]
fn red_and_control_on_one_pair_conflict_once() {
    let (found, errors) = pick("Red: a b\nWhy: control a b — passes\nWhy: x.");
    assert_eq!(found.len(), 1);
    assert!(found.contains_key("a b"));
    assert_eq!(errors.len(), 1);
    assert!(errors.iter().all(|error| error.starts_with(SHA)));
}

#[test]
fn control_and_availability_on_one_pair_conflict_once() {
    let (found, errors) =
        pick("Why: control a b — passes\nWhy: availability a b — filter\nWhy: x.");
    assert_eq!(found.len(), 1);
    assert_eq!(errors.len(), 1);
}

#[test]
fn different_pairs_never_conflict() {
    let (found, errors) =
        pick("Red: a b\nWhy: control a c — passes\nWhy: availability b a — filter");
    let expected = chosen(&[
        ("a b", Mode::Red),
        ("a c", Mode::Control),
        ("b a", Mode::Availability),
    ]);
    assert_eq!(found, expected);
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn control_with_a_blank_reason_is_malformed() {
    for line in [
        "Why: control a b — ",
        "Why: control a b —   ",
        "Why: control a b —",
        "Why: control a b",
    ] {
        let (found, errors) = pick(&format!("Subject\n{line}\nWhy: x."));
        assert!(found.is_empty(), "{line:?}");
        assert_eq!(errors.len(), 1, "{line:?}");
        assert!(
            errors.iter().all(|error| error.starts_with(SHA)),
            "{line:?}"
        );
    }
}

#[test]
fn availability_with_a_blank_reason_is_malformed() {
    for line in [
        "Why: availability a b — ",
        "Why: availability a b —",
        "Why: availability a b",
    ] {
        let (found, errors) = pick(&format!("Subject\n{line}\nWhy: x."));
        assert!(found.is_empty(), "{line:?}");
        assert_eq!(errors.len(), 1, "{line:?}");
    }
}

#[test]
fn control_with_the_wrong_number_of_fields_is_malformed() {
    for line in ["Why: control a — passes", "Why: control a b c — passes"] {
        let (found, errors) = pick(&format!("Subject\n{line}\nWhy: x."));
        assert!(found.is_empty(), "{line:?}");
        assert_eq!(errors.len(), 1, "{line:?}");
    }
}

#[test]
fn each_malformed_line_adds_its_own_error_after_earlier_ones() {
    let mut errors = vec!["earlier".to_string()];
    let found = selections(SHA, "Red: a\nRed: a b c\nRed: ok fine", &mut errors);
    assert_eq!(found, chosen(&[("ok fine", Mode::Red)]));
    assert_eq!(errors.len(), 3);
    assert_eq!(errors.first().map(String::as_str), Some("earlier"));
    assert!(errors.iter().skip(1).all(|error| error.starts_with(SHA)));
}

#[derive(Clone, Debug)]
enum Line {
    Marker(&'static str, Mode, String),
    Malformed(String),
    Plain(String),
}

const PAIRS: [&str; 4] = ["a b", "a c", "b a", "p::s t"];

fn marker_text(mode: Mode, pair: &str, reason: &str) -> String {
    match mode {
        Mode::Red => format!("Red: {pair}"),
        Mode::Control => format!("Why: control {pair} — {reason}"),
        Mode::Availability => format!("Why: availability {pair} — {reason}"),
    }
}

fn line_strategy() -> impl Strategy<Value = Line> {
    let pair = prop::sample::select(PAIRS.to_vec());
    let reason = prop::sample::select(vec!["r", "two words", "r — s"]);
    let mode = prop::sample::select(vec![Mode::Red, Mode::Control, Mode::Availability]);
    let marker = (pair, mode, reason)
        .prop_map(|(pair, mode, reason)| Line::Marker(pair, mode, marker_text(mode, pair, reason)));
    let malformed = prop::sample::select(vec![
        "Red: a",
        "Red:  a b",
        "Red: a b c",
        "Red:",
        "Red: a b ",
        "Red:a b",
        "Red: ",
        "Why: control a b —",
        "Why: control a b — ",
        "Why: control a — r",
        "Why: availability a b — ",
        "Why: availability a b c — r",
    ])
    .prop_map(|text| Line::Malformed(text.to_string()));
    let plain = prop::sample::select(vec![
        " Red: a b",
        "red: a b",
        "Redo: a b",
        "Why: fine.",
        "",
        "Subject",
        "Why: Red: a b",
        "Audit: allow x — y",
    ])
    .prop_map(|text| Line::Plain(text.to_string()));
    prop_oneof![5 => marker, 2 => malformed, 2 => plain]
}

fn line_text(line: &Line) -> &str {
    match line {
        Line::Marker(_, _, text) | Line::Malformed(text) | Line::Plain(text) => text,
    }
}

struct Reference {
    errors: usize,
    modes: BTreeMap<&'static str, (Mode, bool)>,
}

fn reference(lines: &[Line]) -> Reference {
    let mut found = Reference {
        errors: 0,
        modes: BTreeMap::new(),
    };
    for line in lines {
        match line {
            Line::Marker(pair, mode, _) => match found.modes.get_mut(pair) {
                Some(entry) => {
                    found.errors += 1;
                    entry.1 |= entry.0 != *mode;
                }
                None => {
                    found.modes.insert(pair, (*mode, false));
                }
            },
            Line::Malformed(_) => found.errors += 1,
            Line::Plain(_) => {}
        }
    }
    found
}

fn check_lines(lines: &[Line]) -> Result<(), TestCaseError> {
    let text: Vec<&str> = lines.iter().map(line_text).collect();
    let (found, errors) = pick(&text.join("\n"));
    let expected = reference(lines);
    prop_assert_eq!(errors.len(), expected.errors);
    prop_assert!(errors.iter().all(|error| error.starts_with(SHA)));
    prop_assert_eq!(found.len(), expected.modes.len());
    for (pair, (mode, conflicted)) in &expected.modes {
        prop_assert!(found.contains_key(*pair));
        if !conflicted {
            prop_assert_eq!(found.get(*pair), Some(mode));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(config(101, 300))]
    #[test]
    fn random_message_lines_match_the_marker_reference(lines in prop::collection::vec(line_strategy(), 0..9)) {
        check_lines(&lines)?;
    }
}

#[test]
fn rename_maps_the_old_pair_to_the_new_pair() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::s b", State::Run)]);
    let got = rename_result(&one_rename("pkg::s a", "pkg::s b"), &before, &after);
    assert_eq!(got, Ok(map(&[("pkg::s a", "pkg::s b")])));
}

#[test]
fn rename_may_move_a_test_to_another_binary() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::t a", State::Run)]);
    let got = rename_result(&one_rename("pkg::s a", "pkg::t a"), &before, &after);
    assert_eq!(got, Ok(map(&[("pkg::s a", "pkg::t a")])));
}

#[test]
fn rename_uses_compiled_names_even_when_filtered_or_ignored() {
    let before = listing(&[("pkg::s a", State::Filtered), ("pkg::s c", State::Ignored)]);
    let after = listing(&[("pkg::s b", State::Run), ("pkg::s d", State::Filtered)]);
    let message = rename_message(&[
        rename_line("tests/s.rs", "pkg::s a", "pkg::s b", "clearer"),
        rename_line("tests/s.rs", "pkg::s c", "pkg::s d", "clearer"),
    ]);
    let got = rename_result(&message, &before, &after);
    assert_eq!(
        got,
        Ok(map(&[("pkg::s a", "pkg::s b"), ("pkg::s c", "pkg::s d")]))
    );
}

#[test]
fn message_without_a_rename_gives_an_empty_map() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::s a", State::Run)]);
    let got = rename_result("Change\n\nWhy: nothing renamed.\n", &before, &after);
    assert_eq!(got, Ok(Map::new()));
}

#[test]
fn removal_declaration_without_rename_text_is_not_a_rename() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[]);
    let message =
        "Drop\n\nAudit: test-removed tests/s.rs — pkg::s a — the case is obsolete\nWhy: x.\n";
    assert_eq!(rename_result(message, &before, &after), Ok(Map::new()));
}

#[test]
fn rename_naming_an_unchanged_path_fails() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::s b", State::Run)]);
    let line = rename_line("tests/other.rs", "pkg::s a", "pkg::s b", "clearer");
    assert!(rename_result(&rename_message(&[line]), &before, &after).is_err());
}

#[test]
fn rename_with_a_blank_reason_fails() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::s b", State::Run)]);
    for reason in ["", "   "] {
        let line = rename_line("tests/s.rs", "pkg::s a", "pkg::s b", reason);
        assert!(
            rename_result(&rename_message(&[line]), &before, &after).is_err(),
            "{reason:?}"
        );
    }
}

#[test]
fn rename_whose_old_name_is_still_compiled_fails() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::s a", State::Run), ("pkg::s b", State::Run)]);
    assert!(rename_result(&one_rename("pkg::s a", "pkg::s b"), &before, &after).is_err());
}

#[test]
fn rename_whose_new_name_was_already_compiled_fails() {
    let before = listing(&[("pkg::s a", State::Run), ("pkg::s b", State::Run)]);
    let after = listing(&[("pkg::s b", State::Run)]);
    assert!(rename_result(&one_rename("pkg::s a", "pkg::s b"), &before, &after).is_err());
}

#[test]
fn rename_from_a_name_that_was_never_compiled_fails() {
    let before = listing(&[]);
    let after = listing(&[("pkg::s b", State::Run)]);
    assert!(rename_result(&one_rename("pkg::s a", "pkg::s b"), &before, &after).is_err());
}

#[test]
fn rename_to_a_name_that_is_not_compiled_fails() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[]);
    assert!(rename_result(&one_rename("pkg::s a", "pkg::s b"), &before, &after).is_err());
}

#[test]
fn one_old_name_declared_for_two_new_names_is_ambiguous() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::s b", State::Run), ("pkg::s c", State::Run)]);
    let message = rename_message(&[
        rename_line("tests/s.rs", "pkg::s a", "pkg::s b", "split"),
        rename_line("tests/s.rs", "pkg::s a", "pkg::s c", "split"),
    ]);
    assert!(rename_result(&message, &before, &after).is_err());
}

#[test]
fn two_old_names_declared_for_one_new_name_are_ambiguous() {
    let before = listing(&[("pkg::s a", State::Run), ("pkg::s b", State::Run)]);
    let after = listing(&[("pkg::s c", State::Run)]);
    let message = rename_message(&[
        rename_line("tests/s.rs", "pkg::s a", "pkg::s c", "merge"),
        rename_line("tests/s.rs", "pkg::s b", "pkg::s c", "merge"),
    ]);
    assert!(rename_result(&message, &before, &after).is_err());
}

#[test]
fn rename_with_both_names_absent_on_both_sides_is_skipped() {
    let before = listing(&[("pkg::s x", State::Run)]);
    let after = listing(&[("pkg::s x", State::Run)]);
    let got = rename_result(&one_rename("pkg::w a", "pkg::w b"), &before, &after);
    assert_eq!(got, Ok(Map::new()));
}

#[test]
fn skipped_rename_does_not_hide_a_valid_one() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::s b", State::Run)]);
    let message = rename_message(&[
        rename_line("tests/s.rs", "pkg::w a", "pkg::w b", "other platform"),
        rename_line("tests/s.rs", "pkg::s a", "pkg::s b", "clearer"),
    ]);
    assert_eq!(
        rename_result(&message, &before, &after),
        Ok(map(&[("pkg::s a", "pkg::s b")]))
    );
}

#[test]
fn skipped_rename_does_not_hide_a_broken_one() {
    let before = listing(&[("pkg::s a", State::Run)]);
    let after = listing(&[("pkg::s a", State::Run)]);
    let message = rename_message(&[
        rename_line("tests/s.rs", "pkg::w a", "pkg::w b", "other platform"),
        rename_line("tests/s.rs", "pkg::s a", "pkg::s b", "clearer"),
    ]);
    assert!(rename_result(&message, &before, &after).is_err());
}

#[test]
fn previous_gives_the_old_name_of_a_renamed_pair() {
    let names = map(&[("a b", "a c"), ("p q", "p r")]);
    assert_eq!(previous(&names, "a c"), "a b");
    assert_eq!(previous(&names, "p r"), "p q");
}

#[test]
fn previous_gives_the_pair_itself_when_it_was_not_renamed() {
    let names = map(&[("a b", "a c")]);
    assert_eq!(previous(&names, "x y"), "x y");
    assert_eq!(previous(&names, "a b"), "a b");
    assert_eq!(previous(&Map::new(), "a b"), "a b");
}

#[test]
fn previous_walks_back_over_commits_in_a_row() {
    let first = map(&[("a", "b")]);
    let second = map(&[("b", "c")]);
    let third = map(&[("c", "d")]);
    let step = previous(&third, "d");
    assert_eq!(step, "c");
    let step = previous(&second, step);
    assert_eq!(step, "b");
    assert_eq!(previous(&first, step), "a");
}

#[test]
fn previous_undoes_a_swap_in_one_commit() {
    let names = map(&[("a", "b"), ("b", "a")]);
    assert_eq!(previous(&names, "a"), "b");
    assert_eq!(previous(&names, "b"), "a");
}

fn names_of(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("pkg::s n{index}")).collect()
}

fn permuted_map(order: &[usize], keep: &[bool]) -> Map {
    let names = names_of(order.len());
    let mut result = Map::new();
    for (index, target) in order.iter().enumerate() {
        let wanted = keep.get(index).copied().unwrap_or(false);
        if let (true, Some(from), Some(to)) = (
            wanted && *target != index,
            names.get(index),
            names.get(*target),
        ) {
            result.insert(from.clone(), to.clone());
        }
    }
    result
}

fn check_one_to_one(names: &Map) -> Result<(), TestCaseError> {
    let targets: std::collections::BTreeSet<&String> = names.values().collect();
    prop_assert_eq!(targets.len(), names.len());
    for (from, to) in names {
        prop_assert_eq!(previous(names, to), from.as_str());
    }
    for name in names_of(6) {
        if !names.values().any(|value| *value == name) {
            prop_assert_eq!(previous(names, &name), name.as_str());
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(config(102, 200))]
    #[test]
    fn previous_undoes_random_one_to_one_rename_sets(
        order in Just((0..6usize).collect::<Vec<_>>()).prop_shuffle(),
        keep in prop::collection::vec(any::<bool>(), 6),
    ) {
        let names = permuted_map(&order, &keep);
        check_one_to_one(&names)?;
    }
}

fn step_maps(flags: &[Vec<bool>], count: usize) -> (Vec<Map>, Vec<String>) {
    let mut current = names_of(count);
    let mut maps = Vec::new();
    for (commit, row) in flags.iter().enumerate() {
        let mut names = Map::new();
        for (index, name) in current.iter_mut().enumerate() {
            if row.get(index).copied().unwrap_or(false) {
                let renamed = format!("{name}_{commit}");
                names.insert(name.clone(), renamed.clone());
                *name = renamed;
            }
        }
        maps.push(names);
    }
    (maps, current)
}

proptest! {
    #![proptest_config(config(103, 200))]
    #[test]
    fn previous_walks_random_rename_chains_back_to_the_start(
        flags in prop::collection::vec(prop::collection::vec(any::<bool>(), 5), 1..5),
    ) {
        let (maps, finals) = step_maps(&flags, 5);
        for (start, last) in names_of(5).iter().zip(&finals) {
            let mut name = last.as_str();
            for names in maps.iter().rev() {
                name = previous(names, name);
            }
            prop_assert_eq!(name, start.as_str());
        }
    }
}

fn universe(index: usize) -> String {
    format!("pkg::s n{index}")
}

fn declared_pairs(states: &[u8]) -> BoxedStrategy<Vec<(usize, usize)>> {
    let with = |wanted: u8| -> Vec<usize> {
        states
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == wanted)
            .map(|(i, _)| i)
            .collect()
    };
    let (olds, news) = (with(1), with(2));
    let any_pair = (0..6usize, 0..6usize).boxed();
    let good = if olds.is_empty() || news.is_empty() {
        any_pair.clone()
    } else {
        (prop::sample::select(olds), prop::sample::select(news)).boxed()
    };
    prop::collection::vec(prop_oneof![3 => good, 1 => any_pair], 0..4).boxed()
}

fn side(states: &[u8], wanted: [u8; 2]) -> Listing {
    let entries: Vec<(String, State)> = states
        .iter()
        .enumerate()
        .filter(|(_, state)| wanted.contains(state))
        .map(|(index, _)| (universe(index), State::Run))
        .collect();
    let borrowed: Vec<(&str, State)> = entries
        .iter()
        .map(|(name, state)| (name.as_str(), *state))
        .collect();
    listing(&borrowed)
}

enum Expect {
    Fails,
    Maps(Map),
    Unsettled,
}

fn has_shared_name(pairs: &[&(usize, usize)]) -> bool {
    let mut names = std::collections::BTreeSet::new();
    pairs
        .iter()
        .any(|(old, new)| !names.insert(*old) || !names.insert(*new))
}

fn expectation(states: &[u8], pairs: &[(usize, usize)]) -> Expect {
    let at = |index: usize| states.get(index).copied().unwrap_or(0);
    let valid: Vec<&(usize, usize)> = pairs
        .iter()
        .filter(|(o, n)| at(*o) == 1 && at(*n) == 2)
        .collect();
    let skipped: Vec<&(usize, usize)> = pairs
        .iter()
        .filter(|(o, n)| at(*o) == 0 && at(*n) == 0)
        .collect();
    if valid.len() + skipped.len() < pairs.len() {
        return Expect::Fails;
    }
    let distinct: std::collections::BTreeSet<_> = valid.iter().collect();
    let skipped_clash = skipped.iter().any(|(o, n)| o == n) || has_shared_name(&skipped);
    if distinct.len() < valid.len() || skipped_clash {
        return Expect::Unsettled;
    }
    if valid
        .iter()
        .enumerate()
        .any(|(i, (o, n))| valid.iter().skip(i + 1).any(|(p, q)| o == p || n == q))
    {
        return Expect::Fails;
    }
    Expect::Maps(
        valid
            .iter()
            .map(|(o, n)| (universe(*o), universe(*n)))
            .collect(),
    )
}

fn check_renames(states: &[u8], pairs: &[(usize, usize)]) -> Result<(), TestCaseError> {
    let before = side(states, [1, 3]);
    let after = side(states, [2, 3]);
    let lines: Vec<String> = pairs
        .iter()
        .map(|(o, n)| rename_line("tests/s.rs", &universe(*o), &universe(*n), "clearer"))
        .collect();
    let got = rename_result(&rename_message(&lines), &before, &after);
    match expectation(states, pairs) {
        Expect::Fails => prop_assert!(got.is_err()),
        Expect::Maps(expected) => {
            let found = got.map_err(TestCaseError::fail)?;
            prop_assert_eq!(&found, &expected);
            check_one_to_one(&found)?;
        }
        Expect::Unsettled => {}
    }
    Ok(())
}

proptest! {
    #![proptest_config(config(104, 300))]
    #[test]
    fn random_rename_sets_match_the_one_to_one_reference(
        states in prop::collection::vec(0u8..4, 6)
            .prop_flat_map(|states| {
                let pairs = declared_pairs(&states);
                (Just(states), pairs)
            }),
    ) {
        check_renames(&states.0, &states.1)?;
    }
}

struct Outcome {
    result: Result<Map, String>,
    errors: Vec<String>,
    asked: Vec<String>,
}

struct Case {
    old: Listing,
    new: Listing,
    names: Map,
    origins: Map,
}

fn case(old: &[(&str, State)], new: &[(&str, State)]) -> Case {
    Case {
        old: listing(old),
        new: listing(new),
        names: Map::new(),
        origins: Map::new(),
    }
}

fn classify(case: &Case, choices: &Selections, witness: Result<bool, &str>) -> Outcome {
    let asked = RefCell::new(Vec::new());
    let mut errors = Vec::new();
    let transition = Transition {
        sha: SHA,
        old: &case.old,
        new: &case.new,
        names: &case.names,
        origins: &case.origins,
    };
    let result = transition
        .classify(
            choices,
            |base| {
                asked.borrow_mut().push(base.to_string());
                witness.map_err(Into::into)
            },
            &mut errors,
        )
        .map_err(|error| error.to_string());
    Outcome {
        result,
        errors,
        asked: asked.into_inner(),
    }
}

const PAIR: &str = "pkg::s case";
const BASE: &str = "pkg::s base_case";

fn flagged(outcome: &Outcome, pair: &str) -> bool {
    outcome.errors.len() == 1 && outcome.errors.iter().all(|error| error.contains(pair))
}

#[test]
fn new_test_without_a_declaration_is_an_error_naming_the_pair() {
    let found = classify(
        &case(&[], &[(PAIR, State::Run)]),
        &Selections::new(),
        Ok(true),
    );
    assert!(flagged(&found, PAIR), "{:?}", found.errors);
    assert!(found.result.is_ok());
}

#[test]
fn red_marker_covers_a_new_test() {
    let found = classify(
        &case(&[], &[(PAIR, State::Run)]),
        &chosen(&[(PAIR, Mode::Red)]),
        Ok(true),
    );
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    assert!(found.result.is_ok());
}

#[test]
fn control_declaration_covers_a_new_test() {
    let found = classify(
        &case(&[], &[(PAIR, State::Run)]),
        &chosen(&[(PAIR, Mode::Control)]),
        Ok(true),
    );
    assert!(found.errors.is_empty(), "{:?}", found.errors);
}

#[test]
fn two_undeclared_new_tests_add_one_error_each() {
    let other = "pkg::s other";
    let both = case(&[], &[(PAIR, State::Run), (other, State::Run)]);
    let found = classify(&both, &Selections::new(), Ok(true));
    assert_eq!(found.errors.len(), 2);
    assert!(found.errors.iter().any(|error| error.contains(PAIR)));
    assert!(found.errors.iter().any(|error| error.contains(other)));
}

#[test]
fn new_test_that_is_not_runnable_needs_no_declaration() {
    for state in [State::Filtered, State::Ignored] {
        let found = classify(&case(&[], &[(PAIR, state)]), &Selections::new(), Ok(true));
        assert!(found.errors.is_empty(), "{:?}", found.errors);
    }
}

#[test]
fn already_runnable_test_needs_no_declaration() {
    let same = case(&[(PAIR, State::Run)], &[(PAIR, State::Run)]);
    let found = classify(&same, &Selections::new(), Ok(true));
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    assert_eq!(found.asked, Vec::<String>::new());
}

#[test]
fn red_marker_may_demonstrate_a_regression_in_an_already_runnable_test() {
    let same = case(&[(PAIR, State::Run)], &[(PAIR, State::Run)]);
    let found = classify(&same, &chosen(&[(PAIR, Mode::Red)]), Ok(true));
    assert!(found.errors.is_empty(), "{:?}", found.errors);
}

#[test]
fn test_that_becomes_runnable_without_a_declaration_is_an_error_even_with_a_witness() {
    for state in [State::Filtered, State::Ignored] {
        let found = classify(
            &case(&[(PAIR, state)], &[(PAIR, State::Run)]),
            &Selections::new(),
            Ok(true),
        );
        assert!(flagged(&found, PAIR), "{:?}", found.errors);
        assert_eq!(found.asked, Vec::<String>::new());
    }
}

#[test]
fn red_marker_covers_a_test_that_becomes_runnable() {
    for witness in [true, false] {
        let moved = case(&[(PAIR, State::Filtered)], &[(PAIR, State::Run)]);
        let found = classify(&moved, &chosen(&[(PAIR, Mode::Red)]), Ok(witness));
        assert!(found.errors.is_empty(), "{:?}", found.errors);
        assert_eq!(found.asked, Vec::<String>::new());
    }
}

#[test]
fn availability_with_a_witness_covers_a_filtered_test() {
    let mut moved = case(&[(PAIR, State::Filtered)], &[(PAIR, State::Run)]);
    moved.origins = map(&[(PAIR, BASE)]);
    let found = classify(&moved, &chosen(&[(PAIR, Mode::Availability)]), Ok(true));
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    assert!(found.result.is_ok());
    assert_eq!(found.asked, vec![BASE.to_string()]);
}

#[test]
fn availability_with_a_witness_covers_an_ignored_test() {
    let mut moved = case(&[(PAIR, State::Ignored)], &[(PAIR, State::Run)]);
    moved.origins = map(&[(PAIR, BASE)]);
    let found = classify(&moved, &chosen(&[(PAIR, Mode::Availability)]), Ok(true));
    assert!(found.errors.is_empty(), "{:?}", found.errors);
}

#[test]
fn availability_without_a_witness_is_an_error_naming_the_pair() {
    let mut moved = case(&[(PAIR, State::Filtered)], &[(PAIR, State::Run)]);
    moved.origins = map(&[(PAIR, BASE)]);
    let found = classify(&moved, &chosen(&[(PAIR, Mode::Availability)]), Ok(false));
    assert!(flagged(&found, PAIR), "{:?}", found.errors);
    assert!(found.result.is_ok());
    assert_eq!(found.asked, vec![BASE.to_string()]);
}

#[test]
fn availability_cannot_excuse_a_new_identity() {
    let fresh = case(&[], &[(PAIR, State::Run)]);
    let found = classify(&fresh, &chosen(&[(PAIR, Mode::Availability)]), Ok(true));
    assert!(flagged(&found, PAIR), "{:?}", found.errors);
}

#[test]
fn runner_without_a_compiled_test_does_not_require_an_availability_witness() {
    let absent = case(&[], &[]);
    let found = classify(&absent, &chosen(&[(PAIR, Mode::Availability)]), Ok(true));
    assert!(found.result.is_ok());
    assert_eq!(found.errors, Vec::<String>::new());
    assert_eq!(found.asked, Vec::<String>::new());
}

#[test]
fn availability_for_a_test_that_was_already_runnable_is_an_error() {
    let mut same = case(&[(PAIR, State::Run)], &[(PAIR, State::Run)]);
    same.origins = map(&[(PAIR, BASE)]);
    let found = classify(&same, &chosen(&[(PAIR, Mode::Availability)]), Ok(true));
    assert!(flagged(&found, PAIR), "{:?}", found.errors);
}

#[test]
fn availability_for_a_test_that_is_still_not_runnable_is_an_error() {
    let mut hidden = case(&[(PAIR, State::Filtered)], &[(PAIR, State::Filtered)]);
    hidden.origins = map(&[(PAIR, BASE)]);
    let found = classify(&hidden, &chosen(&[(PAIR, Mode::Availability)]), Ok(true));
    assert!(flagged(&found, PAIR), "{:?}", found.errors);
}

#[test]
fn witness_is_never_asked_without_an_availability_declaration() {
    let setups = [
        case(&[], &[(PAIR, State::Run)]),
        case(&[(PAIR, State::Filtered)], &[(PAIR, State::Run)]),
        case(&[(PAIR, State::Run)], &[(PAIR, State::Run)]),
    ];
    for mut setup in setups {
        setup.origins = map(&[(PAIR, BASE)]);
        for declared in [
            Selections::new(),
            chosen(&[(PAIR, Mode::Red)]),
            chosen(&[(PAIR, Mode::Control)]),
        ] {
            assert_eq!(
                classify(&setup, &declared, Ok(true)).asked,
                Vec::<String>::new()
            );
        }
    }
}

#[test]
fn witness_failure_is_passed_on() {
    let mut moved = case(&[(PAIR, State::Filtered)], &[(PAIR, State::Run)]);
    moved.origins = map(&[(PAIR, BASE)]);
    let found = classify(
        &moved,
        &chosen(&[(PAIR, Mode::Availability)]),
        Err("history lookup failed"),
    );
    assert_eq!(found.result, Err("history lookup failed".to_string()));
}

#[test]
fn witness_is_asked_with_the_base_name_after_a_rename() {
    let mut moved = case(&[("pkg::s old", State::Filtered)], &[(PAIR, State::Run)]);
    moved.names = map(&[("pkg::s old", PAIR)]);
    moved.origins = map(&[("pkg::s old", BASE)]);
    let found = classify(&moved, &chosen(&[(PAIR, Mode::Availability)]), Ok(true));
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    assert_eq!(found.asked, vec![BASE.to_string()]);
}

#[test]
fn filtered_rename_made_runnable_without_availability_is_an_error() {
    let mut moved = case(&[("pkg::s old", State::Filtered)], &[(PAIR, State::Run)]);
    moved.names = map(&[("pkg::s old", PAIR)]);
    moved.origins = map(&[("pkg::s old", BASE)]);
    let found = classify(&moved, &Selections::new(), Ok(true));
    assert!(flagged(&found, PAIR), "{:?}", found.errors);
}

#[test]
fn filtered_rename_without_a_witness_needs_red_even_after_the_rename() {
    let mut moved = case(&[("pkg::s old", State::Filtered)], &[(PAIR, State::Run)]);
    moved.names = map(&[("pkg::s old", PAIR)]);
    moved.origins = map(&[("pkg::s old", BASE)]);
    let weak = classify(&moved, &chosen(&[(PAIR, Mode::Availability)]), Ok(false));
    assert!(flagged(&weak, PAIR), "{:?}", weak.errors);
    let red = classify(&moved, &chosen(&[(PAIR, Mode::Red)]), Ok(false));
    assert!(red.errors.is_empty(), "{:?}", red.errors);
}

#[test]
fn pure_rename_of_a_runnable_test_needs_no_declaration() {
    let mut moved = case(&[("pkg::s old", State::Run)], &[(PAIR, State::Run)]);
    moved.names = map(&[("pkg::s old", PAIR)]);
    moved.origins = map(&[("pkg::s old", BASE)]);
    let found = classify(&moved, &Selections::new(), Ok(true));
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    assert_eq!(found.asked, Vec::<String>::new());
}

#[test]
fn renamed_test_that_stays_hidden_needs_no_declaration() {
    let mut moved = case(
        &[("pkg::s old", State::Filtered)],
        &[(PAIR, State::Filtered)],
    );
    moved.names = map(&[("pkg::s old", PAIR)]);
    let found = classify(&moved, &Selections::new(), Ok(true));
    assert!(found.errors.is_empty(), "{:?}", found.errors);
}

#[test]
fn origin_map_keeps_the_base_name_of_each_unchanged_pair() {
    let mut same = case(
        &[("pkg::s a", State::Run), ("pkg::s b", State::Filtered)],
        &[("pkg::s a", State::Run), ("pkg::s b", State::Filtered)],
    );
    same.origins = map(&[("pkg::s a", "pkg::s a0"), ("pkg::s b", "pkg::s b")]);
    let found = classify(&same, &Selections::new(), Ok(true));
    assert_eq!(
        found.result,
        Ok(map(&[("pkg::s a", "pkg::s a0"), ("pkg::s b", "pkg::s b")]))
    );
}

#[test]
fn origin_map_follows_a_rename_to_the_new_name() {
    let mut moved = case(&[("pkg::s old", State::Run)], &[(PAIR, State::Run)]);
    moved.names = map(&[("pkg::s old", PAIR)]);
    moved.origins = map(&[("pkg::s old", BASE)]);
    let found = classify(&moved, &Selections::new(), Ok(true));
    assert_eq!(found.result, Ok(map(&[(PAIR, BASE)])));
}

#[test]
fn origin_map_has_no_entry_for_a_pair_born_in_the_pull_request() {
    let mut grown = case(
        &[("pkg::s a", State::Run)],
        &[("pkg::s a", State::Run), (PAIR, State::Run)],
    );
    grown.origins = map(&[("pkg::s a", "pkg::s a")]);
    let found = classify(&grown, &chosen(&[(PAIR, Mode::Red)]), Ok(true));
    assert_eq!(found.result, Ok(map(&[("pkg::s a", "pkg::s a")])));
}

#[test]
fn origin_map_has_no_entry_for_a_pair_whose_history_misses_the_base() {
    let same = case(&[(PAIR, State::Run)], &[(PAIR, State::Run)]);
    let found = classify(&same, &Selections::new(), Ok(true));
    assert_eq!(found.result, Ok(Map::new()));
}

#[test]
fn origin_map_drops_a_pair_that_is_gone() {
    let mut gone = case(
        &[("pkg::s a", State::Run), (PAIR, State::Run)],
        &[("pkg::s a", State::Run)],
    );
    gone.origins = map(&[("pkg::s a", "pkg::s a"), (PAIR, BASE)]);
    let found = classify(&gone, &Selections::new(), Ok(true));
    assert_eq!(found.result, Ok(map(&[("pkg::s a", "pkg::s a")])));
}

fn control(setup: &Case) -> Outcome {
    classify(setup, &chosen(&[(PAIR, Mode::Control)]), Ok(true))
}

#[test]
fn control_for_a_newly_runnable_test_compiled_at_the_parent_is_an_error() {
    for state in [State::Filtered, State::Ignored] {
        let mut moved = case(&[(PAIR, state)], &[(PAIR, State::Run)]);
        moved.origins = map(&[(PAIR, BASE)]);
        let found = control(&moved);
        assert!(flagged(&found, PAIR), "{:?}", found.errors);
    }
}

#[test]
fn control_for_a_new_test_that_is_not_runnable_is_an_error() {
    for state in [State::Ignored, State::Filtered] {
        let found = control(&case(&[], &[(PAIR, state)]));
        assert!(flagged(&found, PAIR), "{:?}", found.errors);
    }
}

#[test]
fn control_for_a_compiled_test_that_is_not_newly_runnable_is_an_error() {
    for state in [State::Filtered, State::Ignored] {
        let mut same = case(&[(PAIR, state)], &[(PAIR, state)]);
        same.origins = map(&[(PAIR, BASE)]);
        let found = control(&same);
        assert!(flagged(&found, PAIR), "{:?}", found.errors);
    }
}

#[test]
fn control_for_a_hidden_test_that_a_rename_makes_runnable_is_an_error() {
    let old = "pkg::s old";
    for state in [State::Filtered, State::Ignored] {
        let mut moved = case(&[(old, state)], &[(PAIR, State::Run)]);
        moved.names = map(&[(old, PAIR)]);
        moved.origins = map(&[(old, BASE)]);
        let found = control(&moved);
        assert!(flagged(&found, PAIR), "{:?}", found.errors);
    }
}

#[test]
fn control_for_an_already_runnable_test_adds_no_error() {
    let mut same = case(&[(PAIR, State::Run)], &[(PAIR, State::Run)]);
    same.origins = map(&[(PAIR, BASE)]);
    let found = control(&same);
    assert_eq!(found.errors, Vec::<String>::new());
    assert_eq!(found.result, Ok(map(&[(PAIR, BASE)])));
}

#[test]
fn control_for_an_already_runnable_test_adds_no_error_after_a_declared_rename() {
    let old = "pkg::s old";
    let mut moved = case(&[(old, State::Run)], &[(PAIR, State::Run)]);
    moved.names = map(&[(old, PAIR)]);
    moved.origins = map(&[(old, BASE)]);
    let found = control(&moved);
    assert_eq!(found.errors, Vec::<String>::new());
    assert_eq!(found.result, Ok(map(&[(PAIR, BASE)])));
}

#[test]
fn runner_that_does_not_compile_the_test_accepts_every_declaration() {
    let absent = case(&[], &[]);
    for mode in [Mode::Red, Mode::Control, Mode::Availability] {
        let found = classify(&absent, &chosen(&[(PAIR, mode)]), Ok(true));
        assert_eq!(found.errors, Vec::<String>::new(), "{mode:?}");
        assert_eq!(found.result, Ok(Map::new()), "{mode:?}");
        assert_eq!(found.asked, Vec::<String>::new(), "{mode:?}");
    }
}

#[test]
fn availability_for_a_renamed_test_that_was_already_runnable_is_an_error() {
    let old = "pkg::s old";
    let mut moved = case(&[(old, State::Run)], &[(PAIR, State::Run)]);
    moved.names = map(&[(old, PAIR)]);
    moved.origins = map(&[(old, BASE)]);
    let found = classify(&moved, &chosen(&[(PAIR, Mode::Availability)]), Ok(true));
    assert!(flagged(&found, PAIR), "{:?}", found.errors);
}

#[test]
fn red_marker_covers_a_renamed_test_that_was_already_runnable() {
    let old = "pkg::s old";
    let mut moved = case(&[(old, State::Run)], &[(PAIR, State::Run)]);
    moved.names = map(&[(old, PAIR)]);
    moved.origins = map(&[(old, BASE)]);
    let found = classify(&moved, &chosen(&[(PAIR, Mode::Red)]), Ok(true));
    assert_eq!(found.errors, Vec::<String>::new());
    assert_eq!(found.asked, Vec::<String>::new());
    assert_eq!(found.result, Ok(map(&[(PAIR, BASE)])));
}

fn combine_control_reports(key: &str, outcomes: [&str; 3]) -> Vec<String> {
    let head = "1111111111111111111111111111111111111111";
    let report =
        |os, outcome| json!({"head": head, "os": os, "results": {key: outcome}}).to_string();
    let [linux, windows, macos] = outcomes;
    combine(
        &BTreeSet::from([key.to_string()]),
        head,
        [
            ("Linux", &report("Linux", linux)),
            ("Windows", &report("Windows", windows)),
            ("macOS", &report("macOS", macos)),
        ],
    )
}

#[test]
fn existing_control_with_one_pass_satisfies_the_matrix() {
    let key = "2222222222222222222222222222222222222222 pkg::s case";
    let errors = combine_control_reports(key, ["existing", "existing", "pass"]);
    assert_eq!(errors, Vec::<String>::new());
}

#[test]
fn existing_control_without_a_pass_is_named_by_the_matrix() {
    let key = "2222222222222222222222222222222222222222 pkg::s case";
    let errors = combine_control_reports(key, ["existing", "existing", "not compiled"]);
    assert!(errors.iter().any(|error| error.contains(key)), "{errors:?}");
}

const BIN_PAIR: &str = "harness::bin/harness cli::starts";
const TOOL_PAIR: &str = "harness-core::bin/tool_2 cli::starts";
const LEGACY_PAIR: &str = "harness cli::starts";
const OTHER_PAIR: &str = "harness::bin/other cli::starts";
const OLD_BIN: &str = "harness::bin/harness cli::old";
const NEW_BIN: &str = "harness::bin/harness cli::new";
const FORBIDDEN: [char; 5] = ['|', '!', '(', ')', ','];
const COMPONENT: &str = "[A-Za-z0-9_][A-Za-z0-9_-]{0,8}";
const TEST_NAME: &str = "[A-Za-z0-9_][A-Za-z0-9_.:#-]{0,10}";

fn accepted(message: &str) -> Selections {
    let (found, errors) = pick(message);
    assert_eq!(errors, Vec::<String>::new(), "{message:?}");
    found
}

fn beside_valid(mode: Mode, pair: &str) -> (Selections, Vec<String>) {
    let bad = marker_text(mode, pair, "reason");
    pick(&format!("Subject\n\n{bad}\nRed: {BIN_PAIR}\nWhy: x."))
}

fn assert_rejected_beside_a_valid_binary_target(pair: &str) {
    for mode in [Mode::Red, Mode::Control, Mode::Availability] {
        let (found, errors) = beside_valid(mode, pair);
        assert_eq!(found, chosen(&[(BIN_PAIR, Mode::Red)]), "{pair:?} {mode:?}");
        assert_eq!(errors.len(), 1, "{pair:?} {mode:?} {errors:?}");
        assert!(
            errors.iter().all(|error| error.starts_with(SHA)),
            "{pair:?} {mode:?}"
        );
    }
}

fn decision_ids() -> Vec<&'static str> {
    vec![
        "::bin/tool",
        "pkg::bin/",
        "pkg/tool",
        "pkg::test/tool",
        "pkg::bin/../tool",
        "pkg::bin/..",
        "pkg::bin/a/b",
        "pkg::bin/a\\b",
        "pkg::bin/a::bin/b",
    ]
}

fn grammar_ids() -> Vec<&'static str> {
    vec![
        "pkg::BIN/tool",
        "pkg::Bin/tool",
        "pkg:bin/tool",
        "pkg::bin//tool",
        "pkg:::bin/tool",
        "pkg::bin/::tool",
        "-pkg::bin/tool",
        "pkg::bin/-tool",
        "pkg.x::bin/tool",
        "pkg::bin/tool.x",
        "pkg::bin/tool:x",
        "pkg::bin/tool#x",
        "pk\u{e9}g::bin/tool",
        "pkg::bin/t\u{f6}ol",
        "/pkg::bin/tool",
        "pkg::bin/tool/",
        "./pkg::bin/tool",
        "pkg::bin/.",
        "::bin/",
    ]
}

fn slash_names() -> Vec<&'static str> {
    vec![
        "pkg::bin/tool cli/starts",
        "pkg::bin/tool /cli",
        "pkg::bin/tool cli/",
        "pkg::bin/tool cli::bin/starts",
        "harness cli/starts",
        "harness /starts",
    ]
}

fn forbidden_pairs(c: char) -> Vec<String> {
    vec![
        format!("{c}pkg::bin/tool cli::starts"),
        format!("pk{c}g::bin/tool cli::starts"),
        format!("pkg{c}::bin/tool cli::starts"),
        format!("pkg::bin/{c}tool cli::starts"),
        format!("pkg::bin/to{c}ol cli::starts"),
        format!("pkg::bin/tool{c} cli::starts"),
        format!("{c}pkg cli::starts"),
        format!("pk{c}g cli::starts"),
        format!("pkg{c} cli::starts"),
        format!("pkg::s{c} cli::starts"),
        format!("pkg::bin/tool {c}cli::starts"),
        format!("pkg::bin/tool cli{c}starts"),
        format!("pkg::bin/tool cli::starts{c}"),
        format!("pkg {c}cli::starts"),
        format!("pkg cli{c}starts"),
        format!("pkg cli::starts{c}"),
    ]
}

fn malformed_pairs() -> Vec<String> {
    let mut pairs: Vec<String> = decision_ids()
        .into_iter()
        .chain(grammar_ids())
        .map(|id| format!("{id} cli::starts"))
        .collect();
    pairs.extend(slash_names().into_iter().map(String::from));
    for c in FORBIDDEN {
        pairs.extend(forbidden_pairs(c));
    }
    pairs
}

#[test]
fn red_marker_selects_the_exact_binary_target_pair() {
    let found = accepted("Add a case\n\nRed: harness::bin/harness cli::starts\nWhy: it fails.\n");
    assert_eq!(found, chosen(&[(BIN_PAIR, Mode::Red)]));
}

#[test]
fn control_declaration_selects_the_exact_binary_target_pair() {
    let found = accepted(
        "Add\n\nWhy: control harness-core::bin/tool_2 cli::starts — passing baseline\nWhy: more.",
    );
    assert_eq!(found, chosen(&[(TOOL_PAIR, Mode::Control)]));
    let fresh = classify(&case(&[], &[(TOOL_PAIR, State::Run)]), &found, Ok(true));
    assert!(fresh.errors.is_empty(), "{:?}", fresh.errors);
}

#[test]
fn availability_declaration_selects_the_exact_binary_target_pair() {
    let found = accepted(
        "Run\n\nWhy: availability harness::bin/harness cli::starts — the filter no longer hides it",
    );
    assert_eq!(found, chosen(&[(BIN_PAIR, Mode::Availability)]));
}

#[test]
fn binary_target_and_legacy_pairs_are_distinct_selections() {
    let found = accepted(
        "Red: harness::bin/harness cli::starts\nRed: harness cli::starts\nWhy: control harness::bin/other cli::starts — passes",
    );
    let expected = chosen(&[
        (BIN_PAIR, Mode::Red),
        (LEGACY_PAIR, Mode::Red),
        (OTHER_PAIR, Mode::Control),
    ]);
    assert_eq!(found, expected);
}

#[test]
fn repeated_binary_target_red_adds_one_error_and_keeps_the_exact_pair() {
    let (found, errors) = pick(&format!("Red: {BIN_PAIR}\nRed: {BIN_PAIR}\nWhy: x."));
    assert_eq!(found, chosen(&[(BIN_PAIR, Mode::Red)]));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors.iter().all(|error| error.starts_with(SHA)));
}

#[test]
fn binary_target_red_and_control_conflict_once_on_the_exact_pair() {
    let (found, errors) = pick(&format!(
        "Red: {BIN_PAIR}\nWhy: control {BIN_PAIR} — passes"
    ));
    assert_eq!(found.len(), 1);
    assert!(found.contains_key(BIN_PAIR));
    assert_eq!(errors.len(), 1, "{errors:?}");
}

#[test]
fn binary_target_control_with_a_blank_reason_is_still_malformed() {
    let (found, errors) = pick(&format!(
        "Red: {BIN_PAIR}\nWhy: control {TOOL_PAIR} — \nWhy: x."
    ));
    assert_eq!(found, chosen(&[(BIN_PAIR, Mode::Red)]));
    assert_eq!(errors.len(), 1, "{errors:?}");
}

#[test]
fn parsed_binary_target_red_covers_only_its_exact_pair() {
    let declared = accepted("Add\n\nRed: harness::bin/harness cli::starts\nWhy: it fails.\n");
    let decoys = case(&[], &[(LEGACY_PAIR, State::Run), (OTHER_PAIR, State::Run)]);
    let missed = classify(&decoys, &declared, Ok(true));
    assert_eq!(missed.errors.len(), 2, "{:?}", missed.errors);
    assert!(
        missed
            .errors
            .iter()
            .any(|error| error.contains(LEGACY_PAIR))
    );
    assert!(missed.errors.iter().any(|error| error.contains(OTHER_PAIR)));
    let exact = classify(&case(&[], &[(BIN_PAIR, State::Run)]), &declared, Ok(true));
    assert!(exact.errors.is_empty(), "{:?}", exact.errors);
}

#[test]
fn parsed_binary_target_availability_asks_the_witness_for_the_original_pair() {
    let declared = accepted(
        "Run\n\nWhy: availability harness::bin/harness cli::new — the filter no longer hides it",
    );
    assert_eq!(declared, chosen(&[(NEW_BIN, Mode::Availability)]));
    let mut moved = case(&[(OLD_BIN, State::Filtered)], &[(NEW_BIN, State::Run)]);
    moved.names = map(&[(OLD_BIN, NEW_BIN)]);
    moved.origins = map(&[(OLD_BIN, BIN_PAIR)]);
    let found = classify(&moved, &declared, Ok(true));
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    assert_eq!(found.asked, vec![BIN_PAIR.to_string()]);
    assert_eq!(found.result, Ok(map(&[(NEW_BIN, BIN_PAIR)])));
}

#[test]
fn malformed_binary_targets_from_the_decision_are_rejected() {
    for id in decision_ids() {
        assert_rejected_beside_a_valid_binary_target(&format!("{id} cli::starts"));
    }
}

#[test]
fn binary_targets_outside_the_component_grammar_are_rejected() {
    for id in grammar_ids() {
        assert_rejected_beside_a_valid_binary_target(&format!("{id} cli::starts"));
    }
}

#[test]
fn slash_in_the_test_name_is_rejected() {
    for pair in slash_names() {
        assert_rejected_beside_a_valid_binary_target(pair);
    }
}

#[test]
fn pipe_is_rejected_in_every_identity_component_and_the_test_name() {
    for pair in forbidden_pairs('|') {
        assert_rejected_beside_a_valid_binary_target(&pair);
    }
}

#[test]
fn bang_is_rejected_in_every_identity_component_and_the_test_name() {
    for pair in forbidden_pairs('!') {
        assert_rejected_beside_a_valid_binary_target(&pair);
    }
}

#[test]
fn open_paren_is_rejected_in_every_identity_component_and_the_test_name() {
    for pair in forbidden_pairs('(') {
        assert_rejected_beside_a_valid_binary_target(&pair);
    }
}

#[test]
fn close_paren_is_rejected_in_every_identity_component_and_the_test_name() {
    for pair in forbidden_pairs(')') {
        assert_rejected_beside_a_valid_binary_target(&pair);
    }
}

#[test]
fn comma_is_rejected_in_every_identity_component_and_the_test_name() {
    for pair in forbidden_pairs(',') {
        assert_rejected_beside_a_valid_binary_target(&pair);
    }
}

#[test]
fn rename_maps_the_exact_binary_target_pairs() {
    let before = listing(&[
        (OLD_BIN, State::Run),
        ("harness cli::new", State::Run),
        ("harness::bin/other cli::new", State::Run),
    ]);
    let after = listing(&[
        (NEW_BIN, State::Run),
        ("harness cli::new", State::Run),
        ("harness::bin/other cli::new", State::Run),
    ]);
    let got = rename_result(&one_rename(OLD_BIN, NEW_BIN), &before, &after);
    assert_eq!(got, Ok(map(&[(OLD_BIN, NEW_BIN)])));
    assert_eq!(previous(&map(&[(OLD_BIN, NEW_BIN)]), NEW_BIN), OLD_BIN);
}

#[test]
fn rename_may_move_a_legacy_pair_to_a_binary_target() {
    let before = listing(&[(LEGACY_PAIR, State::Run)]);
    let after = listing(&[(BIN_PAIR, State::Run)]);
    let got = rename_result(&one_rename(LEGACY_PAIR, BIN_PAIR), &before, &after);
    assert_eq!(got, Ok(map(&[(LEGACY_PAIR, BIN_PAIR)])));
}

#[test]
fn rename_to_a_near_miss_binary_target_fails() {
    let before = listing(&[(OLD_BIN, State::Run)]);
    let after = listing(&[(NEW_BIN, State::Run)]);
    assert_eq!(
        rename_result(&one_rename(OLD_BIN, NEW_BIN), &before, &after),
        Ok(map(&[(OLD_BIN, NEW_BIN)]))
    );
    let decoys = listing(&[
        ("harness cli::new", State::Run),
        ("harness::bin/other cli::new", State::Run),
    ]);
    assert!(rename_result(&one_rename(OLD_BIN, NEW_BIN), &before, &decoys).is_err());
}

#[test]
fn rename_rejects_a_malformed_identity_at_either_end() {
    let before = listing(&[(OLD_BIN, State::Run)]);
    let after = listing(&[(NEW_BIN, State::Run)]);
    assert_eq!(
        rename_result(&one_rename(OLD_BIN, NEW_BIN), &before, &after),
        Ok(map(&[(OLD_BIN, NEW_BIN)]))
    );
    for bad in malformed_pairs() {
        let bad_before = listing(&[(bad.as_str(), State::Run)]);
        let bad_after = listing(&[(bad.as_str(), State::Run)]);
        let old_side = rename_result(&one_rename(&bad, NEW_BIN), &bad_before, &after);
        assert!(old_side.is_err(), "{bad:?} {old_side:?}");
        let new_side = rename_result(&one_rename(OLD_BIN, &bad), &before, &bad_after);
        assert!(new_side.is_err(), "{bad:?} {new_side:?}");
    }
}

#[derive(Clone, Copy, Debug)]
enum Spot {
    Package,
    Target,
    Legacy,
    BinaryName,
    LegacyName,
}

fn insert_at(text: &str, at: prop::sample::Index, c: char) -> String {
    let index = at.index(text.len() + 1);
    let head = text.get(..index).unwrap_or(text);
    let tail = text.get(index..).unwrap_or("");
    format!("{head}{c}{tail}")
}

fn spoiled(spot: Spot, parts: (&str, &str, &str), at: prop::sample::Index, c: char) -> String {
    let (package, target, name) = parts;
    match spot {
        Spot::Package => format!("{}::bin/{target} {name}", insert_at(package, at, c)),
        Spot::Target => format!("{package}::bin/{} {name}", insert_at(target, at, c)),
        Spot::Legacy => format!("{} {name}", insert_at(package, at, c)),
        Spot::BinaryName => format!("{package}::bin/{target} {}", insert_at(name, at, c)),
        Spot::LegacyName => format!("{package} {}", insert_at(name, at, c)),
    }
}

proptest! {
    #![proptest_config(config(105, 300))]
    #[test]
    fn random_binary_targets_select_their_exact_pair(
        package in COMPONENT,
        target in COMPONENT,
        name in TEST_NAME,
        mode in prop::sample::select(vec![Mode::Red, Mode::Control, Mode::Availability]),
    ) {
        let pair = format!("{package}::bin/{target} {name}");
        let (found, errors) = pick(&format!("Subject\n\n{}\nWhy: x.", marker_text(mode, &pair, "reason")));
        prop_assert_eq!(errors, Vec::<String>::new());
        prop_assert_eq!(found, chosen(&[(pair.as_str(), mode)]));
    }
}

proptest! {
    #![proptest_config(config(106, 300))]
    #[test]
    fn random_forbidden_characters_are_rejected_in_every_field(
        package in COMPONENT,
        target in COMPONENT,
        name in TEST_NAME,
        at in any::<prop::sample::Index>(),
        c in prop::sample::select(vec!['|', '!', '(', ')', ',', '/']),
        spot in prop::sample::select(vec![Spot::Package, Spot::Target, Spot::Legacy, Spot::BinaryName, Spot::LegacyName]),
        mode in prop::sample::select(vec![Mode::Red, Mode::Control, Mode::Availability]),
    ) {
        let pair = spoiled(spot, (package.as_str(), target.as_str(), name.as_str()), at, c);
        let (found, errors) = beside_valid(mode, &pair);
        prop_assert_eq!(found, chosen(&[(BIN_PAIR, Mode::Red)]), "{:?}", pair);
        prop_assert_eq!(errors.len(), 1, "{:?} {:?}", pair, errors);
        prop_assert!(errors.iter().all(|error| error.starts_with(SHA)));
    }
}
