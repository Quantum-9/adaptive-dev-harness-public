use judge::audit::{Finding, Review};
use judge::history::Listing;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use std::collections::{BTreeMap, BTreeSet};

const P: &str = "crates/a/src/lib.rs";
const Q: &str = "crates/b/src/lib.rs";

fn config(cases: u32, seed: u64) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        max_shrink_iters: 200,
        ..Config::default()
    }
}

fn message(lines: &[&str]) -> String {
    format!("Subject\n\nWhy: because\n{}\n", lines.join("\n"))
}

fn tokens(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|t| (*t).to_string()).collect()
}

fn finding(path: &str, line: usize, kind: &'static str, declared: bool) -> Finding {
    Finding {
        path: path.to_string(),
        line,
        kind,
        pair: None,
        declared,
    }
}

fn pair_finding(path: &str, kind: &'static str, pair: &str, declared: bool) -> Finding {
    Finding {
        path: path.to_string(),
        line: 0,
        kind,
        pair: Some(pair.to_string()),
        declared,
    }
}

fn sorted(mut all: Vec<Finding>) -> Vec<Finding> {
    all.sort();
    all
}

fn reported(text: &str, reports: &[(&str, usize, &'static str)]) -> Vec<Finding> {
    let adrs = BTreeSet::new();
    let mut review = Review::new(text, &adrs);
    for (path, line, kind) in reports {
        review.report(path, *line, kind);
    }
    sorted(std::mem::take(&mut review.findings))
}

fn on_paths(text: &str, adrs: &[&str], calls: &[(&str, &str, bool)]) -> Vec<Finding> {
    let adrs = tokens(adrs);
    let mut review = Review::new(text, &adrs);
    for (path, status, protected) in calls {
        review.path(path, status, *protected);
    }
    sorted(std::mem::take(&mut review.findings))
}

fn one_path(path: &str, status: &str, protected: bool) -> Vec<Finding> {
    on_paths(&message(&[]), &[], &[(path, status, protected)])
}

#[test]
fn finding_without_a_declaration_is_undeclared() {
    let got = reported(&message(&[]), &[(P, 3, "allow")]);
    assert_eq!(got, vec![finding(P, 3, "allow", false)]);
}

#[test]
fn finding_with_a_matching_declaration_is_declared() {
    let text = message(&[&format!(
        "Audit: allow {P} — test-only panic is the assertion"
    )]);
    let got = reported(&text, &[(P, 3, "allow")]);
    assert_eq!(got, vec![finding(P, 3, "allow", true)]);
}

#[test]
fn declaration_of_another_kind_leaves_the_finding_undeclared() {
    for kind in [
        "expect",
        "comment",
        "allowed",
        "Allow",
        "allow-all",
        "protected-path",
    ] {
        let text = message(&[&format!("Audit: {kind} {P} — reason")]);
        let got = reported(&text, &[(P, 3, "allow")]);
        assert_eq!(got, vec![finding(P, 3, "allow", false)], "{kind}");
    }
}

#[test]
fn declaration_of_another_path_leaves_the_finding_undeclared() {
    let near = [
        Q,
        "crates/a/src/lib.rs.bak",
        "crates/a/src/lib",
        "rates/a/src/lib.rs",
        "crates/a/src/",
        "crates/a",
        "crates/a/*",
        "*",
        "./crates/a/src/lib.rs",
        "/crates/a/src/lib.rs",
        "Crates/a/src/lib.rs",
    ];
    for path in near {
        let text = message(&[&format!("Audit: allow {path} — reason")]);
        let got = reported(&text, &[(P, 3, "allow")]);
        assert_eq!(got, vec![finding(P, 3, "allow", false)], "{path}");
    }
}

#[test]
fn declaration_with_a_blank_reason_grants_nothing() {
    for reason in ["", " ", "   ", "\t"] {
        let text = message(&[&format!("Audit: allow {P} — {reason}")]);
        let got = reported(&text, &[(P, 3, "allow")]);
        assert_eq!(got, vec![finding(P, 3, "allow", false)], "{reason:?}");
    }
}

#[test]
fn declaration_without_its_exact_delimiter_grants_nothing() {
    let lines = [
        format!("Audit: allow {P} - reason"),
        format!("Audit: allow {P} – reason"),
        format!("Audit: allow {P} —reason"),
        format!("Audit: allow {P}— reason"),
        format!("Audit: allow {P} —"),
        format!("audit: allow {P} — reason"),
        format!("Audit:allow {P} — reason"),
        format!("Audit: allow {P}"),
    ];
    for line in lines {
        let got = reported(&message(&[&line]), &[(P, 3, "allow")]);
        assert_eq!(got, vec![finding(P, 3, "allow", false)], "{line}");
    }
}

#[test]
fn one_declaration_covers_only_the_first_of_two_findings() {
    let text = message(&[&format!("Audit: allow {P} — reason")]);
    let got = reported(&text, &[(P, 3, "allow"), (P, 9, "allow")]);
    let expected = vec![finding(P, 3, "allow", true), finding(P, 9, "allow", false)];
    assert_eq!(got, expected);
}

#[test]
fn two_declarations_cover_two_findings_but_not_a_third() {
    let line = format!("Audit: allow {P} — reason");
    let text = message(&[&line, &line]);
    let got = reported(&text, &[(P, 3, "allow"), (P, 9, "allow"), (P, 12, "allow")]);
    let expected = vec![
        finding(P, 3, "allow", true),
        finding(P, 9, "allow", true),
        finding(P, 12, "allow", false),
    ];
    assert_eq!(got, expected);
}

#[test]
fn two_declarations_with_different_reasons_still_cover_two_findings() {
    let text = message(&[
        &format!("Audit: allow {P} — first reason"),
        &format!("Audit: allow {P} — second reason"),
    ]);
    let got = reported(&text, &[(P, 3, "allow"), (P, 9, "allow")]);
    assert_eq!(
        got,
        vec![finding(P, 3, "allow", true), finding(P, 9, "allow", true)]
    );
}

#[test]
fn later_finding_after_its_declaration_is_used_stays_undeclared() {
    let text = message(&[&format!("Audit: allow {P} — reason")]);
    let got = reported(&text, &[(P, 3, "allow"), (Q, 4, "allow"), (P, 8, "allow")]);
    let expected = vec![
        finding(P, 3, "allow", true),
        finding(P, 8, "allow", false),
        finding(Q, 4, "allow", false),
    ];
    assert_eq!(got, expected);
}

#[test]
fn declaration_is_used_by_the_finding_that_matches_not_the_first_reported() {
    let text = message(&[&format!("Audit: allow {Q} — reason")]);
    let got = reported(&text, &[(P, 3, "allow"), (Q, 4, "allow")]);
    assert_eq!(
        got,
        vec![finding(P, 3, "allow", false), finding(Q, 4, "allow", true)]
    );
}

#[test]
fn each_kind_at_one_path_needs_its_own_declaration() {
    let text = message(&[
        &format!("Audit: allow {P} — one"),
        &format!("Audit: expect {P} — two"),
    ]);
    let reports = [(P, 1, "allow"), (P, 2, "expect"), (P, 4, "comment")];
    let expected = vec![
        finding(P, 1, "allow", true),
        finding(P, 2, "expect", true),
        finding(P, 4, "comment", false),
    ];
    assert_eq!(reported(&text, &reports), expected);
}

#[test]
fn declaration_does_not_depend_on_the_line_number() {
    let text = message(&[&format!("Audit: comment {P} — reason")]);
    let got = reported(&text, &[(P, 0, "comment")]);
    assert_eq!(got, vec![finding(P, 0, "comment", true)]);
}

#[test]
fn undeclared_report_keeps_its_path_line_and_kind() {
    let got = reported(&message(&[]), &[("a b/c.rs", 17, "rustfmt-skip")]);
    assert_eq!(got, vec![finding("a b/c.rs", 17, "rustfmt-skip", false)]);
}

#[test]
fn path_with_spaces_is_declared_by_its_literal_name() {
    let text = message(&["Audit: allow dir/my file.rs — reason"]);
    let got = reported(&text, &[("dir/my file.rs", 3, "allow")]);
    assert_eq!(got, vec![finding("dir/my file.rs", 3, "allow", true)]);
}

fn protected_with(reason: &str, adrs: &[&str]) -> Vec<Finding> {
    let text = message(&[&format!("Audit: protected-path scripts/gate.sh — {reason}")]);
    on_paths(&text, adrs, &[("scripts/gate.sh", "M", true)])
}

fn protected_finding(declared: bool) -> Vec<Finding> {
    vec![finding("scripts/gate.sh", 0, "protected-path", declared)]
}

#[test]
fn protected_path_is_declared_by_an_adr_token_in_the_set() {
    assert_eq!(
        protected_with("ADR-0003", &["ADR-0003"]),
        protected_finding(true)
    );
}

#[test]
fn adr_token_inside_a_sentence_declares() {
    let got = protected_with("gate changes follow ADR-0003 as agreed", &["ADR-0003"]);
    assert_eq!(got, protected_finding(true));
}

#[test]
fn protected_path_reason_without_an_adr_token_is_undeclared() {
    for reason in ["owner approved", "see the ADR", "ADR", "0003"] {
        assert_eq!(
            protected_with(reason, &["ADR-0003"]),
            protected_finding(false),
            "{reason}"
        );
    }
}

#[test]
fn protected_path_naming_an_adr_outside_the_set_is_undeclared() {
    assert_eq!(
        protected_with("ADR-0004", &["ADR-0003"]),
        protected_finding(false)
    );
    assert_eq!(protected_with("ADR-0003", &[]), protected_finding(false));
}

#[test]
fn adr_token_that_is_not_exactly_four_digits_is_undeclared() {
    for reason in [
        "ADR-003",
        "ADR-00031",
        "adr-0003",
        "ADR0003",
        "ADR_0003",
        "Adr-0003",
    ] {
        assert_eq!(
            protected_with(reason, &["ADR-0003"]),
            protected_finding(false),
            "{reason}"
        );
    }
}

#[test]
fn only_protected_path_declarations_need_an_adr() {
    let text = message(&[&format!("Audit: allow {P} — no decision record here")]);
    let got = reported(&text, &[(P, 3, "allow")]);
    assert_eq!(got, vec![finding(P, 3, "allow", true)]);
}

#[test]
fn protected_path_declaration_for_another_path_is_undeclared() {
    let text = message(&["Audit: protected-path scripts/other.sh — ADR-0003"]);
    let got = on_paths(&text, &["ADR-0003"], &[("scripts/gate.sh", "M", true)]);
    assert_eq!(got, protected_finding(false));
}

#[test]
fn protected_path_finding_has_no_line_and_no_pair() {
    let got = one_path("docs/rust.md", "M", true);
    assert_eq!(
        got,
        vec![finding("docs/rust.md", 0, "protected-path", false)]
    );
}

#[test]
fn protected_path_is_reported_for_every_git_status() {
    for status in ["A", "M", "D", "T"] {
        let got = one_path("scripts/gate.sh", status, true);
        assert_eq!(got, protected_finding(false), "{status}");
    }
}

#[test]
fn unprotected_ordinary_path_adds_no_finding() {
    for status in ["A", "M", "D", "T"] {
        assert_eq!(one_path(P, status, false), vec![], "{status}");
    }
}

#[test]
fn protected_shadow_config_needs_both_declarations() {
    let both = |shadow: bool, protected: bool| {
        vec![
            finding(".config/pins.txt", 0, "protected-path", protected),
            finding(".config/pins.txt", 0, "shadow-config", shadow),
        ]
    };
    let call = [(".config/pins.txt", "M", true)];
    assert_eq!(
        on_paths(&message(&[]), &["ADR-0003"], &call),
        both(false, false)
    );
    let shadow = message(&["Audit: shadow-config .config/pins.txt — reason"]);
    assert_eq!(on_paths(&shadow, &["ADR-0003"], &call), both(true, false));
    let adr = message(&["Audit: protected-path .config/pins.txt — ADR-0003"]);
    assert_eq!(on_paths(&adr, &["ADR-0003"], &call), both(false, true));
    let each = message(&[
        "Audit: protected-path .config/pins.txt — ADR-0003",
        "Audit: shadow-config .config/pins.txt — reason",
    ]);
    assert_eq!(on_paths(&each, &["ADR-0003"], &call), both(true, true));
}

fn shadow(path: &str) -> Vec<Finding> {
    vec![finding(path, 0, "shadow-config", false)]
}

#[test]
fn shadow_config_reports_each_listed_name_at_any_depth() {
    let reported_paths = [
        "clippy.toml",
        "crates/x/clippy.toml",
        ".clippy.toml",
        "a/b/.clippy.toml",
        "rustfmt.toml",
        "crates/x/rustfmt.toml",
        ".rustfmt.toml",
        "y/.rustfmt.toml",
        "rust-toolchain",
        "z/rust-toolchain",
        "rust-toolchain.toml",
        "z/rust-toolchain.toml",
        ".cargo/config.toml",
        "crates/x/.cargo/config.toml",
        "a/b/.cargo/deep/er/x",
        ".config/pins.txt",
        ".config/nextest.toml",
        ".config/sub/dir/x",
        ".githooks/pre-commit",
    ];
    for path in reported_paths {
        assert_eq!(one_path(path, "A", false), shadow(path), "{path}");
    }
}

#[test]
fn shadow_config_is_reported_for_added_modified_and_deleted_paths() {
    for status in ["A", "M", "D"] {
        assert_eq!(
            one_path("crates/x/clippy.toml", status, false),
            shadow("crates/x/clippy.toml"),
            "{status}"
        );
    }
}

#[test]
fn shadow_config_match_ignores_case() {
    let paths = [
        "crates/x/.Cargo/config.toml",
        "CLIPPY.TOML",
        "Crates/X/RustFmt.toml",
        "A/.Clippy.Toml",
        "Rust-Toolchain",
        "Rust-Toolchain.Toml",
        ".CONFIG/pins.txt",
        ".Config/pins.txt",
        ".GitHooks/pre-commit",
        ".CARGO/config.toml",
    ];
    for path in paths {
        assert_eq!(one_path(path, "M", false), shadow(path), "{path}");
    }
}

#[test]
fn near_misses_of_shadow_config_names_are_not_reported() {
    let paths = [
        "clippy.toml.bak",
        "myclippy.toml",
        "clippy.tom",
        "xclippy.toml",
        "rustfmt.toml.orig",
        "rust-toolchains",
        "rust-toolchain.tom",
        "Cargo.toml",
        "crates/x/.cargo2/config.toml",
        "crates/x/dot.cargo/config.toml",
        "crates/x/cargo/config.toml",
        "crates/x/.config/a.txt",
        "crates/.githooks/pre-commit",
        ".configs/x",
        ".githooks2/x",
        "config/x",
        "githooks/x",
    ];
    for path in paths {
        assert_eq!(one_path(path, "A", false), vec![], "{path}");
    }
}

fn shellcheck_rc(path: &str) -> Vec<Finding> {
    vec![finding(path, 0, "shellcheck-rc", false)]
}

#[test]
fn dotted_shellcheckrc_at_any_depth_is_reported() {
    let paths = [
        ".shellcheckrc",
        "tests/.shellcheckrc",
        "a/b/c/.shellcheckrc",
    ];
    for path in paths {
        assert_eq!(one_path(path, "A", false), shellcheck_rc(path), "{path}");
    }
}

#[test]
fn undotted_shellcheckrc_at_any_depth_is_reported() {
    for path in ["shellcheckrc", "scripts/shellcheckrc", "a/b/c/shellcheckrc"] {
        assert_eq!(one_path(path, "A", false), shellcheck_rc(path), "{path}");
    }
}

#[test]
fn shellcheckrc_is_reported_for_modified_and_deleted_paths() {
    for status in ["M", "D"] {
        assert_eq!(
            one_path("scripts/.shellcheckrc", status, false),
            shellcheck_rc("scripts/.shellcheckrc"),
            "{status}"
        );
    }
}

#[test]
fn near_misses_of_shellcheckrc_are_not_reported() {
    let paths = [
        ".shellcheckrc.bak",
        "x.shellcheckrc",
        "my-shellcheckrc",
        "shellcheck.rc",
        "shellcheckrc/x.sh",
        ".shellcheckrc/a",
        "shellcheck",
    ];
    for path in paths {
        assert_eq!(one_path(path, "A", false), vec![], "{path}");
    }
}

fn removed_test_file(path: &str) -> Vec<Finding> {
    vec![finding(path, 0, "test-file-removed", false)]
}

#[test]
fn deleted_file_under_a_tests_directory_is_a_removed_test_file() {
    let paths = [
        "tests/a.rs",
        "crates/judge/tests/audit.rs",
        "tests/shell/audit_test.sh",
        "tests/proof/x.sh",
        "a/b/tests/c/d.txt",
        "crates/x/src/tests/m.rs",
        "tests/.hidden",
    ];
    for path in paths {
        assert_eq!(
            one_path(path, "D", false),
            removed_test_file(path),
            "{path}"
        );
    }
}

#[test]
fn added_or_modified_test_file_is_not_reported_removed() {
    for status in ["A", "M", "T"] {
        assert_eq!(
            one_path("crates/judge/tests/audit.rs", status, false),
            vec![],
            "{status}"
        );
    }
}

#[test]
fn deleted_spec_file_under_tests_is_not_a_removed_test_file() {
    for path in [
        "tests/shell/audit.spec.md",
        "tests/proof/proofs.spec.md",
        "a/tests/x.spec.md",
    ] {
        assert_eq!(one_path(path, "D", false), vec![], "{path}");
    }
}

#[test]
fn only_names_ending_in_dot_spec_dot_md_are_exempt_from_test_file_removal() {
    for path in [
        "tests/shell/audit.spec.md.bak",
        "tests/spec.md",
        "tests/shell/audit.spec.txt",
    ] {
        assert_eq!(
            one_path(path, "D", false),
            removed_test_file(path),
            "{path}"
        );
    }
}

#[test]
fn deleted_file_outside_a_tests_directory_is_not_a_removed_test_file() {
    let paths = [
        "crates/x/src/lib.rs",
        "crates/x/test/a.rs",
        "crates/x/testsuite/a.rs",
        "mytests/a.rs",
        "crates/x/src/tests.rs",
        "tests.rs",
    ];
    for path in paths {
        assert_eq!(one_path(path, "D", false), vec![], "{path}");
    }
}

#[test]
fn file_named_tests_is_not_a_test_file() {
    for path in ["docs/tests", "tests"] {
        assert_eq!(one_path(path, "D", false), Vec::<Finding>::new(), "{path}");
    }
}

#[test]
fn deleted_protected_test_file_yields_both_findings() {
    let got = one_path("tests/shell/a_test.sh", "D", true);
    let expected = vec![
        finding("tests/shell/a_test.sh", 0, "protected-path", false),
        finding("tests/shell/a_test.sh", 0, "test-file-removed", false),
    ];
    assert_eq!(got, expected);
}

#[test]
fn removed_test_file_is_declared_by_its_path() {
    let text = message(&["Audit: test-file-removed tests/shell/a_test.sh — replaced by b_test.sh"]);
    let got = on_paths(&text, &[], &[("tests/shell/a_test.sh", "D", false)]);
    assert_eq!(
        got,
        vec![finding(
            "tests/shell/a_test.sh",
            0,
            "test-file-removed",
            true
        )]
    );
}

#[test]
fn several_paths_in_one_review_each_add_their_own_findings() {
    let calls = [
        ("tests/a.rs", "D", false),
        ("clippy.toml", "M", false),
        (".shellcheckrc", "A", false),
        ("crates/x/src/lib.rs", "M", false),
    ];
    let got = on_paths(&message(&[]), &[], &calls);
    let expected = sorted(vec![
        finding("tests/a.rs", 0, "test-file-removed", false),
        finding("clippy.toml", 0, "shadow-config", false),
        finding(".shellcheckrc", 0, "shellcheck-rc", false),
    ]);
    assert_eq!(got, expected);
}

fn listing(entries: &[(&str, bool, bool)]) -> Listing {
    let mut listing = Listing::default();
    for (pair, ignored, runnable) in entries {
        listing.compiled.insert((*pair).to_string(), *ignored);
        if *runnable {
            listing.runnable.insert((*pair).to_string());
        }
    }
    listing
}

fn changed(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(p, s)| ((*p).to_string(), (*s).to_string()))
        .collect()
}

fn compare(
    text: &str,
    old: &Listing,
    new: &Listing,
    paths: &BTreeMap<String, String>,
) -> Vec<Finding> {
    let adrs = BTreeSet::new();
    let mut review = Review::new(text, &adrs);
    review.tests(old, new, paths);
    sorted(std::mem::take(&mut review.findings))
}

fn bare(old: &Listing, new: &Listing) -> Vec<Finding> {
    compare(&message(&[]), old, new, &changed(&[("src/a.rs", "M")]))
}

const PAIR: &str = "judge::audit tests::a";

#[test]
fn test_added_already_ignored_is_reported_as_ignored() {
    let got = bare(&listing(&[]), &listing(&[(PAIR, true, false)]));
    assert_eq!(got, vec![pair_finding("", "test-ignored", PAIR, false)]);
}

#[test]
fn test_added_already_ignored_under_a_hidden_suite_is_reported_as_ignored() {
    let new = listing(&[
        ("hidden::suite t", true, false),
        ("hidden::suite u", false, false),
    ]);
    let got = bare(&listing(&[]), &new);
    assert_eq!(
        got,
        vec![pair_finding("", "test-ignored", "hidden::suite t", false)]
    );
}

#[test]
fn runnable_test_that_becomes_ignored_is_reported_once_as_ignored() {
    let old = listing(&[(PAIR, false, true)]);
    let new = listing(&[(PAIR, true, false)]);
    assert_eq!(
        bare(&old, &new),
        vec![pair_finding("", "test-ignored", PAIR, false)]
    );
}

#[test]
fn filtered_test_that_becomes_ignored_is_reported_as_ignored() {
    let old = listing(&[(PAIR, false, false)]);
    let new = listing(&[(PAIR, true, false)]);
    assert_eq!(
        bare(&old, &new),
        vec![pair_finding("", "test-ignored", PAIR, false)]
    );
}

#[test]
fn unchanged_ignored_test_is_not_reported_again() {
    let both = listing(&[(PAIR, true, false)]);
    assert_eq!(bare(&both, &both), vec![]);
}

#[test]
fn ignored_test_that_becomes_runnable_is_not_reported() {
    let old = listing(&[(PAIR, true, false)]);
    let new = listing(&[(PAIR, false, true)]);
    assert_eq!(bare(&old, &new), vec![]);
}

#[test]
fn ignored_test_that_disappears_is_not_reported() {
    let old = listing(&[(PAIR, true, false)]);
    assert_eq!(bare(&old, &listing(&[])), vec![]);
}

#[test]
fn deleted_runnable_test_is_reported_as_removed() {
    let old = listing(&[(PAIR, false, true), ("judge::audit tests::b", false, true)]);
    let new = listing(&[("judge::audit tests::b", false, true)]);
    assert_eq!(
        bare(&old, &new),
        vec![pair_finding("", "test-removed", PAIR, false)]
    );
}

#[test]
fn renamed_runnable_test_is_reported_as_removed_under_its_old_name_only() {
    let old = listing(&[("b old", false, true)]);
    let new = listing(&[("b new", false, true)]);
    assert_eq!(
        bare(&old, &new),
        vec![pair_finding("", "test-removed", "b old", false)]
    );
}

#[test]
fn runnable_test_excluded_by_a_filter_is_reported_as_removed() {
    let old = listing(&[(PAIR, false, true)]);
    let new = listing(&[(PAIR, false, false)]);
    assert_eq!(
        bare(&old, &new),
        vec![pair_finding("", "test-removed", PAIR, false)]
    );
}

#[test]
fn test_that_was_not_runnable_before_is_not_reported_removed() {
    let old = listing(&[(PAIR, false, false)]);
    assert_eq!(bare(&old, &listing(&[])), vec![]);
}

#[test]
fn new_runnable_test_and_unchanged_listings_report_nothing() {
    let old = listing(&[("b one", false, true)]);
    let new = listing(&[("b one", false, true), ("b two", false, true)]);
    assert_eq!(bare(&old, &new), vec![]);
    assert_eq!(bare(&old, &old), vec![]);
    assert_eq!(bare(&listing(&[]), &listing(&[])), vec![]);
}

#[test]
fn one_comparison_can_report_ignored_and_removed_pairs_together() {
    let old = listing(&[
        ("b x", false, true),
        ("b y", false, true),
        ("b z", false, true),
    ]);
    let new = listing(&[("b x", true, false), ("b z", false, true)]);
    let expected = sorted(vec![
        pair_finding("", "test-ignored", "b x", false),
        pair_finding("", "test-removed", "b y", false),
    ]);
    assert_eq!(bare(&old, &new), expected);
}

fn pair_line(kind: &str, path: &str, pair: &str, why: &str) -> String {
    format!("Audit: {kind} {path} — {pair} — {why}")
}

fn removal() -> (Listing, Listing) {
    (listing(&[(PAIR, false, true)]), listing(&[]))
}

#[test]
fn removed_pair_is_declared_by_its_changed_path_and_pair() {
    let (old, new) = removal();
    let text = message(&[&pair_line(
        "test-removed",
        "src/a.rs",
        PAIR,
        "moved to another suite",
    )]);
    let got = compare(&text, &old, &new, &changed(&[("src/a.rs", "M")]));
    assert_eq!(
        got,
        vec![pair_finding("src/a.rs", "test-removed", PAIR, true)]
    );
}

#[test]
fn ignored_pair_is_declared_by_its_changed_path_and_pair() {
    let new = listing(&[(PAIR, true, false)]);
    let text = message(&[&pair_line(
        "test-ignored",
        "src/a.rs",
        PAIR,
        "needs a display",
    )]);
    let got = compare(&text, &listing(&[]), &new, &changed(&[("src/a.rs", "M")]));
    assert_eq!(
        got,
        vec![pair_finding("src/a.rs", "test-ignored", PAIR, true)]
    );
}

#[test]
fn pair_declaration_may_hold_more_delimiters_in_its_explanation() {
    let (old, new) = removal();
    let text = message(&[&pair_line(
        "test-removed",
        "src/a.rs",
        PAIR,
        "moved — see b — done",
    )]);
    let got = compare(&text, &old, &new, &changed(&[("src/a.rs", "M")]));
    assert_eq!(
        got,
        vec![pair_finding("src/a.rs", "test-removed", PAIR, true)]
    );
}

#[test]
fn pair_declaration_for_a_path_that_did_not_change_is_undeclared() {
    let (old, new) = removal();
    let text = message(&[&pair_line("test-removed", "src/z.rs", PAIR, "moved")]);
    let got = compare(&text, &old, &new, &changed(&[("src/a.rs", "M")]));
    assert_eq!(got, vec![pair_finding("", "test-removed", PAIR, false)]);
}

#[test]
fn pair_declaration_with_any_changed_status_is_accepted() {
    let (old, new) = removal();
    let text = message(&[&pair_line("test-removed", "src/a.rs", PAIR, "moved")]);
    for status in ["A", "M", "D", "T"] {
        let got = compare(&text, &old, &new, &changed(&[("src/a.rs", status)]));
        assert_eq!(
            got,
            vec![pair_finding("src/a.rs", "test-removed", PAIR, true)],
            "{status}"
        );
    }
}

#[test]
fn pair_declaration_for_another_pair_is_undeclared() {
    let (old, new) = removal();
    let others = [
        "judge::audit tests::ab",
        "judge::audit tests::",
        "judge::audit tests::A",
        "judge::other tests::a",
        "tests::a",
        "judge::audit",
        "judge::audit  tests::a",
    ];
    for other in others {
        let text = message(&[&pair_line("test-removed", "src/a.rs", other, "moved")]);
        let got = compare(&text, &old, &new, &changed(&[("src/a.rs", "M")]));
        assert_eq!(
            got,
            vec![pair_finding("", "test-removed", PAIR, false)],
            "{other}"
        );
    }
}

#[test]
fn pair_declaration_without_the_pair_in_front_of_its_explanation_is_undeclared() {
    let (old, new) = removal();
    let reasons = [
        "moved".to_string(),
        PAIR.to_string(),
        format!("{PAIR} - moved"),
        format!("{PAIR}— moved"),
        format!("{PAIR} —moved"),
        format!("why: {PAIR} — moved"),
    ];
    for reason in reasons {
        let text = message(&[&format!("Audit: test-removed src/a.rs — {reason}")]);
        let got = compare(&text, &old, &new, &changed(&[("src/a.rs", "M")]));
        assert_eq!(
            got,
            vec![pair_finding("", "test-removed", PAIR, false)],
            "{reason}"
        );
    }
}

#[test]
fn pair_declaration_of_the_wrong_kind_is_undeclared() {
    let (old, new) = removal();
    let text = message(&[&pair_line("test-ignored", "src/a.rs", PAIR, "moved")]);
    let got = compare(&text, &old, &new, &changed(&[("src/a.rs", "M")]));
    assert_eq!(got, vec![pair_finding("", "test-removed", PAIR, false)]);
}

#[test]
fn pair_declaration_with_a_blank_explanation_line_grants_nothing() {
    let (old, new) = removal();
    let text = message(&["Audit: test-removed src/a.rs — "]);
    let got = compare(&text, &old, &new, &changed(&[("src/a.rs", "M")]));
    assert_eq!(got, vec![pair_finding("", "test-removed", PAIR, false)]);
}

#[test]
fn each_pair_uses_its_own_declaration() {
    let old = listing(&[
        ("b one", false, true),
        ("b two", false, true),
        ("b three", false, true),
    ]);
    let text = message(&[
        &pair_line("test-removed", "src/a.rs", "b two", "gone"),
        &pair_line("test-removed", "src/a.rs", "b one", "gone"),
    ]);
    let got = compare(&text, &old, &listing(&[]), &changed(&[("src/a.rs", "M")]));
    let expected = sorted(vec![
        pair_finding("src/a.rs", "test-removed", "b one", true),
        pair_finding("src/a.rs", "test-removed", "b two", true),
        pair_finding("", "test-removed", "b three", false),
    ]);
    assert_eq!(got, expected);
}

#[test]
fn pairs_may_be_declared_through_different_changed_paths() {
    let old = listing(&[("b one", false, true), ("b two", false, true)]);
    let text = message(&[
        &pair_line("test-removed", "src/a.rs", "b one", "gone"),
        &pair_line("test-removed", "src/b.rs", "b two", "gone"),
    ]);
    let paths = changed(&[("src/a.rs", "M"), ("src/b.rs", "D")]);
    let got = compare(&text, &old, &listing(&[]), &paths);
    let expected = sorted(vec![
        pair_finding("src/a.rs", "test-removed", "b one", true),
        pair_finding("src/b.rs", "test-removed", "b two", true),
    ]);
    assert_eq!(got, expected);
}

const PATHS: [&str; 3] = [P, "crates/a/src/main.rs", Q];
const KINDS: [&str; 3] = ["allow", "expect", "comment"];

fn declaration_line(kind: &str, path: &str, how: u8) -> String {
    match how {
        4 => format!("Audit: {kind} {path} — "),
        5 => format!("Audit: {kind} {path} - reason"),
        _ => format!("Audit: {kind} {path} — reason {how}"),
    }
}

fn counted_reference(
    reports: &[(usize, usize, usize)],
    declarations: &[(usize, usize, u8)],
) -> Vec<Finding> {
    let mut left: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (path, kind, how) in declarations {
        if *how < 4 {
            *left.entry((*path, *kind)).or_default() += 1;
        }
    }
    let mut all = Vec::new();
    for (path, kind, line) in reports {
        let slot = left.entry((*path, *kind)).or_default();
        let declared = *slot > 0;
        *slot = slot.saturating_sub(1);
        let path = PATHS.get(*path).copied().unwrap_or("");
        let kind = KINDS.get(*kind).copied().unwrap_or("allow");
        all.push(finding(path, *line, kind, declared));
    }
    sorted(all)
}

proptest! {
    #![proptest_config(config(300, 41))]

    #[test]
    fn random_findings_use_up_random_declarations_like_a_counting_reference(
        reports in prop::collection::vec((0..3usize, 0..3usize, 1..30usize), 0..8),
        declarations in prop::collection::vec((0..3usize, 0..3usize, 0..6u8), 0..8),
    ) {
        let lines: Vec<String> = declarations
            .iter()
            .map(|(p, k, how)| {
                let path = PATHS.get(*p).copied().unwrap_or("");
                let kind = KINDS.get(*k).copied().unwrap_or("allow");
                declaration_line(kind, path, *how)
            })
            .collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let calls: Vec<(&str, usize, &'static str)> = reports
            .iter()
            .map(|(p, k, line)| {
                (
                    PATHS.get(*p).copied().unwrap_or(""),
                    *line,
                    KINDS.get(*k).copied().unwrap_or("allow"),
                )
            })
            .collect();
        let actual = reported(&message(&refs), &calls);
        prop_assert_eq!(actual, counted_reference(&reports, &declarations));
    }
}

const POOL: [&str; 5] = ["b t0", "b t1", "b t2", "b t3", "b t4"];

fn listing_of(states: &[u8]) -> Listing {
    let mut listing = Listing::default();
    for (pair, state) in POOL.iter().zip(states) {
        match state {
            1 => {
                listing.compiled.insert((*pair).to_string(), false);
                listing.runnable.insert((*pair).to_string());
            }
            2 => {
                listing.compiled.insert((*pair).to_string(), false);
            }
            3 => {
                listing.compiled.insert((*pair).to_string(), true);
            }
            _ => {}
        }
    }
    listing
}

fn pair_declaration(pair: &str, kind: &str, how: u8) -> Option<String> {
    let flip = if kind == "test-ignored" {
        "test-removed"
    } else {
        "test-ignored"
    };
    match how {
        1 => Some(pair_line(kind, "src/a.rs", pair, "reason")),
        2 => Some(pair_line(flip, "src/a.rs", pair, "reason")),
        3 => Some(pair_line(kind, "src/z.rs", pair, "reason")),
        _ => None,
    }
}

fn expected_pairs(old: &[u8], new: &[u8], how: &[u8]) -> Vec<Finding> {
    let mut all = Vec::new();
    for (index, pair) in POOL.iter().enumerate() {
        let before = old.get(index).copied().unwrap_or(0);
        let after = new.get(index).copied().unwrap_or(0);
        let code = how.get(index).copied().unwrap_or(0);
        let kinds = [
            ("test-ignored", after == 3 && before != 3),
            ("test-removed", before == 1 && (after == 0 || after == 2)),
        ];
        for (kind, present) in kinds {
            if present {
                let declared = code == 1;
                let path = if declared { "src/a.rs" } else { "" };
                all.push(pair_finding(path, kind, pair, declared));
            }
        }
    }
    sorted(all)
}

fn pair_message(old: &[u8], new: &[u8], how: &[u8]) -> String {
    let mut lines = Vec::new();
    for (index, pair) in POOL.iter().enumerate() {
        let before = old.get(index).copied().unwrap_or(0);
        let after = new.get(index).copied().unwrap_or(0);
        let kind = if after == 3 && before != 3 {
            "test-ignored"
        } else {
            "test-removed"
        };
        let code = how.get(index).copied().unwrap_or(0);
        lines.extend(pair_declaration(pair, kind, code));
    }
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    message(&refs)
}

fn of_kind(all: Vec<Finding>, kind: &str) -> Vec<Finding> {
    all.into_iter().filter(|f| f.kind == kind).collect()
}

proptest! {
    #![proptest_config(config(300, 42))]

    #[test]
    fn random_listings_report_the_ignored_pairs_a_set_reference_expects(
        old in prop::collection::vec(0..4u8, 5),
        new in prop::collection::vec(0..4u8, 5),
        how in prop::collection::vec(0..4u8, 5),
    ) {
        let text = pair_message(&old, &new, &how);
        let paths = changed(&[("src/a.rs", "M")]);
        let actual = compare(&text, &listing_of(&old), &listing_of(&new), &paths);
        prop_assert_eq!(
            of_kind(actual, "test-ignored"),
            of_kind(expected_pairs(&old, &new, &how), "test-ignored")
        );
    }

    #[test]
    fn random_listings_without_ignores_report_the_removed_pairs_a_set_reference_expects(
        old in prop::collection::vec(0..3u8, 5),
        new in prop::collection::vec(0..3u8, 5),
    ) {
        let none = [0u8; 5];
        let text = pair_message(&old, &new, &none);
        let paths = changed(&[("src/a.rs", "M")]);
        let actual = compare(&text, &listing_of(&old), &listing_of(&new), &paths);
        prop_assert_eq!(actual, expected_pairs(&old, &new, &none));
    }
}
